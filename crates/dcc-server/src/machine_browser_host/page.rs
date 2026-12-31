//! One task's page in this machine's browser: the bridge's operations
//! (`BridgeOpKind`) answered like the Mac's WebKit page answers them, and
//! the page's DevTools events turned into the Browser's reports.

use base64::Engine;
use serde_json::{json, Value};

use super::launch::{SCALE, VIEWPORT};
use super::pipe::PipeCdp;
use crate::chrome_cdp::{ChromeCdpError, Key};
use crate::http_api::{BridgeOpKind, PageReport};

/// A new tab sized like the Browser, presented as Chrome (`identity`),
/// focused even unseen so its inputs land. `(target, session)`.
pub async fn create(
    cdp: &PipeCdp,
    identity: Option<&Value>,
) -> Result<(String, String), ChromeCdpError> {
    let created = cdp
        .call("Target.createTarget", json!({ "url": "about:blank" }), None)
        .await?;
    let target = created["targetId"]
        .as_str()
        .ok_or_else(|| ChromeCdpError::Handshake("no tab".into()))?
        .to_string();
    let attached = cdp
        .call(
            "Target.attachToTarget",
            json!({ "targetId": target, "flatten": true }),
            None,
        )
        .await?;
    let session = attached["sessionId"]
        .as_str()
        .ok_or_else(|| ChromeCdpError::Handshake("no page session".into()))?
        .to_string();
    let on = |method: &'static str, params: Value| cdp.call(method, params, Some(&session));
    on("Page.enable", json!({})).await?;
    on(
        "Emulation.setFocusEmulationEnabled",
        json!({ "enabled": true }),
    )
    .await?;
    on(
        "Emulation.setDeviceMetricsOverride",
        json!({
            "width": VIEWPORT.0,
            "height": VIEWPORT.1,
            "deviceScaleFactor": SCALE,
            "mobile": false,
        }),
    )
    .await?;
    if let Some(identity) = identity {
        on("Emulation.setUserAgentOverride", identity.clone()).await?;
    }
    // A file field asks the person watching (nobody sees a dialog here).
    on(
        "Page.setInterceptFileChooserDialog",
        json!({ "enabled": true }),
    )
    .await?;
    Ok((target, session))
}

pub async fn close(cdp: &PipeCdp, target: &str) {
    let _ = cdp
        .call("Target.closeTarget", json!({ "targetId": target }), None)
        .await;
}

pub async fn navigate(cdp: &PipeCdp, session: &str, url: &str) -> Result<(), ChromeCdpError> {
    cdp.call("Page.navigate", json!({ "url": url }), Some(session))
        .await
        .map(|_| ())
}

/// A deploy's cookie as Chrome takes it: with no domain, its host's only.
fn cookie(one: &dcc_infra::test_pass::PassCookie) -> Value {
    let mut cookie = json!({
        "name": one.name,
        "value": one.value,
        "url": format!("https://{}{}", one.host, one.path),
        "path": one.path,
        "secure": one.secure,
        "httpOnly": one.http_only,
    });
    if let Some(policy) = usize::try_from(one.same_site)
        .ok()
        .and_then(|at| ["None", "Lax", "Strict"].get(at))
    {
        cookie["sameSite"] = json!(policy);
    }
    if let Some(expires) = one.expires {
        cookie["expires"] = json!(expires);
    }
    cookie
}

