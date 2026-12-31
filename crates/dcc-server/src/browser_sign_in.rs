//! Signs a project's test account in the open page, step by step as a person
//! does: login, password, the authenticator's code. The page's operation
//! lock is held from the first look to the last, so no picture and no read
//! of the page happens while something typed is in it. What comes out is
//! only how it ended (`SignInEnd`).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use dcc_infra::test_accounts::TestAccount;
use dcc_infra::totp::TotpKey;
use serde_json::json;
use zeroize::Zeroizing;

use super::page_ops::acting_page;
use super::*;

/// The code only the person gets (`browser_message_code`).
#[path = "browser_message_code.rs"]
pub mod message_code;

const SCRIPT: &str = include_str!("browser_sign_in_script.js");
const LOOK_EVERY: Duration = Duration::from_millis(400);
/// A form that is still coming up.
const FORM_WAIT: Duration = Duration::from_secs(8);
/// A dev server may compile the next page only now.
const STEP_WAIT: Duration = Duration::from_secs(45);
/// With an error showing, or the form loaded again.
const REFUSED_AFTER: Duration = Duration::from_secs(2);
/// No form for this long: it is past the sign-in.
const PAST_AFTER: Duration = Duration::from_millis(1_800);
/// After the login alone, the password may take a while to be asked.
const LOGIN_PAST_AFTER: Duration = Duration::from_secs(15);
const MAX_STEPS: usize = 6;
const MAX_CODES: u32 = 2;
/// A code about to change would arrive old.
const FRESH_SECONDS: u64 = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    #[default]
    None,
    /// The login alone, before the password.
    User,
    Password,
    Code,
    /// Signing up, or changing the password.
    Other,
}

impl Step {
    fn wire(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::User => "user",
            Self::Password => "password",
            Self::Code => "code",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Look {
    step: Step,
    ok: bool,
    press: String,
    captcha: bool,
    /// An error shows.
    refused: bool,
    origin: String,
    /// When this document began: another number is another load.
    load: f64,
    ready: bool,
    by_app: bool,
    by_message: bool,
}

/// How it ended, in what an agent may know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInEnd {
    Entered,
    /// The page shows no sign-in form DCC knows.
    NoForm,
    /// The page's origin is not one of the account's.
    NotHere(String),
    Refused(Step),
    Captcha,
    /// A code by message, or by an app this account has no key of.
    CodeForPerson,
    /// The login was taken and nothing more was asked here.
    Elsewhere,
    Stopped,
    /// The person took the page.
    TakenOver,
}

/// What went on after a step was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    Wait,
    /// Another step shows.
    Next,
    /// No form any more.
    Past,
    Refused,
}

/// Reads one look after sending `sent`; `steady` is for how long the page
/// has been showing the same step.
fn after(sent: &Look, now: &Look, since: Duration, steady: Duration) -> After {
    if now.step == Step::None {
        let enough = if sent.step == Step::User {
            LOGIN_PAST_AFTER
        } else {
            PAST_AFTER
        };
        return if now.ready && steady >= enough {
            After::Past
        } else {
            After::Wait
        };
    }
    if now.step != sent.step {
        return if steady >= LOOK_EVERY {
            After::Next
        } else {
            After::Wait
        };
    }
    let again = now.ready && now.load != sent.load;
    let error = now.refused && !sent.refused;
    if (again || error) && since >= REFUSED_AFTER && steady >= LOOK_EVERY {
        return After::Refused;
    }
    if since >= STEP_WAIT {
        After::Refused
    } else {
        After::Wait
    }
}

struct Hand<'a> {
    state: &'a BrowserPage,
    sessions: &'a SessionCommandState,
    workspace_id: &'a str,
    session_id: &'a str,
    account: &'a TestAccount,
    code: Zeroizing<String>,
}

