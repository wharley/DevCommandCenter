//! What the agent hears of where its page is: on the person's computer with
//! their logins, or in this machine's own browser without them; and whether
//! they have it on screen, since a page here opens with nobody watching.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};

use super::borrowed::{borrowed, Scope};

/// This server opens pages in its own browser (`machine_browser_host`).
static HOSTS: AtomicBool = AtomicBool::new(false);
/// This machine's pages a panel is watching.
static WATCHED: Mutex<Vec<Scope>> = Mutex::new(Vec::new());

/// The page comes to the person's screen within this long.
const SCREEN_WAIT: Duration = Duration::from_secs(2);

/// Why a test's page is here: its agent needs nothing more said.
pub const TEST: &str = "a test";

/// While the page is not on the person's screen.
const UNSEEN: &str = "The page is open, but the person does not have it on their screen now, so do not tell them they can see it. DCC told them, and it shows when they come to this conversation. If you need them there (a sign-in, for example), say in your reply exactly what they should do on the page, and end your turn.";

pub fn hosts_pages() -> bool {
    HOSTS.load(Ordering::Relaxed)
}

pub fn set_hosts_pages() {
    HOSTS.store(true, Ordering::Relaxed);
}

pub fn set_watched(scopes: Vec<Scope>) {
    if let Ok(mut watched) = WATCHED.lock() {
        *watched = scopes;
    }
}

fn watched(workspace: &str, session: &str) -> bool {
    WATCHED.lock().is_ok_and(|watched| {
        watched
            .iter()
            .any(|scope| scope.0 == workspace && scope.1 == session)
    })
}

/// None where the page is a window of this computer's own app.
fn person_sees(workspace: &str, session: &str) -> Option<bool> {
    borrowed()
        .seen(workspace, session)
        .or_else(|| hosts_pages().then(|| watched(workspace, session)))
}

/// Says it on the answer of the agent's tool.
pub fn describe(answer: &mut Value, workspace: &str, session: &str) {
    let Some(sees) = person_sees(workspace, session) else {
        return;
    };
    answer["personSeesPage"] = json!(sees);
    if !sees {
        answer["personNotice"] = json!(UNSEEN);
    }
    let there = borrowed().seen(workspace, session).is_some();
    let (on, notice) = if there {
        ("userComputer", on_their_computer(borrowed().known()))
    } else {
        let why = borrowed().why_here(workspace, session);
        if why.as_deref() == Some(TEST) {
            return;
        }
        let here = borrowed().computer().is_some();
        ("thisMachine", on_this_machine(why, here))
    };
    answer["pageOn"] = json!(on);
    answer["pageNotice"] = json!(notice);
}

fn on_their_computer(name: Option<String>) -> String {
    let name = name.map(|name| format!(" ({name})")).unwrap_or_default();
    format!("This page is in the DCC Browser of the user's own computer{name}, with the sign-ins they have there. localhost there is still this machine's.")
}

fn on_this_machine(why: Option<String>, connected: bool) -> String {
    let because = match why {
        Some(why) => format!(" ({why})"),
        None if !connected => " (DCC is not open on the user's computer now)".to_string(),
        None => String::new(),
    };
    format!("This page is in this machine's own browser{because}, which has none of the user's sign-ins. If it asks for their account, go on with what does not need it and say so: Google and others refuse to sign in here. With DCC open on their computer, a new dcc_browser_open opens there, with their sign-ins.")
}

/// The same after an open, giving the page the time to show.
pub async fn describe_opened(answer: &mut Value, workspace: &str, session: &str) {
    let deadline = tokio::time::Instant::now() + SCREEN_WAIT;
    while person_sees(workspace, session) == Some(false) && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    describe(answer, workspace, session);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_hears_where_its_page_is_and_who_sees_it() {
        let mut answer = json!({});
        describe(&mut answer, "w-pl", "s-pl");
        assert_eq!(answer, json!({}), "this computer's own app");
        let close = std::sync::Arc::new(|_| {});
        borrowed().lend(8_901, ("w-pl".into(), "s-pl".into()), "c-pl", close);
        describe(&mut answer, "w-pl", "s-pl");
        assert_eq!(answer["pageOn"], "userComputer");
        assert_eq!(answer["personSeesPage"], false);
        assert!(answer["personNotice"].is_string());
        borrowed().saw(8_901, true);
        let mut answer = json!({});
        describe(&mut answer, "w-pl", "s-pl");
        assert_eq!(answer["personSeesPage"], true);
        assert!(answer.get("personNotice").is_none());
        borrowed().closed(8_901);
        assert!(on_this_machine(None, false).contains("not open on the user's computer"));
        assert!(on_this_machine(Some("port 3000".into()), true).contains("(port 3000)"));
    }

    #[test]
    fn only_the_conversation_being_watched_is_seen() {
        set_watched(vec![("w".into(), "s-1".into())]);
        assert!(watched("w", "s-1"));
        assert!(!watched("w", "s-2"));
        set_watched(Vec::new());
        assert!(!watched("w", "s-1"));
    }
}
