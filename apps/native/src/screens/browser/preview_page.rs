//! An HTML file of the project drawn by the Browser's engine on the stage,
//! apart from the Browser: a throwaway store of its own, the project's
//! folder served under `dccpreview://` (its CSS, images and scripts load by
//! their relative paths, and nothing outside the folder does), web
//! addresses allowed for frames and scripts, and a link the person follows
//! opening outside, in the default browser.

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};

use futures::channel::mpsc::UnboundedSender;

use super::page::{PageEvent, WryPage};

pub const SCHEME: &str = "dccpreview";

/// Where the project's folder is served. Windows serves a custom scheme
/// over `http://<scheme>.localhost`.
#[cfg(target_os = "windows")]
const BASE: &str = "http://dccpreview.localhost/";
#[cfg(not(target_os = "windows"))]
const BASE: &str = "dccpreview://localhost/";

/// A followed link (`<a href>` to the web) goes to the app, not the page.
const LINKS_OUTSIDE: &str = r#"
document.addEventListener('click', function (event) {
  if (event.defaultPrevented || event.button !== 0) return;
  var link = event.target && event.target.closest && event.target.closest('a[href]');
  if (!link || !/^(https?:|mailto:)/i.test(link.href)) return;
  event.preventDefault();
  window.ipc.postMessage(link.href);
}, true);
"#;

fn encode_segment(segment: &str) -> String {
    segment
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

fn decode(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = std::str::from_utf8(bytes.get(at + 1..at + 3)?).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            decoded.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

/// The address a file of the project (relative to its folder) opens at.
pub fn preview_url(relative: &str) -> String {
    let path: Vec<String> = relative
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(encode_segment)
        .collect();
    format!("{BASE}{}", path.join("/"))
}

/// Whether `relative` is an HTML page to preview.
pub fn is_html(relative: &str) -> bool {
    Path::new(relative)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("html") || extension.eq_ignore_ascii_case("htm")
        })
}

/// A link that leaves the preview for the default browser or mail app.
pub fn goes_outside(url: &str) -> bool {
    let url = url.trim().to_ascii_lowercase();
    url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:")
}

/// The page may go to the project's own files, a frame or a script's web
/// address, or what the engine makes itself; never another local file or
/// an app's own scheme.
pub fn navigation_allowed(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with(BASE)
        || lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("about:")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
}

fn content_type(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "pdf" => "application/pdf",
        "txt" | "md" => "text/plain; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "xml" => "application/xml",
        "wasm" => "application/wasm",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

/// A file of the folder asked at `path` (the URL's): its status, type and
/// bytes. Nothing outside the folder (`..`, a link that leaves it) is read.
pub fn serve(root: &Path, path: &str) -> (u16, &'static str, Vec<u8>) {
    const MISSING: (u16, &str, Vec<u8>) = (404, "text/plain; charset=utf-8", Vec::new());
    let Some(relative) = decode(path) else {
        return MISSING;
    };
    let relative = PathBuf::from(relative.trim_start_matches('/'));
    if relative
        .components()
        .any(|component| !matches!(component, Component::Normal(_)))
    {
        return MISSING;
    }
    let (Ok(root), Ok(mut file)) = (root.canonicalize(), root.join(&relative).canonicalize())
    else {
        return MISSING;
    };
    if file.is_dir() {
        file = file.join("index.html");
    }
    if !file.starts_with(&root) {
        return MISSING;
    }
    match std::fs::read(&file) {
        Ok(bytes) => (200, content_type(&file), bytes),
        Err(_) => MISSING,
    }
}

fn respond(root: &Path, path: &str) -> wry::http::Response<Cow<'static, [u8]>> {
    let (status, kind, bytes) = serve(root, path);
    wry::http::Response::builder()
        .status(status)
        .header("Content-Type", kind)
        // Read again on each reload: the agent rewrites the file.
        .header("Cache-Control", "no-store")
        .body(Cow::Owned(bytes))
        .unwrap_or_else(|_| wry::http::Response::new(Cow::Borrowed(&[][..])))
}

/// What the preview page shows: a file of the project's folder, or a
/// reply's HTML block held in memory, cut off from the network
/// (`block_page`).
#[derive(Clone)]
pub enum PreviewSource {
    Folder { root: PathBuf, relative: String },
    Block(std::sync::Arc<str>),
}