/// An operation on the page. `None` for the ones nothing waits for
/// (navigate, reload, a detached script); else the bridge's answer: a
/// script's result as JSON, "true" for an input, the PNG in base64.
pub async fn run(
    cdp: &PipeCdp,
    session: &str,
    kind: BridgeOpKind,
) -> Option<Result<String, String>> {
    let call = |method: &'static str, params: Value| cdp.call(method, params, Some(session));
    match kind {
        BridgeOpKind::Eval { script } => Some(
            call(
                "Runtime.evaluate",
                json!({ "expression": script, "returnByValue": true, "awaitPromise": true }),
            )
            .await
            .map_err(|error| error.to_string())
            .and_then(|answer| evaluated(&answer)),
        ),
        BridgeOpKind::EvalDetached { script } => {
            let _ = call(
                "Runtime.evaluate",
                json!({ "expression": script, "returnByValue": true }),
            )
            .await;
            None
        }
        BridgeOpKind::Navigate { url } => {
            let _ = navigate(cdp, session, &url).await;
            None
        }
        BridgeOpKind::Reload => {
            let _ = call("Page.reload", json!({})).await;
            None
        }
        BridgeOpKind::Click { x, y } => Some(
            click(cdp, session, x, y)
                .await
                .map(|()| "true".to_string())
                .map_err(|_| "browser click could not be delivered".to_string()),
        ),
        BridgeOpKind::Press { key } => Some(match Key::parse(&key) {
            Some(key) => {
                let mut sent = Ok(());
                for event in key.events() {
                    sent = sent.and(call("Input.dispatchKeyEvent", event).await.map(|_| ()));
                }
                sent.map(|()| "true".to_string())
                    .map_err(|_| "browser keyboard input could not be delivered".to_string())
            }
            None => Err("browser keyboard input could not be delivered".to_string()),
        }),
        // At CSS size (half the 2x drawing), what an agent's eyes read best;
        // the page is as large as the panel watching it.
        BridgeOpKind::Width { width } => Some(
            call(
                "Emulation.setDeviceMetricsOverride",
                json!({
                    "width": width.unwrap_or(VIEWPORT.0),
                    "height": VIEWPORT.1,
                    "deviceScaleFactor": SCALE,
                    "mobile": false,
                }),
            )
            .await
            .map(|_| "true".to_string())
            .map_err(|_| "this Browser cannot change its width".to_string()),
        ),
        // Its strip is drawn where the person watches, not on the page.
        BridgeOpKind::SigningIn { .. } => Some(Ok("true".to_string())),
        BridgeOpKind::Record { .. } => {
            Some(Err(crate::browser_commands::recording::NOT_HERE.to_string()))
        }
        BridgeOpKind::Cookies { cookies } => Some(
            call("Network.setCookies", json!({ "cookies": cookies.iter().map(cookie).collect::<Vec<_>>() }))
                .await
                .map(|_| "true".to_string())
                .map_err(|_| "this Browser did not keep the cookies".to_string()),
        ),
        BridgeOpKind::Snapshot => Some(
            async {
                let metrics = call("Page.getLayoutMetrics", json!({})).await?;
                let (width, height) = viewport(&metrics);
                call(
                    "Page.captureScreenshot",
                    json!({
                        "format": "png",
                        "clip": { "x": 0, "y": 0, "width": width, "height": height, "scale": 1.0 / SCALE },
                    }),
                )
                .await
            }
            .await
            .map_err(|error| error.to_string())
            .and_then(|shot| {
                let data = shot["data"].as_str().unwrap_or_default();
                // Checked, so a broken answer never passes for an image.
                base64::engine::general_purpose::STANDARD
                    .decode(data)
                    .map(|_| data.to_string())
                    .map_err(|_| "Browser snapshot failed".to_string())
            }),
        ),
    }
}

/// `Runtime.evaluate`'s answer as the WebKit page gives it: the value's
/// JSON (`null` for nothing), or the failure.
fn evaluated(answer: &Value) -> Result<String, String> {
    if answer.get("exceptionDetails").is_some() {
        return Err("browser page script failed".to_string());
    }
    Ok(answer["result"]
        .get("value")
        .map(Value::to_string)
        .unwrap_or_else(|| "null".to_string()))
}

/// A real click at these fractions of the viewport, as on the Mac.
async fn click(cdp: &PipeCdp, session: &str, x: f64, y: f64) -> Result<(), ChromeCdpError> {
    if !(x.is_finite() && y.is_finite() && (0.0..1.0).contains(&x) && (0.0..1.0).contains(&y)) {
        return Err(ChromeCdpError::Remote {
            code: 0,
            message: "outside the page".into(),
        });
    }
    let metrics = cdp
        .call("Page.getLayoutMetrics", json!({}), Some(session))
        .await?;
    let (width, height) = viewport(&metrics);
    let (x, y) = (x * width, y * height);
    cdp.call(
        "Input.dispatchMouseEvent",
        json!({ "type": "mouseMoved", "x": x, "y": y }),
        Some(session),
    )
    .await?;
    for kind in ["mousePressed", "mouseReleased"] {
        cdp.call(
            "Input.dispatchMouseEvent",
            json!({ "type": kind, "x": x, "y": y, "button": "left", "clickCount": 1 }),
            Some(session),
        )
        .await?;
    }
    Ok(())
}