impl Hand<'_> {
    /// Runs the script; none while the page is between two loads. No error
    /// of the page's comes out: it could quote what was typed.
    async fn run(&self, mode: &str, on: Option<&Look>) -> Result<Option<Look>, String> {
        acting_page(
            self.state,
            self.sessions,
            self.workspace_id,
            self.session_id,
        )
        .await?;
        let mut input = json!({ "mode": mode });
        if let Some(on) = on {
            input["origin"] = json!(on.origin);
            input["step"] = json!(on.step.wire());
        }
        // Only what this step takes, so nothing else is ever in the page.
        match (mode, on.map(|on| on.step)) {
            ("fill", Some(Step::User)) => input["login"] = json!(self.account.login),
            ("fill", Some(Step::Password)) => {
                input["login"] = json!(self.account.login);
                input["password"] = json!(self.account.password.as_str());
            }
            ("fill", Some(Step::Code)) => input["code"] = json!(self.code.as_str()),
            ("clean", _) => {
                input["password"] = json!(self.account.password.as_str());
                input["code"] = json!(self.code.as_str());
            }
            _ => {}
        }
        let input = Zeroizing::new(input.to_string());
        let script = SCRIPT.replace("__INPUT__", &input);
        match eval_page(self.state, script, BROWSER_CONTEXT_TIMEOUT).await {
            Ok(raw) => Ok(serde_json::from_str(&raw).ok()),
            Err(PageEvalError::NotOpen(message)) => Err(message),
            Err(_) => Ok(None),
        }
    }

    async fn look(&self) -> Result<Option<Look>, String> {
        self.run("look", None).await
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or_default()
}

/// Whether this account's code at `counter` was not typed yet; a site takes
/// each one once. It counts as typed from here on.
fn take_code(key: &str, counter: u64) -> bool {
    static USED: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    let mut used = USED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|lock| lock.into_inner());
    if used.get(key).is_some_and(|last| *last >= counter) {
        return false;
    }
    used.insert(key.to_string(), counter);
    true
}

/// Signs `account` in on the page of this session. `key` names the account
/// among all of them; `enters` says where its password may be typed and
/// `ended` why it must stop, once it must.
#[allow(clippy::too_many_arguments)]
pub async fn sign_in(
    state: &BrowserPage,
    sessions: &SessionCommandState,
    workspace_id: &str,
    session_id: &str,
    account: &TestAccount,
    name: &str,
    key: &str,
    enters: impl Fn(&str) -> bool,
    ended: impl Fn() -> Option<SignInEnd>,
) -> Result<SignInEnd, String> {
    let _operation = state.operation_lock.lock().await;
    let mut hand = Hand {
        state,
        sessions,
        workspace_id,
        session_id,
        account,
        code: Zeroizing::default(),
    };
    // Which account, over the page the person sees.
    let token = acting_page(state, sessions, workspace_id, session_id).await?.0;
    let strip = |name: Option<String>| {
        let op = dcc_http::BridgeOpKind::SigningIn { name };
        remote_input(token, op, Duration::from_secs(3), "")
    };
    let _ = strip(Some(name.to_string())).await;
    let result = walk(&mut hand, key, enters, ended).await;
    let _ = strip(None).await;
    if !matches!(result, Ok(SignInEnd::Entered)) {
        let _ = hand.run("clean", None).await;
    }
    invalidate_semantic_map_for_scope(state, workspace_id, Some(session_id));
    // Whatever the page logged meanwhile is not read later.
    clear_browser_evidence_captures(state);
    result
}

async fn walk(
    hand: &mut Hand<'_>,
    key: &str,
    enters: impl Fn(&str) -> bool,
    ended: impl Fn() -> Option<SignInEnd>,
) -> Result<SignInEnd, String> {
    let started = Instant::now();
    let mut now = loop {
        if let Some(end) = ended() {
            return Ok(end);
        }
        match hand.look().await? {
            Some(look) if look.step != Step::None => break look,
            _ if started.elapsed() >= FORM_WAIT => return Ok(SignInEnd::NoForm),
            _ => tokio::time::sleep(LOOK_EVERY).await,
        }
    };
    let (mut login_sent, mut password_sent, mut codes) = (false, false, 0);
    for _ in 0..MAX_STEPS {
        if !enters(&now.origin) {
            return Ok(SignInEnd::NotHere(now.origin));
        }
        match now.step {
            Step::None | Step::Other => return Ok(SignInEnd::NoForm),
            Step::User if login_sent => return Ok(SignInEnd::Refused(Step::User)),
            Step::User => login_sent = true,
            Step::Password if password_sent => return Ok(SignInEnd::Refused(Step::Password)),
            Step::Password => password_sent = true,
            Step::Code => {
                let ours = !hand.account.totp.is_empty() && (now.by_app || !now.by_message);
                if !ours {
                    return Ok(SignInEnd::CodeForPerson);
                }
                if codes == MAX_CODES {
                    return Ok(SignInEnd::Refused(Step::Code));
                }
                codes += 1;
                let totp = TotpKey::parse(&hand.account.totp)?;
                loop {
                    if let Some(end) = ended() {
                        return Ok(end);
                    }
                    let at = unix_now();
                    if totp.seconds_left(at) >= FRESH_SECONDS && take_code(key, totp.counter(at)) {
                        hand.code = totp.code(totp.counter(at));
                        break;
                    }
                    tokio::time::sleep(LOOK_EVERY).await;
                }
            }
        }
        if let Some(end) = ended() {
            return Ok(end);
        }
        let sent = now;
        now = match send(hand, &sent, STEP_WAIT, &ended).await? {
            Sent::Next(look) => look,
            Sent::Ended(end) => return Ok(end),
            Sent::Past if sent.step == Step::User => return Ok(SignInEnd::Elsewhere),
            Sent::Past => return Ok(SignInEnd::Entered),
            // An old or already used code: the next one is tried once.
            Sent::Refused(Some(look)) if sent.step == Step::Code && codes < MAX_CODES => look,
            Sent::Refused(_) => return Ok(SignInEnd::Refused(sent.step)),
        };
    }
    Ok(SignInEnd::Refused(now.step))
}

