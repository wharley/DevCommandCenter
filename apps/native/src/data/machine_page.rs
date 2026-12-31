//! A machine task's page as this Mac's Browser shows it: the page lives in
//! the machine's own browser (`machine_browser_host`), its picture comes on
//! the machine's channel (`/api/v1/machines/:id/machine/browser/view`) and
//! what the person does goes back as acts (`/api/v1/machine/browser/act`),
//! as T3's Browser shows a server's page.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use base64::Engine;
use futures::channel::mpsc::UnboundedSender;
use gpui::RenderImage;
use serde_json::{Value, json};

use super::browser_bridge::ControlStatus;
use super::desktop_api::{ApiError, BROWSER_VIEW, DesktopApi};
use super::sse::{Body, SseFrames};

/// The picture comes many times a second; a stream quiet this long is gone.
const READ_TIMEOUT: Duration = Duration::from_secs(45);

/// What the machine says of the page the panel shows.
pub enum ViewEvent {
    /// The stream is up.
    Connected,
    /// The stream ended: the panel watches again in a while (longer when
    /// the machine's browser is `not_ready`).
    Ended { not_ready: bool },
    Picture {
        image: Arc<RenderImage>,
        /// The page's size in CSS pixels; the picture is sharper.
        width: u32,
        height: u32,
    },
    Page {
        url: Option<String>,
        loading: Option<bool>,
        title: Option<String>,
    },
    /// The main frame could not load this address.
    Failed { url: String },
    /// A file field asked for files (`DOM.setFileInputFiles` on `id`).
    FileChooser { id: i64, multiple: bool },
    /// DCC signs this test account in on the page; none: no longer.
    SigningIn { name: Option<String> },
    /// A download finished on the machine (`size`) or is still coming.
    Download {
        id: String,
        name: String,
        size: Option<u64>,
    },
    /// The machine's browser cannot open: `step` says why
    /// (needsAdmin, installing, missing, failed).
    Unavailable { step: String, message: String },
}

/// The task's page on its machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub machine: String,
    pub workspace: String,
    pub session: String,
}

impl Scope {
    fn api(&self) -> Result<DesktopApi, ApiError> {
        Ok(DesktopApi::load()
            .ok_or(ApiError::DesktopClosed)?
            .on_machine(&self.machine))
    }

    fn body(&self, rest: Value) -> Value {
        let mut body = json!({ "workspaceId": self.workspace, "sessionId": self.session });
        if let (Some(body), Value::Object(rest)) = (body.as_object_mut(), rest) {
            body.extend(rest);
        }
        body
    }

    /// What the person did, in order; the answer carries `select`,
    /// `copied` or `evaluated` when an act has one.
    pub fn act(&self, acts: &[Value]) -> Result<Value, ApiError> {
        self.api()?.post(
            "/api/v1/machine/browser/act",
            &self.body(json!({ "acts": acts })),
        )
    }

    /// The person's files for the file field `chooser`.
    pub fn send_files(&self, chooser: i64, files: &[(String, Vec<u8>)]) -> Result<(), ApiError> {
        let engine = base64::engine::general_purpose::STANDARD;
        let files: Vec<Value> = files
            .iter()
            .map(|(name, bytes)| json!({ "name": name, "data": engine.encode(bytes) }))
            .collect();
        self.api()?.post(
            "/api/v1/machine/browser/files",
            &self.body(json!({ "chooser": chooser, "files": files })),
        )?;
        Ok(())
    }

    /// A finished download's name and bytes.
    pub fn download(&self, id: &str) -> Result<(String, Vec<u8>), ApiError> {
        let answer = self.api()?.get(&format!(
            "/api/v1/machine/browser/downloads/{}",
            super::desktop_api::encode(id)
        ))?;
        let name = answer["name"].as_str().unwrap_or("download").to_string();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(answer["data"].as_str().unwrap_or_default())
            .map_err(|_| ApiError::Failed("the download came broken".into()))?;
        Ok((name, bytes))
    }

