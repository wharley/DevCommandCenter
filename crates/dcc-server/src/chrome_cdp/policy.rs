//! The closed list of DevTools methods DCC sends to a person's browser.
//!
//! The socket reaches the person's real profile (accounts, cookies), so only
//! what the page tools need goes out. Left out on purpose, as in trycua/cua:
//! `Runtime.enable`, Network/Fetch interception, persistent scripts, identity
//! overrides, and anything that raises a window (`Page.bringToFront`,
//! `Target.activateTarget`): the browser stays behind the person's apps.

const ALLOWED_METHODS: &[&str] = &[
    "Browser.getVersion",
    "Browser.getWindowBounds",
    "Browser.getWindowForTarget",
    "DOM.getBoxModel",
    "DOM.getDocument",
    "DOM.getNodeForLocation",
    "DOM.scrollIntoViewIfNeeded",
    "Emulation.setFocusEmulationEnabled",
    "Input.dispatchKeyEvent",
    "Input.dispatchMouseEvent",
    "Input.insertText",
    "Page.captureScreenshot",
    "Page.getLayoutMetrics",
    "Page.handleJavaScriptDialog",
    "Page.navigate",
    "Page.reload",
    "Runtime.callFunctionOn",
    "Runtime.evaluate",
    "Target.attachToTarget",
    "Target.detachFromTarget",
    "Target.getTargetInfo",
    "Target.getTargets",
];

pub fn is_allowed(method: &str) -> bool {
    ALLOWED_METHODS.binary_search(&method).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_sorted_so_lookup_is_exact() {
        assert!(ALLOWED_METHODS.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn page_tools_pass_and_anything_raising_or_intercepting_is_refused() {
        for method in [
            "Runtime.evaluate",
            "Input.insertText",
            "Target.attachToTarget",
        ] {
            assert!(is_allowed(method), "{method}");
        }
        for method in [
            "Page.bringToFront",
            "Target.activateTarget",
            "Runtime.enable",
            "Fetch.enable",
            "Network.setCookie",
            "Page.addScriptToEvaluateOnNewDocument",
            "Emulation.setUserAgentOverride",
            "Target.closeTarget",
        ] {
            assert!(!is_allowed(method), "{method}");
        }
    }
}
