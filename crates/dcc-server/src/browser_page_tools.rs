//! `dcc_browser_wait`, `dcc_browser_resize` and `dcc_browser_upload`: what
//! testing as a person takes besides the Browser's own actions. A file goes
//! to a page only during a test the person allowed (`test_runs`), and only
//! one of the task's own checkout.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};

use super::{BrowserMcpBridge, TokenBinding, ToolDispatch};
use crate::browser_commands::page_ops::{
    page_shows, put_file, set_page_width, MAX_UPLOAD_BYTES, MAX_VIEWPORT, MIN_VIEWPORT, PHONE_WIDTH,
};
use crate::browser_commands::BrowserAuditGrantState;

pub(super) const WAIT: &str = "dcc_browser_wait";
pub(super) const RESIZE: &str = "dcc_browser_resize";
pub(super) const UPLOAD: &str = "dcc_browser_upload";
#[cfg(test)]
pub(super) const NAMES: [&str; 3] = [WAIT, RESIZE, UPLOAD];

const MAX_WAIT_SECONDS: u64 = 30;
const DEFAULT_WAIT_SECONDS: u64 = 10;
const LOOK_EVERY: Duration = Duration::from_millis(400);
const MAX_TEXT_CHARS: usize = 200;
const TABLET_WIDTH: u32 = 820;
const DESKTOP_WIDTH: u32 = 1280;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WaitArgs {
    text: String,
    #[serde(default)]
    gone: bool,
    #[serde(default)]
    timeout_seconds: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResizeArgs {
    #[serde(default)]
    preset: Option<String>,
    #[serde(default)]
    width: Option<u32>,
}

impl ResizeArgs {
    /// The width asked for; `Some(None)` is the panel's own.
    fn wanted(&self) -> Option<Option<u32>> {
        match (self.preset.as_deref(), self.width) {
            (Some("phone"), None) => Some(Some(PHONE_WIDTH)),
            (Some("tablet"), None) => Some(Some(TABLET_WIDTH)),
            (Some("desktop"), None) => Some(Some(DESKTOP_WIDTH)),
            (Some("reset"), None) => Some(None),
            (None, Some(width)) if (MIN_VIEWPORT..=MAX_VIEWPORT).contains(&width) => {
                Some(Some(width))
            }
            _ => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UploadArgs {
    path: String,
    #[serde(default)]
    field: Option<usize>,
}

enum Call {
    Wait(WaitArgs),
    Resize(Option<u32>),
    Upload(UploadArgs),
}

fn parse(name: &str, arguments: Option<&Value>) -> Option<Call> {
    let arguments = arguments.cloned().unwrap_or_else(|| json!({}));
    match name {
        WAIT => {
            let args: WaitArgs = serde_json::from_value(arguments).ok()?;
            (!args.text.trim().is_empty()
                && args.text.chars().count() <= MAX_TEXT_CHARS
                && args
                    .timeout_seconds
                    .is_none_or(|seconds| (1..=MAX_WAIT_SECONDS).contains(&seconds)))
            .then_some(Call::Wait(args))
        }
        RESIZE => serde_json::from_value::<ResizeArgs>(arguments)
            .ok()?
            .wanted()
            .map(Call::Resize),
        UPLOAD => {
            let args: UploadArgs = serde_json::from_value(arguments).ok()?;
            (!args.path.trim().is_empty()
                && args.path.len() <= 1024
                && args.field.is_none_or(|field| (1..=20).contains(&field)))
            .then_some(Call::Upload(args))
        }
        _ => None,
    }
}

pub(super) fn is_page_tool(name: &str) -> bool {
    matches!(name, WAIT | RESIZE | UPLOAD)
}

pub(super) fn is_well_formed(name: &str, arguments: Option<&Value>) -> bool {
    parse(name, arguments).is_some()
}

pub(super) fn rpc_timeout(name: &str) -> Option<Duration> {
    is_page_tool(name).then_some(Duration::from_secs(MAX_WAIT_SECONDS + 15))
}

pub(super) fn definitions() -> [Value; 3] {
    [
        json!({
            "name": WAIT,
            "description": "Wait until a text shows in the open DCC Browser page (or, with gone, until it no longer does), instead of reading the context again and again: after a submit, a slow load, a spinner. Case and spacing are ignored. It answers as soon as it happens, or says it did not within timeoutSeconds (default 10). Read dcc_browser_context afterwards for fresh anchors.",
            "inputSchema": {"type":"object","additionalProperties":false,"properties":{
                "text":{"type":"string","minLength":1,"maxLength":MAX_TEXT_CHARS},
                "gone":{"type":"boolean"},
                "timeoutSeconds":{"type":"integer","minimum":1,"maximum":MAX_WAIT_SECONDS}
            },"required":["text"]},
            "annotations": {"readOnlyHint":true,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false}
        }),
        json!({
            "name": RESIZE,
            "description": "Show the open DCC Browser page at another width, to test it as on a phone (390), a tablet (820) or a desktop (1280): one preset, or a width in CSS pixels. It changes the layout only, not the device: touch and the user agent stay the same. Put it back with preset reset when you are done. Read dcc_browser_context afterwards for fresh anchors.",
            "inputSchema": {"type":"object","additionalProperties":false,"properties":{
                "preset":{"type":"string","enum":["phone","tablet","desktop","reset"]},
                "width":{"type":"integer","minimum":MIN_VIEWPORT,"maximum":MAX_VIEWPORT}
            }},
            "annotations": {"readOnlyHint":false,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false}
        }),
        json!({
            "name": UPLOAD,
            "description": "During a test (dcc_test_start), choose a file for the page's file field, as a person would in the file dialog. path is relative to this task's checkout; hidden files and files outside it are refused, up to 4 MB. field is which file field of the page, counted from 1 (default 1). Read dcc_browser_context afterwards to see that the page took it.",
            "inputSchema": {"type":"object","additionalProperties":false,"properties":{
                "path":{"type":"string","minLength":1,"maxLength":1024},
                "field":{"type":"integer","minimum":1,"maximum":20}
            },"required":["path"]},
            "annotations": {"readOnlyHint":false,"destructiveHint":false,"idempotentHint":false,"openWorldHint":true}
        }),
    ]
}

/// A file of the checkout an agent may give a page: inside it with links
/// followed, and no part of the way hidden (`.env`, `.git`).
fn project_file(checkout: &Path, path: &str) -> Result<PathBuf, String> {
    let root = checkout
        .canonicalize()
        .map_err(|_| "this task's folder is unavailable".to_string())?;
    let file = root
        .join(path.trim())
        .canonicalize()
        .map_err(|_| "there is no such file in this task's checkout".to_string())?;
    let inside = file
        .strip_prefix(&root)
        .map_err(|_| "the file is outside this task's checkout".to_string())?;
    if inside
        .components()
        .any(|part| part.as_os_str().to_string_lossy().starts_with('.'))
    {
        return Err("hidden files are not given to a page".to_string());
    }
    let known = file.metadata().map_err(|error| error.to_string())?;
    if !known.is_file() {
        return Err("that is not a file".to_string());
    }
    if known.len() > MAX_UPLOAD_BYTES as u64 {
        return Err("the file is larger than 4 MB".to_string());
    }
    Ok(file)
}

fn file_kind(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "csv" => "text/csv",
        "txt" | "md" => "text/plain",
        "json" => "application/json",
        "xml" => "application/xml",
        "zip" => "application/zip",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}

fn done(text: String) -> ToolDispatch {
    ToolDispatch::executed(
        json!({"content":[{"type":"text","text":text}]}),
        BrowserAuditGrantState::NotApplicable,
    )
}

pub(super) async fn run(
    bridge: &BrowserMcpBridge,
    binding: &TokenBinding,
    name: &str,
    arguments: Option<Value>,
) -> ToolDispatch {
    let Some(call) = parse(name, arguments.as_ref()) else {
        return ToolDispatch::rejected();
    };
    if !bridge.lease_is_current(binding) {
        return ToolDispatch::rejected();
    }
    let page = bridge
        .browser
        .page(&binding.workspace_id, Some(&binding.session_id));
    let (task, session) = (binding.workspace_id.as_str(), binding.session_id.as_str());
    let result = match call {
        Call::Wait(args) => {
            let limit = Duration::from_secs(args.timeout_seconds.unwrap_or(DEFAULT_WAIT_SECONDS));
            let started = Instant::now();
            loop {
                let look =
                    match page_shows(&page, &bridge.sessions, task, session, &args.text).await {
                        Ok(look) => look,
                        Err(error) => break Err(error),
                    };
                if look.found != args.gone {
                    break Ok(format!(
                        "{} after {:.1}s, at {}. Read dcc_browser_context for fresh anchors.",
                        if args.gone { "Gone" } else { "It shows" },
                        started.elapsed().as_secs_f32(),
                        look.url
                    ));
                }
                if started.elapsed() >= limit {
                    break Ok(format!(
                        "Not within {}s: the text {} at {}. Read dcc_browser_context to see what the page shows instead.",
                        limit.as_secs(),
                        if args.gone { "still shows" } else { "does not show" },
                        look.url
                    ));
                }
                tokio::time::sleep(LOOK_EVERY).await;
            }
        }
        Call::Resize(width) => set_page_width(&page, &bridge.sessions, task, session, width)
            .await
            .map(|()| match width {
                Some(width) => format!("The page is {width} px wide now. Read dcc_browser_context for fresh anchors."),
                None => "The page is back to the panel's width. Read dcc_browser_context for fresh anchors.".to_string(),
            }),
        Call::Upload(args) => upload(bridge, binding, args).await,
    };
    match result {
        Ok(text) => done(text),
        Err(error) => ToolDispatch::computer_error(&error),
    }
}

async fn upload(
    bridge: &BrowserMcpBridge,
    binding: &TokenBinding,
    args: UploadArgs,
) -> Result<String, String> {
    if crate::test_runs::test_runs()
        .profile_for(&binding.session_id)
        .is_none()
    {
        return Err(
            "a file goes to a page only during a test: start one with dcc_test_start".to_string(),
        );
    }
    let place = super::test_run_tools::place(&bridge.sessions, &binding.session_id).await?;
    let file = project_file(Path::new(&place.checkout), &args.path)?;
    let bytes = tokio::fs::read(&file)
        .await
        .map_err(|error| error.to_string())?;
    let name = file
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    put_file(
        &bridge
            .browser
            .page(&binding.workspace_id, Some(&binding.session_id)),
        &bridge.sessions,
        &binding.workspace_id,
        &binding.session_id,
        &name,
        file_kind(&file),
        &bytes,
        args.field.unwrap_or(1) - 1,
    )
    .await?;
    Ok(format!(
        "{name} is in the file field. Read dcc_browser_context to see that the page took it."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_widths_and_short_waits_are_well_formed() {
        let ok = |name, arguments: Value| is_well_formed(name, Some(&arguments));
        assert!(ok(WAIT, json!({"text": "Pedido pago"})));
        assert!(ok(WAIT, json!({"text": "Aguarde", "gone": true, "timeoutSeconds": 30})));
        assert!(!ok(WAIT, json!({"text": " "})));
        assert!(!ok(WAIT, json!({"text": "a", "timeoutSeconds": 31})));
        assert!(ok(RESIZE, json!({"preset": "phone"})));
        assert!(ok(RESIZE, json!({"width": 500})));
        assert!(!ok(RESIZE, json!({"preset": "phone", "width": 500})));
        assert!(!ok(RESIZE, json!({"width": 10})));
        assert!(!ok(RESIZE, json!({})));
        assert!(ok(UPLOAD, json!({"path": "docs/logo.png", "field": 2})));
        assert!(!ok(UPLOAD, json!({"path": "a.png", "field": 0})));
        assert!(!ok(UPLOAD, json!({"path": "a.png", "url": "x"})));
    }

    #[test]
    fn a_page_gets_only_the_checkouts_own_visible_files() {
        let dir = tempfile::tempdir().unwrap();
        let checkout = dir.path().join("app");
        std::fs::create_dir_all(checkout.join("img")).unwrap();
        std::fs::write(checkout.join("img/logo.png"), b"x").unwrap();
        std::fs::write(checkout.join(".env"), b"SECRET=1").unwrap();
        std::fs::write(dir.path().join("outside.txt"), b"x").unwrap();
        assert!(project_file(&checkout, "img/logo.png").is_ok());
        assert!(project_file(&checkout, ".env").is_err());
        assert!(project_file(&checkout, "../outside.txt").is_err());
        assert!(project_file(&checkout, "img").is_err());
        assert!(project_file(&checkout, "none.txt").is_err());
        let outside = dir.path().join("outside.txt");
        assert!(project_file(&checkout, outside.to_str().unwrap()).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, checkout.join("link.txt")).unwrap();
            std::os::unix::fs::symlink(checkout.join(".env"), checkout.join("env.txt")).unwrap();
            assert!(project_file(&checkout, "link.txt").is_err());
            assert!(project_file(&checkout, "env.txt").is_err());
        }
    }
}