fn viewport(metrics: &Value) -> (f64, f64) {
    let view = &metrics["cssVisualViewport"];
    (
        view["clientWidth"]
            .as_f64()
            .unwrap_or(f64::from(VIEWPORT.0)),
        view["clientHeight"]
            .as_f64()
            .unwrap_or(f64::from(VIEWPORT.1)),
    )
}

/// What one of the page's events means for the Browser. `url` is the main
/// frame's address so far (a load reports where it ended).
pub fn report(event: &Value, target: &str, url: &mut String) -> Option<PageReport> {
    let params = &event["params"];
    match event["method"].as_str()? {
        // The main frame committed a new document (the page's frame id is
        // its target id). A failed load names the address it tried.
        "Page.frameNavigated" => {
            let frame = &params["frame"];
            if frame["id"].as_str() != Some(target) || frame.get("parentId").is_some() {
                return None;
            }
            let address = frame["unreachableUrl"]
                .as_str()
                .or_else(|| frame["url"].as_str())?;
            *url = address.to_string();
            Some(PageReport::Loading { url: url.clone() })
        }
        "Page.loadEventFired" if !url.is_empty() => Some(PageReport::Loaded { url: url.clone() }),
        "Page.navigatedWithinDocument" if params["frameId"].as_str() == Some(target) => {
            *url = params["url"].as_str()?.to_string();
            Some(PageReport::Url { url: url.clone() })
        }
        _ => None,
    }
}

/// A title worth reporting from `Target.targetInfoChanged` (Chrome names
/// a page still without a title by its address, whole or as its address bar
/// shortens it).
pub fn title(info: &Value) -> Option<String> {
    fn short(address: &str) -> &str {
        let address = address.split_once("://").map_or(address, |(_, rest)| rest);
        address
            .strip_prefix("www.")
            .unwrap_or(address)
            .trim_end_matches('/')
    }
    let title = info["title"].as_str()?.trim();
    let address = info["url"].as_str().unwrap_or_default();
    (!title.is_empty() && short(title) != short(address)).then(|| title.to_string())
}

/// The page's title as it is now, empty when it has none.
pub async fn read_title(cdp: &PipeCdp, session: &str) -> Option<String> {
    let script = "document.title".to_string();
    let raw = run(cdp, session, BridgeOpKind::Eval { script })
        .await?
        .ok()?;
    serde_json::from_str(&raw).ok()
}

