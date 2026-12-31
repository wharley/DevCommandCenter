//! What the person does on the picture of a task's tab, from another
//! computer's Browser panel: the pointer, the wheel, the keyboard, the
//! address bar, the panel's size, and a `<select>`'s list (the browser here
//! draws none, so the panel shows its options and sends the one chosen).

use serde::Deserialize;
use serde_json::{json, Value};

use super::launch::SCALE;
use super::pipe::PipeCdp;

/// The largest page a panel may ask for, in CSS pixels.
const MAX_SIZE: (u32, u32) = (3840, 2160);
const MIN_SIZE: u32 = 100;
/// JPEG quality of the picture: sharp text, small enough for a slow link.
const QUALITY: u32 = 70;

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Act {
    /// `action`: move, down or up; `button`: left, middle, right or none.
    #[serde(rename_all = "camelCase")]
    Mouse {
        action: String,
        x: f64,
        y: f64,
        #[serde(default)]
        button: Option<String>,
        #[serde(default)]
        clicks: Option<u32>,
        #[serde(default)]
        modifiers: u32,
    },
    #[serde(rename_all = "camelCase")]
    Wheel {
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
        #[serde(default)]
        modifiers: u32,
    },
    /// A key by its name (`Enter`, `ArrowUp`…) or the character it types.
    #[serde(rename_all = "camelCase")]
    Key {
        key: String,
        #[serde(default)]
        modifiers: u32,
    },
    /// Text put in at once: a paste, or what an input method composed.
    Text {
        text: String,
    },
    Navigate {
        url: String,
    },
    Reload,
    Back,
    Forward,
    Resize {
        width: u32,
        height: u32,
    },
    /// The option chosen in the `<select>` list the panel showed.
    Choose {
        index: u32,
    },
    /// What is selected on the page, for the person's clipboard.
    Copy,
    /// A script's value as JSON (`evaluated`): the page read for the agent
    /// ("Enviar contexto da página ao agente").
    Evaluate {
        script: String,
    },
}

/// DevTools modifier bits: Alt 1, Ctrl 2, Meta 4, Shift 8.
const META: u32 = 4;
const SHIFT: u32 = 8;

/// The page size a panel asks for, within reason.
pub fn size(width: u32, height: u32) -> (u32, u32) {
    (
        width.clamp(MIN_SIZE, MAX_SIZE.0),
        height.clamp(MIN_SIZE, MAX_SIZE.1),
    )
}

/// Sizes the page to the panel and (re)starts its picture at that size.
pub async fn fit(cdp: &PipeCdp, session: &str, width: u32, height: u32) {
    let (width, height) = size(width, height);
    resize(cdp, session, width, height).await;
    watch(cdp, session, width, height).await;
}

/// The size these acts leave the page with, when they change it.
pub fn resized(acts: &[Act]) -> Option<(u32, u32)> {
    acts.iter().rev().find_map(|act| match act {
        Act::Resize { width, height } => Some(size(*width, *height)),
        _ => None,
    })
}

pub async fn resize(cdp: &PipeCdp, session: &str, width: u32, height: u32) {
    let _ = cdp
        .call(
            "Emulation.setDeviceMetricsOverride",
            json!({ "width": width, "height": height, "deviceScaleFactor": SCALE, "mobile": false }),
            Some(session),
        )
        .await;
}

/// Starts sending the page's picture, as sharp as the panel draws it.
pub async fn watch(cdp: &PipeCdp, session: &str, width: u32, height: u32) {
    let _ = cdp
        .call("Page.stopScreencast", json!({}), Some(session))
        .await;
    let _ = cdp
        .call(
            "Page.startScreencast",
            json!({
                "format": "jpeg",
                "quality": QUALITY,
                "maxWidth": (f64::from(width) * SCALE) as u32,
                "maxHeight": (f64::from(height) * SCALE) as u32,
            }),
            Some(session),
        )
        .await;
}

