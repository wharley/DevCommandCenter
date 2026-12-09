//! One page tab of the person's browser, attached for the length of one
//! agent call: read it with the per-task Browser's context script, and act
//! with trusted DevTools input (`Input.*`) under focus emulation, which
//! reaches a covered or background tab without bringing the browser to the
//! front (measured on Chrome 159 and Dia 1.60).

use base64::Engine;
use dcc_core::domain::browser_context::{bound_context, browser_context_script, BoundedContext};
use serde_json::{json, Value};

use super::connection::CdpConnection;
use super::ChromeCdpError;

pub struct Page<'a> {
    connection: &'a CdpConnection,
    session: String,
}

impl<'a> Page<'a> {
    pub async fn attach(
        connection: &'a CdpConnection,
        target_id: &str,
    ) -> Result<Page<'a>, ChromeCdpError> {
        let answer = connection
            .call(
                "Target.attachToTarget",
                json!({ "targetId": target_id, "flatten": true }),
                None,
            )
            .await?;
        let session = answer["sessionId"]
            .as_str()
            .ok_or_else(|| ChromeCdpError::Handshake("no page session".into()))?
            .to_string();
        Ok(Self {
            connection,
            session,
        })
    }

    /// Lets the tab go; the browser connection stays for the next call.
    pub async fn detach(self) {
        let _ = self
            .connection
            .call(
                "Target.detachFromTarget",
                json!({ "sessionId": self.session }),
                None,
            )
            .await;
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value, ChromeCdpError> {
        self.connection
            .call(method, params, Some(&self.session))
            .await
    }

    /// Runs a fixed DCC script in the page and returns its value. A page
    /// exception is an error, its text not passed on.
    pub async fn evaluate(&self, expression: &str) -> Result<Value, ChromeCdpError> {
        let answer = self
            .call(
                "Runtime.evaluate",
                json!({ "expression": expression, "returnByValue": true, "awaitPromise": false }),
            )
            .await?;
        if answer.get("exceptionDetails").is_some() {
            return Err(ChromeCdpError::Remote {
                code: 0,
                message: "the page script failed".into(),
            });
        }
        Ok(answer["result"]["value"].clone())
    }

    /// The page as the per-task Browser reads it: visible text and a map of
    /// the visible controls, bounded and cleaned on this side.
    pub async fn context(&self) -> Result<BoundedContext, ChromeCdpError> {
        let place = self.evaluate("[location.href, document.title]").await?;
        let url = place[0].as_str().unwrap_or_default().to_string();
        let title = place[1].as_str().map(str::to_string);
        let raw = self.evaluate(&browser_context_script()).await?;
        let raw = match raw {
            Value::String(text) => text,
            other => other.to_string(),
        };
        bound_context(&raw, &url, title.as_deref())
            .map_err(|message| ChromeCdpError::Remote { code: 0, message })
    }

    async fn with_focus_emulation<T>(
        &self,
        action: impl std::future::Future<Output = Result<T, ChromeCdpError>>,
    ) -> Result<T, ChromeCdpError> {
        self.call(
            "Emulation.setFocusEmulationEnabled",
            json!({ "enabled": true }),
        )
        .await?;
        let result = action.await;
        let _ = self
            .call(
                "Emulation.setFocusEmulationEnabled",
                json!({ "enabled": false }),
            )
            .await;
        result
    }

    /// A left click at a point of the viewport, in CSS pixels.
    pub async fn click_at(&self, x: f64, y: f64) -> Result<(), ChromeCdpError> {
        self.with_focus_emulation(async {
            self.call(
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseMoved", "x": x, "y": y }),
            )
            .await?;
            for kind in ["mousePressed", "mouseReleased"] {
                self.call(
                    "Input.dispatchMouseEvent",
                    json!({ "type": kind, "x": x, "y": y, "button": "left", "clickCount": 1 }),
                )
                .await?;
            }
            Ok(())
        })
        .await
    }

    /// Text into whatever has focus, as typed (it replaces a selection).
    pub async fn insert_text(&self, text: &str) -> Result<(), ChromeCdpError> {
        self.with_focus_emulation(async {
            self.call("Input.insertText", json!({ "text": text }))
                .await
                .map(|_| ())
        })
        .await
    }

    pub async fn press(&self, key: Key) -> Result<(), ChromeCdpError> {
        let spec = key.spec();
        self.with_focus_emulation(async {
            let mut down = json!({
                "type": if spec.text.is_some() { "keyDown" } else { "rawKeyDown" },
                "key": spec.key,
                "code": spec.code,
                "windowsVirtualKeyCode": spec.key_code,
                "modifiers": spec.modifiers,
            });
            if let Some(text) = spec.text {
                down["text"] = json!(text);
                down["unmodifiedText"] = json!(text);
            }
            self.call("Input.dispatchKeyEvent", down).await?;
            self.call(
                "Input.dispatchKeyEvent",
                json!({
                    "type": "keyUp",
                    "key": spec.key,
                    "code": spec.code,
                    "windowsVirtualKeyCode": spec.key_code,
                    "modifiers": spec.modifiers,
                }),
            )
            .await
            .map(|_| ())
        })
        .await
    }

    /// A wheel scroll at the middle of the viewport, in CSS pixels.
    pub async fn scroll(&self, delta_x: f64, delta_y: f64) -> Result<(), ChromeCdpError> {
        let size = self.evaluate("[innerWidth, innerHeight]").await?;
        let x = size[0].as_f64().unwrap_or(400.0) / 2.0;
        let y = size[1].as_f64().unwrap_or(300.0) / 2.0;
        self.call(
            "Input.dispatchMouseEvent",
            json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": delta_x, "deltaY": delta_y }),
        )
        .await
        .map(|_| ())
    }

    pub async fn navigate(&self, url: &str) -> Result<(), ChromeCdpError> {
        let answer = self.call("Page.navigate", json!({ "url": url })).await?;
        match answer["errorText"].as_str() {
            Some(error) if !error.is_empty() => Err(ChromeCdpError::Remote {
                code: 0,
                message: error.chars().take(200).collect(),
            }),
            _ => Ok(()),
        }
    }

    pub async fn reload(&self) -> Result<(), ChromeCdpError> {
        self.call("Page.reload", json!({})).await.map(|_| ())
    }

    /// The tab's viewport as PNG; current even when the window is covered.
    pub async fn screenshot(&self) -> Result<Vec<u8>, ChromeCdpError> {
        let answer = self
            .call("Page.captureScreenshot", json!({ "format": "png" }))
            .await?;
        let data = answer["data"].as_str().unwrap_or_default();
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|_| ChromeCdpError::Remote {
                code: 0,
                message: "the screenshot was unreadable".into(),
            })
    }
}