/// `Page.handleJavaScriptDialog` for a dialog the page opened: nobody sees
/// it here, so an alert is closed and a confirm or prompt declined (a page
/// stops while one is open).
pub fn dialog_answer(event: &Value) -> Value {
    json!({ "accept": event["params"]["type"].as_str() == Some("alert") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_answers_its_value_as_json_like_webkit() {
        assert_eq!(
            evaluated(&json!({ "result": { "type": "string", "value": "Docs" } })).unwrap(),
            "\"Docs\""
        );
        assert_eq!(
            evaluated(&json!({ "result": { "type": "object", "value": { "a": 1 } } })).unwrap(),
            "{\"a\":1}"
        );
        assert_eq!(
            evaluated(&json!({ "result": { "type": "undefined" } })).unwrap(),
            "null"
        );
        assert!(evaluated(&json!({ "result": {}, "exceptionDetails": { "text": "x" } })).is_err());
    }

    #[test]
    fn the_main_frames_loads_become_the_browsers_reports() {
        let mut url = String::new();
        let child = json!({ "method": "Page.frameNavigated", "params": { "frame": { "id": "F2", "parentId": "T1", "url": "https://ads/" } } });
        assert_eq!(report(&child, "T1", &mut url), None);
        assert_eq!(
            report(
                &json!({ "method": "Page.loadEventFired", "params": {} }),
                "T1",
                &mut url
            ),
            None,
            "nothing loaded yet"
        );
        let main = json!({ "method": "Page.frameNavigated", "params": { "frame": { "id": "T1", "url": "http://localhost:3000/" } } });
        assert_eq!(
            report(&main, "T1", &mut url),
            Some(PageReport::Loading {
                url: "http://localhost:3000/".into()
            })
        );
        assert_eq!(
            report(
                &json!({ "method": "Page.loadEventFired", "params": {} }),
                "T1",
                &mut url
            ),
            Some(PageReport::Loaded {
                url: "http://localhost:3000/".into()
            })
        );
        let spa = json!({ "method": "Page.navigatedWithinDocument", "params": { "frameId": "T1", "url": "http://localhost:3000/#/a" } });
        assert_eq!(
            report(&spa, "T1", &mut url),
            Some(PageReport::Url {
                url: "http://localhost:3000/#/a".into()
            })
        );
        let failed = json!({ "method": "Page.frameNavigated", "params": { "frame": { "id": "T1", "url": "chrome-error://chromewebdata/", "unreachableUrl": "http://localhost:9/" } } });
        assert_eq!(
            report(&failed, "T1", &mut url),
            Some(PageReport::Loading {
                url: "http://localhost:9/".into()
            })
        );
    }

    #[test]
    fn a_title_is_the_pages_own_and_dialogs_never_hang_it() {
        assert_eq!(
            title(&json!({ "title": "Docs", "url": "https://ex.com/" })).as_deref(),
            Some("Docs")
        );
        assert_eq!(
            title(&json!({ "title": "https://ex.com/", "url": "https://ex.com/" })),
            None
        );
        assert_eq!(
            title(&json!({ "title": "ex.com", "url": "https://www.ex.com/" })),
            None
        );
        assert_eq!(title(&json!({ "title": " ", "url": "x" })), None);
        assert_eq!(
            dialog_answer(&json!({ "params": { "type": "alert" } })),
            json!({ "accept": true })
        );
        assert_eq!(
            dialog_answer(&json!({ "params": { "type": "confirm" } })),
            json!({ "accept": false })
        );
    }

    #[test]
    fn a_click_lands_at_the_fraction_of_the_page() {
        let metrics =
            json!({ "cssVisualViewport": { "clientWidth": 1280.0, "clientHeight": 800.0 } });
        assert_eq!(viewport(&metrics), (1280.0, 800.0));
        assert_eq!(viewport(&json!({})), (1280.0, 800.0));
    }

    #[tokio::test]
    async fn operations_reach_the_page_and_answer_like_the_mac() {
        let launched = super::super::pipe::tests::fake_browser().unwrap();
        let cdp = launched.cdp;
        // The fake echoes; a script's value is its echo object, as JSON.
        let eval = run(&cdp, "S1", BridgeOpKind::Eval { script: "1".into() })
            .await
            .unwrap()
            .unwrap();
        assert!(
            eval.contains("Runtime.evaluate") || eval == "null",
            "{eval}"
        );
        assert_eq!(run(&cdp, "S1", BridgeOpKind::Reload).await, None);
        assert_eq!(
            run(
                &cdp,
                "S1",
                BridgeOpKind::Press {
                    key: "Enter".into()
                }
            )
            .await,
            Some(Ok("true".into()))
        );
        assert!(run(
            &cdp,
            "S1",
            BridgeOpKind::Press {
                key: "Cmd+Q".into()
            }
        )
        .await
        .unwrap()
        .is_err());
        assert_eq!(
            run(&cdp, "S1", BridgeOpKind::Click { x: 0.5, y: 0.5 }).await,
            Some(Ok("true".into()))
        );
        assert!(run(&cdp, "S1", BridgeOpKind::Click { x: 1.5, y: 0.5 })
            .await
            .unwrap()
            .is_err());
    }
}