/// The page's picture at the page's own size, for whoever only keeps it.
pub async fn watch_small(cdp: &PipeCdp, session: &str, width: u32) {
    let _ = cdp
        .call(
            "Page.startScreencast",
            json!({ "format": "jpeg", "quality": QUALITY, "maxWidth": width, "maxHeight": width * 2 }),
            Some(session),
        )
        .await;
}

pub async fn unwatch(cdp: &PipeCdp, session: &str) {
    let _ = cdp
        .call("Page.stopScreencast", json!({}), Some(session))
        .await;
}

/// The person's acts, in order. The answer carries a `<select>` list to
/// show (`select`) or the copied text (`copied`).
pub async fn apply(cdp: &PipeCdp, session: &str, acts: Vec<Act>) -> Result<Value, String> {
    let mut answer = json!({});
    for act in acts {
        if let Some((key, value)) = one(cdp, session, act).await? {
            answer[key] = value;
        }
    }
    Ok(answer)
}

async fn one(
    cdp: &PipeCdp,
    session: &str,
    act: Act,
) -> Result<Option<(&'static str, Value)>, String> {
    let call = |method: &'static str, params: Value| cdp.call(method, params, Some(session));
    let failed = |error: crate::chrome_cdp::ChromeCdpError| error.to_string();
    match act {
        Act::Mouse {
            action,
            x,
            y,
            button,
            clicks,
            modifiers,
        } => {
            let button = button.unwrap_or_else(|| "none".into());
            // A select opens its list here, where nobody sees it: the panel
            // shows the options instead, and the press never reaches it.
            if action == "down" && button == "left" {
                if let Some(list) = select_at(cdp, session, x, y).await {
                    return Ok(Some(("select", list)));
                }
            }
            let kind = match action.as_str() {
                "down" => "mousePressed",
                "up" => "mouseReleased",
                _ => "mouseMoved",
            };
            let buttons = match (action.as_str(), button.as_str()) {
                ("down", "left") => 1,
                ("down", "right") => 2,
                ("down", "middle") => 4,
                _ => 0,
            };
            call(
                "Input.dispatchMouseEvent",
                json!({
                    "type": kind, "x": x, "y": y, "button": button, "buttons": buttons,
                    "clickCount": clicks.unwrap_or(if kind == "mouseMoved" { 0 } else { 1 }),
                    "modifiers": modifiers,
                }),
            )
            .await
            .map_err(failed)?;
        }
        Act::Wheel {
            x,
            y,
            dx,
            dy,
            modifiers,
        } => {
            call(
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy, "modifiers": modifiers }),
            )
            .await
            .map_err(failed)?;
        }
        Act::Key { key, modifiers } => {
            for event in key_events(&key, modifiers) {
                call("Input.dispatchKeyEvent", event)
                    .await
                    .map_err(failed)?;
            }
        }
        Act::Text { text } => {
            if !text.is_empty() {
                call("Input.insertText", json!({ "text": text }))
                    .await
                    .map_err(failed)?;
            }
        }
        Act::Navigate { url } => {
            call("Page.navigate", json!({ "url": address(&url) }))
                .await
                .map_err(failed)?;
        }
        Act::Reload => {
            call("Page.reload", json!({})).await.map_err(failed)?;
        }
        Act::Back | Act::Forward => {
            let script = if matches!(act, Act::Back) {
                "history.back()"
            } else {
                "history.forward()"
            };
            call("Runtime.evaluate", json!({ "expression": script }))
                .await
                .map_err(failed)?;
        }
        Act::Resize { width, height } => fit(cdp, session, width, height).await,
        Act::Choose { index } => {
            call(
                "Runtime.evaluate",
                json!({ "expression": CHOOSE.replace("INDEX", &index.to_string()), "userGesture": true }),
            )
            .await
            .map_err(failed)?;
        }
        Act::Evaluate { script } => {
            let answer = call(
                "Runtime.evaluate",
                json!({ "expression": script, "returnByValue": true, "awaitPromise": true }),
            )
            .await
            .map_err(failed)?;
            if answer.get("exceptionDetails").is_some() {
                return Err("browser page script failed".into());
            }
            let value = answer["result"]
                .get("value")
                .cloned()
                .unwrap_or(Value::Null);
            return Ok(Some(("evaluated", json!(value.to_string()))));
        }
        Act::Copy => {
            let answer = call(
                "Runtime.evaluate",
                json!({ "expression": SELECTED, "returnByValue": true }),
            )
            .await
            .map_err(failed)?;
            let text = answer["result"]["value"].as_str().unwrap_or_default();
            return Ok(Some(("copied", json!(text))));
        }
    }
    Ok(None)
}