/// What the page did with a step.
enum Sent {
    /// Another step shows.
    Next(Look),
    /// No form any more.
    Past,
    /// Not taken; with the page as it is, when it still shows the step.
    Refused(Option<Look>),
    Ended(SignInEnd),
}

/// Types the step `sent` shows and sends it; a page that shows nothing new
/// for `patience` did not take it.
async fn send(
    hand: &Hand<'_>,
    sent: &Look,
    patience: Duration,
    ended: &impl Fn() -> Option<SignInEnd>,
) -> Result<Sent, String> {
    let filled = hand.run("fill", Some(sent)).await?;
    if !filled.as_ref().is_some_and(|look| look.ok) {
        // The page moved on between the look and the typing.
        return Ok(Sent::Refused(None));
    }
    // The page takes the typing in before its button; some send alone.
    let since = Instant::now();
    let mut pressed = false;
    let mut steady: Option<(Step, f64, Instant)> = None;
    loop {
        tokio::time::sleep(LOOK_EVERY).await;
        if let Some(end) = ended() {
            return Ok(Sent::Ended(end));
        }
        let look = match hand.look().await? {
            Some(look) => look,
            None => {
                steady = None;
                if since.elapsed() >= STEP_WAIT {
                    return Ok(Sent::Refused(None));
                }
                continue;
            }
        };
        if !pressed && look.step == sent.step && look.load == sent.load {
            let press = hand.run("submit", Some(&look)).await?;
            match press.map(|look| look.press).unwrap_or_default().as_str() {
                "wait" if since.elapsed() < FORM_WAIT => {}
                "enter" => {
                    pressed = true;
                    deliver_press(hand.state, "Enter").await?;
                }
                _ => pressed = true,
            }
            continue;
        }
        let at = match steady {
            Some((step, load, at)) if step == look.step && load == look.load => at,
            _ => {
                let at = Instant::now();
                steady = Some((look.step, look.load, at));
                at
            }
        };
        match after(sent, &look, since.elapsed(), at.elapsed()) {
            After::Wait if since.elapsed() >= STEP_WAIT => return Ok(Sent::Refused(None)),
            After::Wait if look.step == sent.step && since.elapsed() >= patience => {
                return Ok(Sent::Refused(Some(look)))
            }
            After::Wait => {}
            After::Next => return Ok(Sent::Next(look)),
            After::Past | After::Refused if look.captcha => {
                return Ok(Sent::Ended(SignInEnd::Captcha))
            }
            After::Past => return Ok(Sent::Past),
            After::Refused => return Ok(Sent::Refused(Some(look))),
        }
    }
}

/// Why a picture was not taken; `safe_browser_error` words it for agents.
pub const SHOWS_SECRET: &str = "the page shows the test account's password";

