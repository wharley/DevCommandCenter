//! Where a test's page ends up after it opens on a deploy, which may send
//! it on to another of its own addresses, and the cookies that get it past
//! a protected one (`dcc_infra::test_pass`).

use dcc_infra::test_pass::PassCookie;

use super::page_ops::acting_page;
use super::*;

const LOOK_EVERY: Duration = Duration::from_millis(400);
/// The same address for this long: it is where the page stays.
const SETTLED: Duration = Duration::from_millis(1_800);
const LAND_WAIT: Duration = Duration::from_secs(20);
const COOKIE_WAIT: Duration = Duration::from_secs(5);
const LOOK: &str =
    "({ origin: String(location.origin), ready: document.readyState === \"complete\" })";

#[derive(Default, Deserialize)]
#[serde(default)]
struct Look {
    origin: String,
    ready: bool,
}

/// The origin the page settles on; none when it never does.
pub async fn landed(
    state: &BrowserPage,
    sessions: &SessionCommandState,
    workspace_id: &str,
    session_id: &str,
) -> Option<String> {
    let started = Instant::now();
    let mut steady: Option<(String, Instant)> = None;
    while started.elapsed() < LAND_WAIT {
        tokio::time::sleep(LOOK_EVERY).await;
        let _operation = state.operation_lock.lock().await;
        acting_page(state, sessions, workspace_id, session_id).await.ok()?;
        let look = eval_page(state, LOOK.to_string(), BROWSER_CONTEXT_TIMEOUT)
            .await
            .ok()
            .and_then(|raw| serde_json::from_str::<Look>(&raw).ok())
            .filter(|look| look.ready && look.origin.starts_with("http"));
        steady = match (look, steady) {
            (Some(look), Some((origin, since))) if look.origin == origin => {
                if since.elapsed() >= SETTLED {
                    return Some(origin);
                }
                Some((origin, since))
            }
            (Some(look), _) => Some((look.origin, Instant::now())),
            (None, _) => None,
        };
    }
    None
}

/// Puts the cookies in the page's own profile and opens `url` with them.
pub async fn open_with_cookies(
    state: &BrowserPage,
    sessions: &SessionCommandState,
    workspace_id: &str,
    session_id: &str,
    cookies: Vec<PassCookie>,
    url: &str,
) -> Result<(), String> {
    let url = validate_browser_url(url)?;
    let _operation = state.operation_lock.lock().await;
    let (token, _) = acting_page(state, sessions, workspace_id, session_id).await?;
    let failure = "this Browser did not keep the deploy's cookies";
    let op = dcc_http::BridgeOpKind::Cookies { cookies };
    remote_input(token, op, COOKIE_WAIT, failure).await?;
    if let Ok(mut contexts) = state.contexts.lock() {
        let scope = scope_key(workspace_id, Some(session_id));
        mark_context_loading(contexts.entry(scope).or_default(), url.to_string());
    }
    page_driver(state)?.navigate(&url)
}
