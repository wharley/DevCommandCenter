//! The page of a test that waits for the person, on their phone: a CAPTCHA,
//! or a sign-in only they can do. Only a page in this machine's own browser,
//! only while that test waits (`waits`, looked at on every request), and
//! only what a finger and a keyboard do.
//!
//! The phone asks for one picture at a time and for the next once it has
//! it, so a slow link shows a late page and never a queue of old ones.
//! Nothing typed is kept, logged or told to the agent.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use dcc_core::domain::test_run::{TestCode, TestRunPhase};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::machine_browser_host::phone::{self, PhoneStep};
use crate::machine_browser_host::{ask, Act, Command, Watching};
use crate::test_runs::test_runs;

/// (workspace, session)
type Scope = (String, String);

/// How long a request waits for something new to show.
const LOOK_WAIT: Duration = Duration::from_secs(12);
/// The phone went away without saying so.
const UNSEEN: Duration = Duration::from_secs(20);
const TICK: Duration = Duration::from_secs(1);
/// Pictures of the page at its size before are still on their way.
const RESIZING: Duration = Duration::from_secs(2);
/// The first pictures still have the page laid out for its old size.
const SETTLING: Duration = Duration::from_millis(150);
const MAX_TOUCHES: usize = 64;
const MAX_TEXT: usize = 4_000;
/// Past this it is a paste: put in at once, not key by key.
const TYPED: usize = 40;

/// Why the page does not show.
#[derive(Debug, PartialEq, Eq)]
pub enum Gone {
    /// The test no longer waits for the person.
    NotWaiting,
    /// It waits, but its page closed.
    Closed,
}

/// What a finger or the keyboard did, in the page's own pixels.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Touch {
    Tap { x: f64, y: f64 },
    Scroll { x: f64, y: f64, dx: f64, dy: f64 },
    Text { text: String },
    Key { key: Key },
    /// The option chosen in the list a tap answered with.
    Choose { index: u32 },
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Key {
    Enter,
    Backspace,
    Tab,
}

#[derive(Clone, Default)]
struct Shown {
    rev: u64,
    /// The `rev` that brought the picture.
    picture_rev: u64,
    picture: Option<Arc<Value>>,
    address: String,
    secure: bool,
    loading: bool,
    closed: bool,
}

impl Shown {
    fn show(&mut self, picture: Value) {
        self.rev += 1;
        self.picture_rev = self.rev;
        self.picture = Some(Arc::new(picture));
    }
}

struct Page {
    scope: Scope,
    shown: watch::Receiver<Shown>,
    size: (u32, u32),
    seen: Arc<Mutex<Instant>>,
    /// Each screen that shows it and the size it asked for. The newest one
    /// sizes the page; an earlier one shows it as it is, or two phones would
    /// take the size from each other for as long as both look.
    screens: HashMap<String, (u32, u32)>,
}

type Pages = tokio::sync::Mutex<HashMap<String, Page>>;

fn pages() -> &'static Pages {
    static PAGES: OnceLock<Pages> = OnceLock::new();
    PAGES.get_or_init(Pages::default)
}

/// Whether this test waits for the person on its page now.
fn waits(id: &str, session: &str) -> bool {
    test_runs().of(id, session).is_some_and(|live| {
        live.run.phase == TestRunPhase::NeedsPerson
            && live.run.phone_page
            && live.run.code != TestCode::Typing
    })
}

/// Whether the task's page can be shown on a phone: it is in this machine's
/// own browser.
pub async fn can_show(workspace: &str, session: &str) -> bool {
    let scope = (workspace.to_string(), session.to_string());
    phone::ask(|reply| PhoneStep::Has { scope, reply })
        .await
        .unwrap_or(false)
}

/// Whether the person has the page on the phone now.
pub async fn is_seen(id: &str) -> bool {
    pages().lock().await.contains_key(id)
}

/// The page leaves the phone, and has its own size back when this returns.
pub async fn leave(id: &str) {
    // Held until its size is back: opened again meanwhile, the page would
    // take the phone's size and then lose it.
    let mut pages = pages().lock().await;
    let Some(page) = pages.remove(id) else {
        return;
    };
    let scope = page.scope;
    phone::ask(|reply| PhoneStep::Leave { scope, reply }).await;
}

/// The page as it is once something changed since `after` (0: as it is
/// now), or the same `rev` when nothing did for a while.
pub async fn look(
    workspace: &str,
    session: &str,
    id: &str,
    after: u64,
    screen: &str,
    size: (u32, u32),
) -> Result<Value, Gone> {
    let (mut shown, seen) = opened(workspace, session, id, screen, size).await?;
    let mark = || {
        if let Ok(mut seen) = seen.lock() {
            *seen = Instant::now();
        }
    };
    mark();
    let news = shown.wait_for(|now| now.closed || (now.rev > after && now.picture.is_some()));
    let _ = tokio::time::timeout(LOOK_WAIT, news).await;
    mark();
    // It may have gone on, or been stopped, while this waited.
    if !waits(id, session) {
        return Err(Gone::NotWaiting);
    }
    let now = shown.borrow().clone();
    if now.closed {
        return Err(Gone::Closed);
    }
    Ok(told(&now, after))
}

