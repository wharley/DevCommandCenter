//! What a test needs of the open page besides clicking and typing: whether
//! a text shows yet, the viewport's width, and a project file in the page's
//! file field. Each checks the scope, the page's lifecycle and the agent's
//! grant like any other action (`browser_commands`).

use super::*;

/// A page this wide or narrower is a phone's.
pub const PHONE_WIDTH: u32 = 390;
pub const MIN_VIEWPORT: u32 = 320;
pub const MAX_VIEWPORT: u32 = 1920;
pub const MAX_UPLOAD_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageLook {
    /// How many times the text shows in the page now.
    pub found: bool,
    pub url: String,
}

/// The page the agent may act on now: its lifecycle and URL.
pub(super) async fn acting_page(
    state: &BrowserPage,
    sessions: &SessionCommandState,
    workspace_id: &str,
    session_id: &str,
) -> Result<(u64, String), String> {
    validate_scope(sessions, workspace_id, Some(session_id)).await?;
    let snapshot = current_snapshot(state)?;
    if !browser_page_is_operable(state, snapshot.visible)? {
        return Err("browser is not visible".to_string());
    }
    require_current_lifecycle(
        state,
        workspace_id,
        Some(session_id),
        snapshot.lifecycle_token,
        "browser context lifecycle is stale",
    )?;
    require_browser_control_grant(
        state,
        workspace_id,
        Some(session_id),
        snapshot.lifecycle_token,
        Instant::now(),
    )?;
    Ok((snapshot.lifecycle_token, snapshot.url.unwrap_or_default()))
}

fn page_error(error: PageEvalError) -> String {
    match error {
        PageEvalError::NotOpen(message) => message,
        PageEvalError::Start(_) => "browser action failed".to_string(),
        PageEvalError::Timeout => "browser action timed out".to_string(),
        PageEvalError::Cancelled => "browser action confirmation was cancelled".to_string(),
    }
}

/// Visible text only, spaces folded and case ignored, as a person reads it.
fn look_script(text: &str) -> Result<String, String> {
    let wanted = serde_json::to_string(text).map_err(|_| "browser text is invalid".to_string())?;
    Ok(format!(
        r#"(() => {{
  const fold = (value) => String(value || "").replace(/\s+/g, " ").trim().toLowerCase();
  const body = document.body;
  return {{ found: !!body && fold(body.innerText).includes(fold({wanted})), url: String(location.href).slice(0, 2048) }};
}})()"#
    ))
}

/// Whether `text` shows in the page now. A page between two loads shows
/// nothing yet.
pub async fn page_shows(
    state: &BrowserPage,
    sessions: &SessionCommandState,
    workspace_id: &str,
    session_id: &str,
    text: &str,
) -> Result<PageLook, String> {
    let _operation = state.operation_lock.lock().await;
    let (_, url) = acting_page(state, sessions, workspace_id, session_id).await?;
    match eval_page(state, look_script(text)?, BROWSER_CONTEXT_TIMEOUT).await {
        Ok(raw) => Ok(serde_json::from_str(&raw).unwrap_or(PageLook { found: false, url })),
        Err(PageEvalError::NotOpen(message)) => Err(message),
        Err(_) => Ok(PageLook { found: false, url }),
    }
}

/// The page at this width, in its own pixels; none puts it back to the
/// panel's. The page lays itself out again, so its map is spent.
pub async fn set_page_width(
    state: &BrowserPage,
    sessions: &SessionCommandState,
    workspace_id: &str,
    session_id: &str,
    width: Option<u32>,
) -> Result<(), String> {
    let _operation = state.operation_lock.lock().await;
    let (token, _) = acting_page(state, sessions, workspace_id, session_id).await?;
    invalidate_semantic_map_for_scope(state, workspace_id, Some(session_id));
    remote_input(
        token,
        dcc_http::BridgeOpKind::Width { width },
        Duration::from_secs(3),
        "this Browser cannot change its width",
    )
    .await
    .map(|_| ())
}

fn upload_script(
    name: &str,
    kind: &str,
    base64: &str,
    field: usize,
    expected_url: &str,
) -> Result<String, String> {
    let literal = |value: &str| {
        serde_json::to_string(value).map_err(|_| "browser upload is invalid".to_string())
    };
    let (name, kind, bytes, url) = (
        literal(name)?,
        literal(kind)?,
        literal(base64)?,
        literal(expected_url)?,
    );
    Ok(format!(
        r#"(() => {{
  if (window.location.href !== {url}) return {{ ok: false, reason: "stale" }};
  const fields = [...document.querySelectorAll('input[type="file"]')];
  const field = fields[{field}];
  if (!field) return {{ ok: false, reason: "incompatible" }};
  if (field.disabled) return {{ ok: false, reason: "disabled" }};
  const raw = atob({bytes});
  const data = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) data[i] = raw.charCodeAt(i);
  const held = new DataTransfer();
  held.items.add(new File([data], {name}, {{ type: {kind} }}));
  field.files = held.files;
  field.dispatchEvent(new Event("input", {{ bubbles: true }}));
  field.dispatchEvent(new Event("change", {{ bubbles: true }}));
  return {{ ok: field.files.length === 1, reason: "ok" }};
}})()"#
    ))
}

/// Puts a file in the page's file field number `field` (from 0).
#[allow(clippy::too_many_arguments)]
pub async fn put_file(
    state: &BrowserPage,
    sessions: &SessionCommandState,
    workspace_id: &str,
    session_id: &str,
    name: &str,
    kind: &str,
    bytes: &[u8],
    field: usize,
) -> Result<(), String> {
    use base64::Engine;
    if bytes.len() > MAX_UPLOAD_BYTES {
        return Err("the file is too large".to_string());
    }
    let _operation = state.operation_lock.lock().await;
    let (_, url) = acting_page(state, sessions, workspace_id, session_id).await?;
    let base64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    let script = upload_script(name, kind, &base64, field, &url)?;
    invalidate_semantic_map_for_scope(state, workspace_id, Some(session_id));
    let raw = eval_page(state, script, BROWSER_CONTEXT_TIMEOUT)
        .await
        .map_err(page_error)?;
    parse_browser_action_callback(&raw).map_err(|error| match error.as_str() {
        "browser action target is incompatible" => {
            "the page has no such file field; open the form that has it first".to_string()
        }
        _ => error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_an_agent_writes_stays_text_in_the_page() {
        let look = look_script("\"); alert(1); (\"").unwrap();
        assert!(look.contains(r#"fold("\"); alert(1); (\"")"#), "{look}");
        let put = upload_script("a\".png", "image/png", "QUJD", 1, "https://a.test/x").unwrap();
        assert!(put.contains(r#"new File([data], "a\".png", { type: "image/png" })"#));
        assert!(put.contains("fields[1]"));
        assert!(put.contains(r#"window.location.href !== "https://a.test/x""#));
    }
}