/// The keys an agent may press, as the per-task Browser offers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Enter,
    Tab,
    ShiftTab,
    Escape,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Backspace,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Space,
}

struct KeySpec {
    key: &'static str,
    code: &'static str,
    key_code: u32,
    text: Option<&'static str>,
    modifiers: u32,
}

impl Key {
    pub const NAMES: &'static [&'static str] = &[
        "Enter",
        "Tab",
        "Shift+Tab",
        "Escape",
        "ArrowUp",
        "ArrowDown",
        "ArrowLeft",
        "ArrowRight",
        "Backspace",
        "Delete",
        "Home",
        "End",
        "PageUp",
        "PageDown",
        "Space",
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "Enter" => Self::Enter,
            "Tab" => Self::Tab,
            "Shift+Tab" => Self::ShiftTab,
            "Escape" => Self::Escape,
            "ArrowUp" => Self::ArrowUp,
            "ArrowDown" => Self::ArrowDown,
            "ArrowLeft" => Self::ArrowLeft,
            "ArrowRight" => Self::ArrowRight,
            "Backspace" => Self::Backspace,
            "Delete" => Self::Delete,
            "Home" => Self::Home,
            "End" => Self::End,
            "PageUp" => Self::PageUp,
            "PageDown" => Self::PageDown,
            "Space" => Self::Space,
            _ => return None,
        })
    }

    fn spec(self) -> KeySpec {
        let (key, code, key_code, text) = match self {
            Self::Enter => ("Enter", "Enter", 13, Some("\r")),
            Self::Tab | Self::ShiftTab => ("Tab", "Tab", 9, None),
            Self::Escape => ("Escape", "Escape", 27, None),
            Self::ArrowUp => ("ArrowUp", "ArrowUp", 38, None),
            Self::ArrowDown => ("ArrowDown", "ArrowDown", 40, None),
            Self::ArrowLeft => ("ArrowLeft", "ArrowLeft", 37, None),
            Self::ArrowRight => ("ArrowRight", "ArrowRight", 39, None),
            Self::Backspace => ("Backspace", "Backspace", 8, None),
            Self::Delete => ("Delete", "Delete", 46, None),
            Self::Home => ("Home", "Home", 36, None),
            Self::End => ("End", "End", 35, None),
            Self::PageUp => ("PageUp", "PageUp", 33, None),
            Self::PageDown => ("PageDown", "PageDown", 34, None),
            Self::Space => (" ", "Space", 32, Some(" ")),
        };
        // DevTools modifier bits: Alt 1, Ctrl 2, Meta 4, Shift 8.
        let modifiers = if self == Self::ShiftTab { 8 } else { 0 };
        KeySpec {
            key,
            code,
            key_code,
            text,
            modifiers,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome_cdp::connection::tests::fake_browser;

    #[test]
    fn every_offered_key_parses_and_unknown_ones_do_not() {
        for name in Key::NAMES {
            assert!(Key::parse(name).is_some(), "{name}");
        }
        assert_eq!(Key::parse("F12"), None);
        assert_eq!(Key::ShiftTab.spec().modifiers, 8);
        assert_eq!(Key::Enter.spec().text, Some("\r"));
    }

    #[tokio::test]
    async fn a_page_session_carries_every_call() {
        let connection = CdpConnection::open(fake_browser(&[]).await).await.unwrap();
        // The fake answers attach with an echo, not a session id.
        assert!(Page::attach(&connection, "T1").await.is_err());
        let page = Page {
            connection: &connection,
            session: "S9".into(),
        };
        let value = page.call("Runtime.evaluate", json!({})).await.unwrap();
        assert_eq!(value["session"], "S9");
        page.click_at(10.0, 20.0).await.unwrap();
        page.press(Key::Enter).await.unwrap();
    }
}