fn told(now: &Shown, after: u64) -> Value {
    let mut answer = json!({
        "rev": now.rev,
        "address": now.address,
        "secure": now.secure,
        "loading": now.loading,
    });
    if let Some(picture) = now.picture.as_ref().filter(|_| now.picture_rev > after) {
        answer["picture"] = picture.as_ref().clone();
    }
    answer
}

async fn opened(
    workspace: &str,
    session: &str,
    id: &str,
    screen: &str,
    size: (u32, u32),
) -> Result<(watch::Receiver<Shown>, Arc<Mutex<Instant>>), Gone> {
    // Held while it opens: a second request waits for the same page.
    let mut pages = pages().lock().await;
    if !waits(id, session) {
        return Err(Gone::NotWaiting);
    }
    let mut screens = HashMap::new();
    if let Some(page) = pages.get_mut(id) {
        if page.shown.has_changed().is_ok() {
            let asked_before = page.screens.insert(screen.to_string(), size) == Some(size);
            if asked_before || page.size == size {
                return Ok((page.shown.clone(), page.seen.clone()));
            }
            screens = std::mem::take(&mut page.screens);
        }
    }
    screens.insert(screen.to_string(), size);
    let scope = (workspace.to_string(), session.to_string());
    let asked = scope.clone();
    let watching = phone::ask(|reply| PhoneStep::Open {
        scope: asked,
        size,
        reply,
    })
    .await
    .ok_or(Gone::Closed)?
    .map_err(|_| Gone::Closed)?;
    // Always past what this page showed before: a phone that comes back asks
    // for what is newer than the last it had.
    let (tell, shown) = watch::channel(Shown {
        rev: chrono::Utc::now().timestamp_millis().unsigned_abs(),
        ..Shown::default()
    });
    let seen = Arc::new(Mutex::new(Instant::now()));
    tokio::spawn(follow(
        id.to_string(),
        session.to_string(),
        size,
        watching,
        tell,
        seen.clone(),
    ));
    let page = Page {
        scope,
        shown: shown.clone(),
        size,
        seen: seen.clone(),
        screens,
    };
    pages.insert(id.to_string(), page);
    Ok((shown, seen))
}

/// Keeps what the page shows until the phone leaves it, goes away, or the
/// test no longer waits.
async fn follow(
    id: String,
    session: String,
    size: (u32, u32),
    mut watching: Watching,
    tell: watch::Sender<Shown>,
    seen: Arc<Mutex<Instant>>,
) {
    let opened = Instant::now();
    let mut tick = tokio::time::interval(TICK);
    let mut first = None;
    loop {
        tokio::select! {
            biased;
            event = watching.events.recv() => {
                // Nobody sends any more: `leave`, or it opened again.
                let Some((name, data)) = event else { return };
                tell.send_if_modified(|shown| happened(shown, &name, &data));
                if name == "closed" {
                    break;
                }
            }
            _ = watching.ready.notified() => {
                let picture = watching.frame.lock().ok().and_then(|mut slot| slot.take());
                let Some(picture) = picture else { continue };
                let other = picture["width"].as_f64() != Some(f64::from(size.0));
                if other && opened.elapsed() < RESIZING {
                    continue;
                }
                if opened.elapsed() < SETTLING {
                    first = Some(picture);
                    continue;
                }
                first = None;
                tell.send_modify(|shown| shown.show(picture));
            }
            _ = tokio::time::sleep(SETTLING.saturating_sub(opened.elapsed())), if first.is_some() => {
                if let Some(picture) = first.take() {
                    tell.send_modify(|shown| shown.show(picture));
                }
            }
            _ = tick.tick() => {
                let unseen = seen.lock().map(|at| at.elapsed() > UNSEEN).unwrap_or(true);
                if unseen || !waits(&id, &session) {
                    break;
                }
            }
        }
    }
    drop(tell);
    let ours = pages()
        .lock()
        .await
        .get(&id)
        .is_some_and(|page| Arc::ptr_eq(&page.seen, &seen));
    if ours {
        leave(&id).await;
    }
}

/// `true` when the phone has something else to show.
fn happened(shown: &mut Shown, name: &str, data: &Value) -> bool {
    let before = (shown.address.clone(), shown.secure, shown.loading, shown.closed);
    match name {
        "page" => {
            if let Some((address, secure)) = data["url"].as_str().map(address) {
                shown.address = address;
                shown.secure = secure;
            }
            if let Some(loading) = data["loading"].as_bool() {
                shown.loading = loading;
            }
        }
        "failed" => shown.loading = false,
        "closed" => shown.closed = true,
        _ => {}
    }
    let news = before != (shown.address.clone(), shown.secure, shown.loading, shown.closed);
    if news {
        shown.rev += 1;
    }
    news
}

/// Where the page is, without what an address may carry (a token in its
/// query), and whether over https.
fn address(url: &str) -> (String, bool) {
    let Ok(url) = url::Url::parse(url) else {
        return (String::new(), false);
    };
    let Some(host) = url.host_str() else {
        return (String::new(), false);
    };
    let port = url.port().map(|port| format!(":{port}")).unwrap_or_default();
    let path = url.path().trim_end_matches('/');
    (format!("{host}{port}{path}"), url.scheme() == "https")
}