    /// Arms (`Some(true)`), disarms or reads the agent's control of it.
    pub fn control(&self, armed: Option<bool>) -> Result<ControlStatus, ApiError> {
        DesktopApi::decoded(self.api()?.post(
            "/api/v1/machine/browser/control",
            &self.body(json!({ "armed": armed })),
        )?)
    }

    /// The stream's path: `url` is opened now, `fallback` only on a tab
    /// that shows nothing yet.
    fn view_path(&self, size: (u32, u32), url: Option<&str>, fallback: Option<&str>) -> String {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        query
            .append_pair("workspaceId", &self.workspace)
            .append_pair("sessionId", &self.session)
            .append_pair("width", &size.0.to_string())
            .append_pair("height", &size.1.to_string());
        if let Some(url) = url {
            query.append_pair("url", url);
        }
        if let Some(fallback) = fallback {
            query.append_pair("fallback", fallback);
        }
        format!("{BROWSER_VIEW}{}", query.finish())
    }
}

/// Watches the page while kept; dropping it ends the stream, and the
/// machine stops drawing pictures nobody sees.
pub struct Viewer {
    stop: Arc<AtomicBool>,
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Watches at `size` until the stream ends (`ViewEvent::Ended`): `url`
/// opens now, `fallback` on a tab that shows nothing yet.
pub fn view(
    scope: Scope,
    size: (u32, u32),
    url: Option<String>,
    fallback: Option<String>,
    events: UnboundedSender<ViewEvent>,
) -> Viewer {
    let stop = Arc::new(AtomicBool::new(false));
    let viewer = Viewer { stop: stop.clone() };
    if cfg!(test) {
        return viewer;
    }
    thread::spawn(move || {
        let path = scope.view_path(size, url.as_deref(), fallback.as_deref());
        let opened = scope
            .api()
            .and_then(|api| api.open_stream(&path, READ_TIMEOUT));
        let not_ready = match opened {
            Ok((reader, chunked)) => match read(Body::new(reader, chunked), &stop, &events) {
                Read::Gone => return,
                Read::NotReady => true,
                Read::Dropped => false,
            },
            Err(_) => false,
        };
        if !stop.load(Ordering::Relaxed) {
            let _ = events.unbounded_send(ViewEvent::Ended { not_ready });
        }
    });
    viewer
}

enum Read {
    /// Nobody watches any more.
    Gone,
    /// The machine's browser is not ready: asked again later.
    NotReady,
    Dropped,
}

fn read(mut body: Body, stop: &AtomicBool, events: &UnboundedSender<ViewEvent>) -> Read {
    use std::io::Read as _;
    let mut frames = SseFrames::default();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut connected = false;
    let mut not_ready = false;
    loop {
        while let Some((name, data)) = frames.next_frame() {
            let Ok(data) = serde_json::from_str::<Value>(&data) else {
                continue;
            };
            let Some(event) = event(&name, &data) else {
                continue;
            };
            not_ready |= matches!(event, ViewEvent::Unavailable { .. });
            if !connected && !not_ready {
                connected = true;
                if events.unbounded_send(ViewEvent::Connected).is_err() {
                    return Read::Gone;
                }
            }
            if events.unbounded_send(event).is_err() {
                return Read::Gone;
            }
        }
        if stop.load(Ordering::Relaxed) {
            return Read::Gone;
        }
        match body.read(&mut buffer) {
            Ok(0) | Err(_) if not_ready => return Read::NotReady,
            Ok(0) | Err(_) => return Read::Dropped,
            Ok(read) => frames.feed(&buffer[..read]),
        }
    }
}

fn text(data: &Value, key: &str) -> Option<String> {
    data.get(key).and_then(Value::as_str).map(str::to_string)
}

/// One event of the stream as the panel reads it.
fn event(name: &str, data: &Value) -> Option<ViewEvent> {
    Some(match name {
        "frame" => {
            let jpeg = base64::engine::general_purpose::STANDARD
                .decode(data["data"].as_str()?)
                .ok()?;
            ViewEvent::Picture {
                image: picture(&jpeg)?,
                width: data["width"].as_u64()? as u32,
                height: data["height"].as_u64()? as u32,
            }
        }
        "page" => ViewEvent::Page {
            url: text(data, "url"),
            loading: data.get("loading").and_then(Value::as_bool),
            title: text(data, "title"),
        },
        "failed" => ViewEvent::Failed {
            url: text(data, "url")?,
        },
        "fileChooser" => ViewEvent::FileChooser {
            id: data["id"].as_i64()?,
            multiple: data["multiple"].as_bool().unwrap_or(false),
        },
        "signingIn" => ViewEvent::SigningIn {
            name: text(data, "name"),
        },
        "download" => ViewEvent::Download {
            id: text(data, "id")?,
            name: text(data, "name")?,
            size: data["size"].as_u64(),
        },
        "unavailable" => ViewEvent::Unavailable {
            step: text(data, "step").unwrap_or_else(|| "failed".into()),
            message: text(data, "message").unwrap_or_default(),
        },
        _ => return None,
    })
}

/// A JPEG made ready for GPUI (BGRA), decoded here, off the app's thread.
fn picture(jpeg: &[u8]) -> Option<Arc<RenderImage>> {
    let mut pixels = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
        .ok()?
        .to_rgba8();
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope() -> Scope {
        Scope {
            machine: "m".into(),
            workspace: "w 1".into(),
            session: "s".into(),
        }
    }

    #[test]
    fn the_view_asks_its_size_and_where_to_open() {
        assert_eq!(
            scope().view_path((900, 600), Some("http://localhost:3000/a?b=1"), None),
            "/api/v1/machine/browser/view?workspaceId=w+1&sessionId=s&width=900&height=600&url=http%3A%2F%2Flocalhost%3A3000%2Fa%3Fb%3D1"
        );
        assert!(
            scope()
                .view_path((10, 10), None, Some("https://a.b"))
                .ends_with("&fallback=https%3A%2F%2Fa.b")
        );
    }

    #[test]
    fn a_picture_comes_upright_in_gpuis_colors() {
        let mut jpeg = Vec::new();
        image::RgbImage::from_pixel(4, 2, image::Rgb([250, 10, 10]))
            .write_to(
                &mut std::io::Cursor::new(&mut jpeg),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        let image = picture(&jpeg).unwrap();
        let size = image.size(0);
        assert_eq!((size.width.0, size.height.0), (4, 2));
        let bytes = image.as_bytes(0).unwrap();
        // Blue, green, red, alpha.
        assert!(
            bytes[0] < 40 && bytes[2] > 220 && bytes[3] == 255,
            "{bytes:?}"
        );
        assert!(picture(b"not a jpeg").is_none());
    }

    #[test]
    fn the_streams_events_read_as_the_panel_needs_them() {
        assert!(matches!(
            event("page", &json!({ "url": "http://a", "loading": true })),
            Some(ViewEvent::Page {
                url: Some(_),
                loading: Some(true),
                title: None
            })
        ));
        assert!(matches!(
            event("fileChooser", &json!({ "id": 7, "multiple": true })),
            Some(ViewEvent::FileChooser {
                id: 7,
                multiple: true
            })
        ));
        assert!(matches!(
            event(
                "download",
                &json!({ "id": "g", "name": "a.csv", "size": null })
            ),
            Some(ViewEvent::Download { size: None, .. })
        ));
        assert!(matches!(
            event("signingIn", &json!({ "name": "Lojista" })),
            Some(ViewEvent::SigningIn { name: Some(name) }) if name == "Lojista"
        ));
        assert!(matches!(
            event("signingIn", &json!({ "name": null })),
            Some(ViewEvent::SigningIn { name: None })
        ));
        assert!(matches!(
            event(
                "unavailable",
                &json!({ "step": "needsAdmin", "message": "m" })
            ),
            Some(ViewEvent::Unavailable { .. })
        ));
        assert!(event("frame", &json!({ "data": "%%" })).is_none());
        assert!(event("other", &json!({})).is_none());
    }
}
