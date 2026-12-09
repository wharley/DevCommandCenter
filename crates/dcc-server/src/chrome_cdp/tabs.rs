//! Which page tabs belong to the window the person allowed, and which one
//! is showing. A tab outside that window is never reached.
//!
//! Chromium reports each tab's window bounds (`Browser.getWindowForTarget`),
//! matched to the native window within a few points; the shown tab is the
//! one whose title the native window carries ("<tab> - Google Chrome").
//! Electron has no window bounds, so all its pages are candidates and the
//! title decides, as in trycua/cua.

use serde_json::{json, Value};

use super::connection::CdpConnection;
use super::ChromeCdpError;

/// Chromium reports window bounds in points like the window server, but a
/// shadow or rounding can move them a little.
const BOUNDS_TOLERANCE: f64 = 8.0;

#[derive(Debug, Clone, PartialEq)]
pub struct WindowBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl WindowBounds {
    fn matches(&self, other: &WindowBounds) -> bool {
        (self.x - other.x).abs() <= BOUNDS_TOLERANCE
            && (self.y - other.y).abs() <= BOUNDS_TOLERANCE
            && (self.width - other.width).abs() <= BOUNDS_TOLERANCE
            && (self.height - other.height).abs() <= BOUNDS_TOLERANCE
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageTab {
    pub target_id: String,
    pub title: String,
    pub url: String,
    /// The tab's window, when the browser reports it.
    pub bounds: Option<WindowBounds>,
    /// Another DevTools client (an open DevTools window) is attached.
    pub attached: bool,
}

/// Every page tab of the browser, with its window when known. DevTools
/// windows themselves are not pages the agent works on.
pub async fn list_tabs(connection: &CdpConnection) -> Result<Vec<PageTab>, ChromeCdpError> {
    let answer = connection
        .call("Target.getTargets", json!({}), None)
        .await?;
    let mut tabs = Vec::new();
    for info in answer["targetInfos"].as_array().into_iter().flatten() {
        if info["type"] != "page" {
            continue;
        }
        let url = info["url"].as_str().unwrap_or_default().to_string();
        if url.starts_with("devtools://") {
            continue;
        }
        let target_id = info["targetId"].as_str().unwrap_or_default().to_string();
        if target_id.is_empty() {
            continue;
        }
        let bounds = connection
            .call(
                "Browser.getWindowForTarget",
                json!({ "targetId": target_id }),
                None,
            )
            .await
            .ok()
            .and_then(|window| bounds_from(&window["bounds"]));
        tabs.push(PageTab {
            target_id,
            title: info["title"].as_str().unwrap_or_default().to_string(),
            url,
            bounds,
            attached: info["attached"].as_bool().unwrap_or(false),
        });
    }
    Ok(tabs)
}

fn bounds_from(value: &Value) -> Option<WindowBounds> {
    if value["windowState"] == "minimized" {
        return None;
    }
    Some(WindowBounds {
        x: value["left"].as_f64()?,
        y: value["top"].as_f64()?,
        width: value["width"].as_f64()?,
        height: value["height"].as_f64()?,
    })
}

/// The tabs of the allowed window.
pub fn tabs_of_window<'a>(tabs: &'a [PageTab], window: &WindowBounds) -> Vec<&'a PageTab> {
    if tabs.iter().all(|tab| tab.bounds.is_none()) {
        return tabs.iter().collect();
    }
    tabs.iter()
        .filter(|tab| {
            tab.bounds
                .as_ref()
                .is_some_and(|bounds| bounds.matches(window))
        })
        .collect()
}

/// The tab the window shows: the only one, or the one whose title the
/// native window title starts with. `None` when it cannot be told apart.
pub fn shown_tab<'a>(candidates: &[&'a PageTab], window_title: &str) -> Option<&'a PageTab> {
    if let [only] = candidates {
        return Some(only);
    }
    let named: Vec<&PageTab> = candidates
        .iter()
        .copied()
        .filter(|tab| !tab.title.trim().is_empty() && window_title.starts_with(tab.title.trim()))
        .collect();
    // The longest matching title wins over a shorter one that is its prefix.
    let longest = named.iter().map(|tab| tab.title.trim().len()).max()?;
    let mut best = named
        .into_iter()
        .filter(|tab| tab.title.trim().len() == longest);
    let first = best.next()?;
    best.next().is_none().then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: &str, title: &str, bounds: Option<(f64, f64)>) -> PageTab {
        PageTab {
            target_id: id.into(),
            title: title.into(),
            url: format!("https://example.com/{id}"),
            bounds: bounds.map(|(x, y)| WindowBounds {
                x,
                y,
                width: 900.0,
                height: 700.0,
            }),
            attached: false,
        }
    }

    fn window(x: f64, y: f64) -> WindowBounds {
        WindowBounds {
            x,
            y,
            width: 900.0,
            height: 700.0,
        }
    }

    #[test]
    fn only_the_allowed_windows_tabs_are_candidates() {
        let tabs = vec![
            tab("a", "Fixture", Some((760.0, 300.0))),
            tab("b", "Inbox", Some((760.0, 304.0))),
            tab("c", "Other window", Some((0.0, 25.0))),
        ];
        let ids: Vec<_> = tabs_of_window(&tabs, &window(760.0, 300.0))
            .iter()
            .map(|tab| tab.target_id.as_str())
            .collect();
        assert_eq!(ids, ["a", "b"]);
    }

    #[test]
    fn without_window_bounds_every_page_is_a_candidate() {
        let tabs = vec![tab("a", "One", None), tab("b", "Two", None)];
        assert_eq!(tabs_of_window(&tabs, &window(0.0, 0.0)).len(), 2);
    }

    #[test]
    fn the_shown_tab_is_the_one_the_window_title_names() {
        let tabs = vec![
            tab("a", "Pull requests", None),
            tab("b", "Pull requests · repo", None),
        ];
        let candidates: Vec<&PageTab> = tabs.iter().collect();
        assert_eq!(
            shown_tab(&candidates, "Pull requests · repo - Google Chrome")
                .map(|tab| tab.target_id.as_str()),
            Some("b")
        );
        assert_eq!(
            shown_tab(&candidates, "Something else - Google Chrome"),
            None
        );
        let one = [&tabs[0]];
        assert_eq!(
            shown_tab(&one, "whatever").map(|tab| tab.target_id.as_str()),
            Some("a")
        );
    }

    #[test]
    fn a_minimized_window_reports_no_bounds() {
        assert!(bounds_from(
            &json!({"left":1,"top":2,"width":3,"height":4,"windowState":"minimized"})
        )
        .is_none());
        assert!(bounds_from(
            &json!({"left":1,"top":2,"width":3,"height":4,"windowState":"normal"})
        )
        .is_some());
    }
}