/// What the person did on the page. The answer brings a `<select>`'s list to
/// choose from (`select`), or the field a tap landed on (`field`), for the
/// phone's keyboard.
pub async fn touch(session: &str, id: &str, touches: Vec<Touch>) -> Result<Value, Gone> {
    if !waits(id, session) {
        return Err(Gone::NotWaiting);
    }
    // Only on a page the phone is showing: what it touches is what it sees.
    let scope = match pages().lock().await.get(id) {
        Some(page) => {
            if let Ok(mut seen) = page.seen.lock() {
                *seen = Instant::now();
            }
            page.scope.clone()
        }
        None => return Err(Gone::Closed),
    };
    let tapped = touches.iter().any(|one| matches!(one, Touch::Tap { .. }));
    let mut acts = acts(touches);
    if tapped {
        acts.push(Act::Evaluate { script: FIELD.into() });
    }
    let answer = ask(|reply| Command::Act { scope, acts, reply })
        .await
        .and_then(Result::ok)
        .ok_or(Gone::Closed)?;
    let mut said = json!({});
    if answer["select"].is_object() {
        said["select"] = answer["select"].clone();
    } else if tapped {
        said["field"] = phone::evaluated(&answer);
    }
    Ok(said)
}

/// Whether this is something a phone sends.
pub fn fits(touches: &[Touch]) -> bool {
    touches.len() <= MAX_TOUCHES
        && touches.iter().all(|one| match one {
            Touch::Text { text } => text.chars().count() <= MAX_TEXT,
            _ => true,
        })
}

fn acts(touches: Vec<Touch>) -> Vec<Act> {
    let mut acts = Vec::new();
    for touch in touches {
        match touch {
            Touch::Tap { x, y } => {
                for (action, button) in [("move", "none"), ("down", "left"), ("up", "left")] {
                    acts.push(Act::Mouse {
                        action: action.into(),
                        x,
                        y,
                        button: Some(button.into()),
                        clicks: None,
                        modifiers: 0,
                    });
                }
            }
            Touch::Scroll { x, y, dx, dy } => acts.push(Act::Wheel {
                x,
                y,
                dx,
                dy,
                modifiers: 0,
            }),
            Touch::Text { text } => typed(&text, &mut acts),
            Touch::Key { key } => acts.push(Act::Key {
                key: format!("{key:?}"),
                modifiers: 0,
            }),
            Touch::Choose { index } => acts.push(Act::Choose { index }),
        }
    }
    acts
}

/// Key by key where a key makes it, so a page that moves on at each digit
/// does; accents, emoji and pastes go in as text.
fn typed(text: &str, acts: &mut Vec<Act>) {
    let paste = text.chars().count() > TYPED;
    let mut whole = String::new();
    let flush = |whole: &mut String, acts: &mut Vec<Act>| {
        if !whole.is_empty() {
            acts.push(Act::Text { text: std::mem::take(whole) });
        }
    };
    for one in text.chars() {
        if !paste && (one.is_ascii_graphic() || one == ' ') {
            flush(&mut whole, acts);
            acts.push(Act::Key { key: one.to_string(), modifiers: 0 });
        } else if one == '\n' && !paste {
            flush(&mut whole, acts);
            acts.push(Act::Key { key: "Enter".into(), modifiers: 0 });
        } else {
            whole.push(one);
        }
    }
    flush(&mut whole, acts);
}

/// The field that has the focus: which keyboard it takes and where it ends.
/// `frame` is one inside another site's frame, which cannot be read.
const FIELD: &str = r#"(() => {
  let at = document.activeElement, top = 0;
  while (at) {
    if (at.shadowRoot && at.shadowRoot.activeElement) { at = at.shadowRoot.activeElement; continue; }
    if (at.tagName !== 'IFRAME') break;
    let inner = null;
    try { inner = at.contentDocument && at.contentDocument.activeElement; } catch {}
    if (!inner) return { kind: 'frame', bottom: top + at.getBoundingClientRect().bottom };
    top += at.getBoundingClientRect().top;
    at = inner;
  }
  if (!at || at.disabled || at.readOnly) return null;
  const type = (at.getAttribute && at.getAttribute('type') || 'text').toLowerCase();
  const mode = (at.inputMode || '').toLowerCase();
  let kind = null;
  if (at.isContentEditable || at.tagName === 'TEXTAREA') kind = 'text';
  else if (at.tagName === 'INPUT') {
    if (type === 'password') kind = 'password';
    else if (type === 'email' || mode === 'email') kind = 'email';
    else if (['number', 'tel'].includes(type) || ['numeric', 'tel', 'decimal'].includes(mode)) kind = 'number';
    else if (['text', 'search', 'url', 'date', 'time', 'month', 'week', 'datetime-local'].includes(type)) kind = 'text';
  }
  return kind && { kind, bottom: top + at.getBoundingClientRect().bottom };
})()"#;

#[cfg(test)]
#[path = "test_page_tests.rs"]
mod tests;