/// What the address bar holds, as an address: a bare host gets its scheme
/// (`localhost:3000` is the task's own server, over plain http).
pub fn address(typed: &str) -> String {
    let typed = typed.trim();
    if typed.contains("://") || typed.starts_with("about:") || typed.starts_with("data:") {
        return typed.to_string();
    }
    let local = ["localhost", "127.0.0.1", "[::1]", "0.0.0.0"]
        .iter()
        .any(|host| {
            typed == *host
                || typed.starts_with(&format!("{host}:"))
                || typed.starts_with(&format!("{host}/"))
        });
    if local {
        format!("http://{typed}")
    } else {
        format!("https://{typed}")
    }
}

/// The DevTools key events for one key press with these modifiers. Editing
/// shortcuts (⌘A, ⌘Z…) go as the editor's own commands, as on a Mac.
pub fn key_events(key: &str, modifiers: u32) -> Vec<Value> {
    let named = named_key(key);
    let mut chars = key.chars();
    let single = match (chars.next(), chars.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    };
    let command = (modifiers & META != 0)
        .then(|| {
            match (
                single.map(|c| c.to_ascii_lowercase()),
                modifiers & SHIFT != 0,
            ) {
                (Some('a'), _) => Some("selectAll"),
                (Some('z'), false) => Some("undo"),
                (Some('z'), true) => Some("redo"),
                (Some('x'), _) => Some("cut"),
                (Some('c'), _) => Some("copy"),
                _ => None,
            }
        })
        .flatten();
    let (key_name, code, key_code, text) = match (named, single) {
        (Some(named), _) => named,
        (None, Some(c)) => {
            let upper = c.to_ascii_uppercase();
            let code = if c.is_ascii_alphabetic() {
                format!("Key{upper}")
            } else if c.is_ascii_digit() {
                format!("Digit{c}")
            } else {
                String::new()
            };
            let key_code = if c.is_ascii_alphanumeric() {
                upper as u32
            } else {
                0
            };
            (key.to_string(), code, key_code, Some(key.to_string()))
        }
        (None, None) => return Vec::new(),
    };
    // With ⌘ or Ctrl a character types nothing.
    let typing = text.filter(|_| modifiers & (META | 2) == 0);
    let mut down = json!({
        "type": if typing.is_some() { "keyDown" } else { "rawKeyDown" },
        "key": key_name, "code": code, "windowsVirtualKeyCode": key_code,
        "nativeVirtualKeyCode": key_code, "modifiers": modifiers,
    });
    if let Some(text) = &typing {
        down["text"] = json!(text);
        down["unmodifiedText"] = json!(text);
    }
    if let Some(command) = command {
        down["commands"] = json!([command]);
    }
    let up = json!({
        "type": "keyUp", "key": key_name, "code": code,
        "windowsVirtualKeyCode": key_code, "nativeVirtualKeyCode": key_code, "modifiers": modifiers,
    });
    vec![down, up]
}

fn named_key(key: &str) -> Option<(String, String, u32, Option<String>)> {
    let (name, code, key_code, text) = match key {
        "Enter" => ("Enter", "Enter", 13, Some("\r")),
        "Tab" => ("Tab", "Tab", 9, None),
        "Escape" => ("Escape", "Escape", 27, None),
        "Backspace" => ("Backspace", "Backspace", 8, None),
        "Delete" => ("Delete", "Delete", 46, None),
        "ArrowUp" => ("ArrowUp", "ArrowUp", 38, None),
        "ArrowDown" => ("ArrowDown", "ArrowDown", 40, None),
        "ArrowLeft" => ("ArrowLeft", "ArrowLeft", 37, None),
        "ArrowRight" => ("ArrowRight", "ArrowRight", 39, None),
        "Home" => ("Home", "Home", 36, None),
        "End" => ("End", "End", 35, None),
        "PageUp" => ("PageUp", "PageUp", 33, None),
        "PageDown" => ("PageDown", "PageDown", 34, None),
        " " | "Space" => (" ", "Space", 32, Some(" ")),
        _ => return None,
    };
    Some((
        name.to_string(),
        code.to_string(),
        key_code,
        text.map(str::to_string),
    ))
}