/// Before a picture: what is typed of `secrets` is dotted in every field.
/// Fails when the page itself shows one of them as text, or cannot be looked
/// at, so no picture has it.
pub(super) async fn hide_typed(
    state: &BrowserPage,
    secrets: &[Zeroizing<String>],
) -> Result<(), String> {
    if secrets.is_empty() {
        return Ok(());
    }
    let list: Vec<&str> = secrets.iter().map(|secret| secret.as_str()).collect();
    let list = Zeroizing::new(json!(list).to_string());
    let script = format!(
        r#"((secrets) => {{
  const roots = [document];
  for (let at = 0; at < roots.length && roots.length < 60; at += 1) {{
    for (const one of roots[at].querySelectorAll("*")) if (one.shadowRoot) roots.push(one.shadowRoot);
  }}
  let shown = false;
  for (const root of roots) {{
    for (const field of root.querySelectorAll("input, textarea")) {{
      if (secrets.some((secret) => field.value.includes(secret))) field.style.setProperty("-webkit-text-security", "disc", "important");
    }}
    const text = root === document ? document.body?.innerText : Array.from(root.children).map((child) => child.innerText || "").join("\n");
    if (secrets.some((secret) => String(text || "").includes(secret) && Array.from(secret).length >= {least})) shown = true;
  }}
  return {{ shown }};
}})({list})"#,
        least = crate::test_secrets::MIN_CHARS,
        list = list.as_str()
    );
    let raw = eval_page(state, script, BROWSER_CONTEXT_TIMEOUT)
        .await
        .map_err(|_| "Browser snapshot could not be captured".to_string())?;
    let shown = serde_json::from_str::<serde_json::Value>(&raw)
        .ok()
        .and_then(|answer| answer.get("shown")?.as_bool());
    match shown {
        Some(false) => Ok(()),
        Some(true) => Err(SHOWS_SECRET.to_string()),
        None => Err("Browser snapshot could not be captured".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(step: Step) -> Look {
        Look {
            step,
            load: 1.0,
            ready: true,
            ..Default::default()
        }
    }

    const NOW: Duration = Duration::ZERO;
    const LONG: Duration = Duration::from_secs(5);

    #[test]
    fn a_slow_page_is_waited_for_and_only_a_real_refusal_ends_it() {
        let sent = look(Step::Password);
        assert_eq!(after(&sent, &sent, LONG, LONG), After::Wait, "still sending");
        assert_eq!(after(&sent, &sent, STEP_WAIT, LONG), After::Refused);
        let mut error = sent.clone();
        error.refused = true;
        assert_eq!(after(&sent, &error, NOW, NOW), After::Wait);
        assert_eq!(after(&sent, &error, LONG, LONG), After::Refused);
        assert_eq!(after(&error, &error, LONG, LONG), After::Wait, "it was there before");
        let mut again = sent.clone();
        again.load = 2.0;
        assert_eq!(after(&sent, &again, LONG, LONG), After::Refused, "the form came back");
    }

    #[test]
    fn past_the_form_is_in_and_past_the_login_alone_waits_more() {
        let password = look(Step::Password);
        let gone = look(Step::None);
        assert_eq!(after(&password, &gone, LONG, NOW), After::Wait);
        assert_eq!(after(&password, &gone, LONG, LONG), After::Past);
        assert_eq!(after(&look(Step::User), &gone, LONG, LONG), After::Wait);
        let mut loading = gone.clone();
        loading.ready = false;
        assert_eq!(after(&password, &loading, LONG, LONG), After::Wait);
        assert_eq!(after(&password, &look(Step::Code), LONG, LONG), After::Next);
    }

    #[test]
    fn a_code_is_typed_only_once() {
        assert!(take_code("test-once", 10));
        assert!(!take_code("test-once", 10));
        assert!(!take_code("test-once", 9));
        assert!(take_code("test-once", 11));
        assert!(take_code("test-other", 10));
    }

    #[test]
    fn what_the_script_answers_is_read_and_carries_no_text() {
        let answer = r#"{"step":"code","ok":true,"press":"done","captcha":false,"refused":true,"origin":"http://localhost:3000","load":12.5,"ready":true,"byApp":true,"byMessage":false}"#;
        let look: Look = serde_json::from_str(answer).unwrap();
        assert!(look.step == Step::Code && look.ok && look.refused && look.by_app);
        assert_eq!(SCRIPT.matches("__INPUT__").count(), 1);
        for step in [Step::User, Step::Password, Step::Code, Step::Other, Step::None] {
            assert!(SCRIPT.contains(&format!("\"{}\"", step.wire())), "{step:?}");
        }
    }
}