/// The page as a child of `window`, showing `source`. Followed links come
/// back on `outside` (and, for a block, each refused web address, marked
/// `block_page::BLOCKED`); loading on `events`.
pub fn open(
    window: &gpui::Window,
    source: &PreviewSource,
    outside: UnboundedSender<String>,
    events: UnboundedSender<PageEvent>,
) -> Result<WryPage, String> {
    let links = outside.clone();
    let windows = outside;
    let loads = events.clone();
    let builder = match source.clone() {
        PreviewSource::Folder { root, relative } => wry::WebViewBuilder::new()
            .with_custom_protocol(SCHEME.to_string(), move |_, request| {
                respond(&root, request.uri().path())
            })
            .with_url(preview_url(&relative))
            .with_navigation_handler(|url| navigation_allowed(&url)),
        PreviewSource::Block(html) => wry::WebViewBuilder::new()
            .with_custom_protocol(SCHEME.to_string(), move |_, request| {
                super::block_page::respond(&html, request.uri().path())
            })
            .with_url(preview_url("index.html"))
            .with_navigation_handler(|url| super::block_page::navigation_allowed(&url, BASE))
            .with_initialization_script(super::block_page::REPORT_BLOCKED),
    };
    let builder = builder
        .with_visible(false)
        .with_incognito(true)
        .with_initialization_script(LINKS_OUTSIDE)
        .with_ipc_handler(move |request| {
            let body = request.body();
            if body.starts_with(super::block_page::BLOCKED) || goes_outside(body) {
                let _ = links.unbounded_send(body.clone());
            }
        })
        .with_new_window_req_handler(move |url, _| {
            if goes_outside(&url) {
                let _ = windows.unbounded_send(url);
            }
            wry::NewWindowResponse::Deny
        })
        .with_on_page_load_handler(move |event, url| {
            let _ = loads.unbounded_send(match event {
                wry::PageLoadEvent::Started => PageEvent::Loading(url),
                wry::PageLoadEvent::Finished => PageEvent::Loaded(url),
            });
        });
    WryPage::build(builder, window, super::popup::Popups::new(events))
}

/// WebKitGTK needs GTK, started once and run between GPUI's frames.
#[cfg(target_os = "linux")]
pub fn prepare(cx: &mut gpui::App) -> Result<(), String> {
    super::linux::ensure_gtk(cx)
}

#[cfg(not(target_os = "linux"))]
pub fn prepare(_: &mut gpui::App) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_served_and_nothing_outside_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("projeto");
        std::fs::create_dir_all(root.join("relatório/assets")).unwrap();
        std::fs::write(root.join("relatório/index.html"), "<h1>oi</h1>").unwrap();
        std::fs::write(root.join("relatório/assets/app.css"), "h1{}").unwrap();
        std::fs::write(dir.path().join("segredo.txt"), "não").unwrap();

        let url = preview_url("relatório/index.html");
        assert!(url.ends_with("/relat%C3%B3rio/index.html"), "{url}");
        let path = url.trim_start_matches(BASE);
        let (status, kind, bytes) = serve(&root, &format!("/{path}"));
        assert_eq!((status, kind), (200, "text/html; charset=utf-8"));
        assert_eq!(bytes, b"<h1>oi</h1>");
        let (_, kind, _) = serve(&root, "/relat%C3%B3rio/assets/app.css");
        assert_eq!(kind, "text/css; charset=utf-8");
        // A folder serves its index.
        assert_eq!(serve(&root, "/relat%C3%B3rio/").0, 200);
        // Nothing above the folder, by `..` or by a link out of it.
        assert_eq!(serve(&root, "/../segredo.txt").0, 404);
        assert_eq!(
            serve(&root, "/relat%C3%B3rio/%2E%2E/%2E%2E/segredo.txt").0,
            404
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("segredo.txt"), root.join("atalho"))
                .unwrap();
            assert_eq!(serve(&root, "/atalho").0, 404);
        }
        assert_eq!(serve(&root, "/falta.html").0, 404);
    }

    #[test]
    fn the_page_stays_on_its_files_and_the_web() {
        assert!(is_html("docs/Relatório.HTML"));
        assert!(is_html("a.htm"));
        assert!(!is_html("a.md"));
        assert!(navigation_allowed(&preview_url("outra.html")));
        assert!(navigation_allowed("https://cdn.example.com/chart.js"));
        assert!(navigation_allowed("about:blank"));
        assert!(!navigation_allowed("file:///etc/passwd"));
        assert!(!navigation_allowed("vscode://file/x"));
        assert!(goes_outside("https://lithealth.com.br/"));
        assert!(goes_outside("mailto:a@b.c"));
        assert!(!goes_outside(&preview_url("outra.html")));
    }
}