/// The `<select>` under this point, its list as the panel shows it, and
/// focused so the choice lands on it. Not for one that shows its options
/// itself (multiple, or a size), a disabled one, or one with nothing to
/// choose: those take the press as any element does.
async fn select_at(cdp: &PipeCdp, session: &str, x: f64, y: f64) -> Option<Value> {
    let script = SELECT_AT
        .replace("X_AT", &format!("{x}"))
        .replace("Y_AT", &format!("{y}"));
    let answer = cdp
        .call(
            "Runtime.evaluate",
            json!({ "expression": script, "returnByValue": true }),
            Some(session),
        )
        .await
        .ok()?;
    let list = answer["result"]["value"].clone();
    list.get("options")?
        .as_array()
        .filter(|options| !options.is_empty())?;
    Some(list)
}

const SELECT_AT: &str = r#"(() => {
  let element = document.elementFromPoint(X_AT, Y_AT);
  while (element && element.shadowRoot) {
    const inner = element.shadowRoot.elementFromPoint(X_AT, Y_AT);
    if (!inner || inner === element) break;
    element = inner;
  }
  const select = element && element.closest && element.closest('select');
  if (!select || select.multiple || select.size > 1 || select.disabled) return null;
  const options = Array.from(select.options)
    .filter((option) => !option.hidden)
    .map((option) => ({ label: option.label || option.text, disabled: option.disabled, index: option.index }));
  if (!options.length) return null;
  select.focus();
  const box = select.getBoundingClientRect();
  return { options, selected: select.selectedIndex, x: box.left, y: box.top, width: box.width, height: box.height };
})()"#;

const CHOOSE: &str = r#"(() => {
  const select = document.activeElement;
  if (!select || select.tagName !== 'SELECT' || !select.options[INDEX] || select.options[INDEX].disabled) return false;
  if (select.selectedIndex !== INDEX) {
    select.selectedIndex = INDEX;
    select.dispatchEvent(new Event('input', { bubbles: true }));
    select.dispatchEvent(new Event('change', { bubbles: true }));
  }
  return true;
})()"#;

const SELECTED: &str = r#"(() => {
  const field = document.activeElement;
  if (field && (field.tagName === 'TEXTAREA' || field.tagName === 'INPUT') && typeof field.selectionStart === 'number') {
    return field.value.slice(field.selectionStart, field.selectionEnd);
  }
  return String(getSelection() || '');
})()"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_gets_the_scheme_it_needs() {
        assert_eq!(address("localhost:3000/a"), "http://localhost:3000/a");
        assert_eq!(address("127.0.0.1"), "http://127.0.0.1");
        assert_eq!(address("exemplo.com.br"), "https://exemplo.com.br");
        assert_eq!(address(" http://x.test "), "http://x.test");
        assert_eq!(address("about:blank"), "about:blank");
        // A host that only starts like localhost is not the task's.
        assert_eq!(address("localhostile.com"), "https://localhostile.com");
    }

    #[test]
    fn a_character_types_and_a_shortcut_runs_the_editor_command() {
        let typed = key_events("a", 0);
        assert_eq!(typed[0]["type"], "keyDown");
        assert_eq!(typed[0]["text"], "a");
        assert_eq!(typed[0]["code"], "KeyA");
        assert_eq!(typed[1]["type"], "keyUp");
        let all = key_events("a", META);
        assert_eq!(all[0]["type"], "rawKeyDown");
        assert!(all[0].get("text").is_none());
        assert_eq!(all[0]["commands"], json!(["selectAll"]));
        assert_eq!(
            key_events("z", META | SHIFT)[0]["commands"],
            json!(["redo"])
        );
        let enter = key_events("Enter", 0);
        assert_eq!(enter[0]["text"], "\r");
        assert_eq!(enter[0]["windowsVirtualKeyCode"], 13);
        assert_eq!(key_events("ArrowLeft", SHIFT)[0]["type"], "rawKeyDown");
        assert!(key_events("NoSuchKey", 0).is_empty());
    }

    #[test]
    fn a_panel_cannot_ask_for_a_page_of_any_size() {
        assert_eq!(size(10, 99_999), (MIN_SIZE, MAX_SIZE.1));
        assert_eq!(size(900, 600), (900, 600));
    }

    #[test]
    fn acts_read_as_the_panel_sends_them() {
        let acts: Vec<Act> = serde_json::from_value(json!([
            { "type": "mouse", "action": "down", "x": 1.0, "y": 2.0, "button": "left", "clicks": 2 },
            { "type": "wheel", "x": 1.0, "y": 2.0, "dx": 0.0, "dy": 40.0 },
            { "type": "key", "key": "Enter" },
            { "type": "resize", "width": 900, "height": 600 },
            { "type": "choose", "index": 2 },
            { "type": "back" },
        ]))
        .unwrap();
        assert_eq!(acts.len(), 6);
        assert_eq!(acts[5], Act::Back);
    }

    const FORM: &str = "<title>P</title>\
        <select id=s style='position:fixed;left:10px;top:10px;width:200px;height:30px'>\
        <option>Um</option><option>Dois</option><option disabled>Tres</option></select>\
        <input id=f type=file style='position:fixed;left:10px;top:60px;width:200px;height:30px'>\
        <input id=t style='position:fixed;left:10px;top:110px;width:200px;height:30px'>\
        <a id=d href='/dados.csv' download style='position:fixed;left:10px;top:160px'>baixar</a>\
        <script>s.onchange=()=>document.title='escolheu '+s.value;\
        f.onchange=()=>document.title='arquivo '+f.files[0].name+' '+f.files[0].size</script>";

    /// A form on 127.0.0.1, and a CSV it lets the person download.
    async fn form_page() -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = [0u8; 2048];
                let read = socket.read(&mut request).await.unwrap_or(0);
                let csv = String::from_utf8_lossy(&request[..read]).starts_with("GET /dados.csv");
                let (kind, body) = if csv {
                    (
                        "text/csv\r\ncontent-disposition: attachment; filename=dados.csv",
                        "a,b\n1,2\n",
                    )
                } else {
                    ("text/html", FORM)
                };
                let answer = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(answer.as_bytes()).await;
            }
        });
        format!("http://127.0.0.1:{port}/")
    }

    async fn next(events: &mut tokio::sync::mpsc::UnboundedReceiver<Value>, method: &str) -> Value {
        loop {
            let event = tokio::time::timeout(std::time::Duration::from_secs(10), events.recv())
                .await
                .unwrap_or_else(|_| panic!("no {method}"))
                .unwrap();
            if event["method"] == method {
                return event;
            }
        }
    }

    async fn eval(cdp: &PipeCdp, session: &str, script: &str) -> Value {
        cdp.call(
            "Runtime.evaluate",
            json!({ "expression": script, "returnByValue": true, "awaitPromise": true }),
            Some(session),
        )
        .await
        .unwrap()["result"]["value"]
            .clone()
    }

    fn click(x: f64, y: f64) -> Vec<Act> {
        ["down", "up"]
            .into_iter()
            .map(|action| Act::Mouse {
                action: action.into(),
                x,
                y,
                button: Some("left".into()),
                clicks: Some(1),
                modifiers: 0,
            })
            .collect()
    }

    /// Run on the machine itself, once "Preparar a máquina" installed it:
    /// `dcc-server-<hash> --ignored machine_browser_host`.
    #[tokio::test]
    #[ignore = "needs this machine's browser, installed by Preparar a máquina"]
    async fn the_person_uses_the_real_page_from_its_picture() {
        use super::super::{files, launch, page, pipe};
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
        let scratch = tempfile::tempdir().unwrap();
        let executable = launch::executable(&home).unwrap();
        let mut launched = pipe::launch(&executable, &launch::args(scratch.path())).unwrap();
        let cdp = &launched.cdp;
        files::reset(scratch.path());
        cdp.call(
            "Browser.setDownloadBehavior",
            json!({ "behavior": "allowAndName", "downloadPath": files::downloads(scratch.path()), "eventsEnabled": true }),
            None,
        )
        .await
        .unwrap();
        let (_target, session) = page::create(cdp, None).await.unwrap();
        page::navigate(cdp, &session, &form_page().await)
            .await
            .unwrap();
        next(&mut launched.events, "Page.loadEventFired").await;

        // The picture, as large as the panel and twice as sharp.
        fit(cdp, &session, 900, 600).await;
        let frame = next(&mut launched.events, "Page.screencastFrame").await;
        let jpeg = base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            frame["params"]["data"].as_str().unwrap(),
        )
        .unwrap();
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
        assert_eq!(frame["params"]["metadata"]["deviceWidth"], 900);
        cdp.call(
            "Page.screencastFrameAck",
            json!({ "sessionId": frame["params"]["sessionId"] }),
            Some(&session),
        )
        .await
        .unwrap();

        // A select shows its list on the panel, and the choice lands.
        let answer = apply(cdp, &session, click(20.0, 25.0)).await.unwrap();
        let options = answer["select"]["options"].as_array().unwrap();
        assert_eq!(options.len(), 3);
        assert_eq!(options[2]["disabled"], true);
        apply(cdp, &session, vec![Act::Choose { index: 1 }])
            .await
            .unwrap();
        assert_eq!(eval(cdp, &session, "document.title").await, "escolheu Dois");

        // Typing, a paste, select all and copy.
        let mut acts = click(20.0, 125.0);
        acts.extend([
            Act::Key {
                key: "a".into(),
                modifiers: 0,
            },
            Act::Key {
                key: "b".into(),
                modifiers: 0,
            },
            Act::Text { text: "cd".into() },
            Act::Key {
                key: "a".into(),
                modifiers: META,
            },
            Act::Copy,
        ]);
        let answer = apply(cdp, &session, acts).await.unwrap();
        assert_eq!(eval(cdp, &session, "t.value").await, "abcd");
        assert_eq!(answer["copied"], "abcd");

        // A file field asks the person; their file reaches the page.
        apply(cdp, &session, click(20.0, 75.0)).await.unwrap();
        let chooser = next(&mut launched.events, "Page.fileChooserOpened").await;
        let paths = files::store(scratch.path(), &[("x.json".into(), b"{}".to_vec())]).unwrap();
        cdp.call(
            "DOM.setFileInputFiles",
            json!({ "files": [paths[0]], "backendNodeId": chooser["params"]["backendNodeId"] }),
            Some(&session),
        )
        .await
        .unwrap();
        assert_eq!(
            eval(cdp, &session, "document.title").await,
            "arquivo x.json 2"
        );

        // A download stays here under its id, with the page's name for it.
        apply(cdp, &session, click(20.0, 167.0)).await.unwrap();
        let begun = next(&mut launched.events, "Browser.downloadWillBegin").await;
        assert_eq!(begun["params"]["suggestedFilename"], "dados.csv");
        let guid = begun["params"]["guid"].as_str().unwrap().to_string();
        loop {
            let progress = next(&mut launched.events, "Browser.downloadProgress").await;
            if progress["params"]["state"] == "completed" {
                break;
            }
        }
        let saved = std::fs::read(files::downloads(scratch.path()).join(guid)).unwrap();
        assert_eq!(saved, b"a,b\n1,2\n");

        // The agent's picture is the page's size now.
        let shot = page::run(cdp, &session, crate::http_api::BridgeOpKind::Snapshot)
            .await
            .unwrap()
            .unwrap();
        let png = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, shot).unwrap();
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 900);
        let _ = cdp.call("Browser.close", json!({}), None).await;
        let _ = launched.child.wait().await;
    }
}
