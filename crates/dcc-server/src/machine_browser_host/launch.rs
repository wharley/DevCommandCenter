//! How this machine's browser starts (as T3 Code starts its server
//! browser): the pinned headless shell inside its sandbox, one profile kept
//! on disk so a sign-in stays, presented as plain Chrome so sites treat it
//! like the person's own, and quiet (no sync, updates or background calls).

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::machine_browser_install::{self, VERSION};

/// The page size agents and the person see, in CSS pixels, drawn at 2x.
pub const VIEWPORT: (u32, u32) = (1280, 800);
pub const SCALE: f64 = 2.0;

/// One profile for every task, like the Mac's Browser (one WebKit store):
/// sign in once and every task on this machine is signed in.
pub fn profile(home: &Path) -> PathBuf {
    home.join(".dcc/browser/profile")
}

fn major() -> &'static str {
    VERSION.split('.').next().unwrap_or(VERSION)
}

/// Chrome froze its user agent apart from the major version.
pub fn user_agent() -> String {
    format!(
        "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{}.0.0.0 Safari/537.36",
        major()
    )
}

pub fn args(home: &Path) -> Vec<String> {
    let mut args: Vec<String> = [
        "--remote-debugging-pipe",
        "--no-first-run",
        "--no-default-browser-check",
        // Software compositing; WebGL still works (SwiftShader).
        "--disable-gpu",
        "--disable-blink-features=AutomationControlled",
        "--disable-background-networking",
        "--disable-component-update",
        "--disable-default-apps",
        "--disable-extensions",
        "--disable-sync",
        "--disable-features=Translate,MediaRouter,OptimizationHints",
        "--password-store=basic",
        "--mute-audio",
    ]
    .map(String::from)
    .to_vec();
    args.push(format!("--force-device-scale-factor={SCALE}"));
    args.push(format!("--user-agent={}", user_agent()));
    args.push(format!("--user-data-dir={}", profile(home).display()));
    args
}

/// `None` where no browser is published for this processor.
pub fn executable(home: &Path) -> Option<PathBuf> {
    machine_browser_install::executable(home)
}

/// User agent and Sec-CH-UA changed together for a page (sites block a
/// mismatch), from what the browser says it is (`Browser.getVersion`).
pub fn identity(version: &Value, arch: &str, release: &str) -> Option<Value> {
    let product = version["product"].as_str()?;
    let full = product
        .strip_prefix("HeadlessChrome/")
        .or_else(|| product.strip_prefix("Chrome/"))?;
    let major = full.split('.').next().filter(|major| !major.is_empty())?;
    let brands = |of: &dyn Fn(&str) -> String| {
        json!([
            { "brand": "Chromium", "version": of(major) },
            { "brand": "Google Chrome", "version": of(major) },
            { "brand": "Not A(Brand", "version": of("99") },
        ])
    };
    let user_agent = version["userAgent"].as_str()?.replace(
        &format!("HeadlessChrome/{full}"),
        &format!("Chrome/{major}.0.0.0"),
    );
    Some(json!({
        "userAgent": user_agent,
        "userAgentMetadata": {
            "brands": brands(&|v: &str| v.to_string()),
            "fullVersionList": brands(&|v: &str| if v == major { full.to_string() } else { format!("{v}.0.0.0") }),
            "platform": "Linux",
            "platformVersion": release,
            "architecture": if arch.starts_with("arm") || arch.starts_with("aarch") { "arm" } else { "x86" },
            "bitness": if arch.ends_with("64") { "64" } else { "32" },
            "model": "",
            "mobile": false,
            "wow64": false,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_starts_on_the_pipe_with_the_kept_profile_and_sandboxed() {
        let args = args(Path::new("/home/dcc"));
        assert!(args.contains(&"--remote-debugging-pipe".to_string()));
        assert!(args.contains(&"--user-data-dir=/home/dcc/.dcc/browser/profile".to_string()));
        assert!(args
            .iter()
            .all(|arg| !arg.starts_with("--remote-debugging-port")));
        assert!(args.iter().all(|arg| arg != "--no-sandbox"));
        let agent = args
            .iter()
            .find(|arg| arg.starts_with("--user-agent="))
            .unwrap();
        assert!(
            agent.contains(&format!("Chrome/{}.0.0.0", major())),
            "{agent}"
        );
        assert!(!agent.contains("Headless"));
    }

    #[test]
    fn the_page_says_chrome_in_the_agent_and_the_hints_alike() {
        let version = json!({
            "product": "HeadlessChrome/159.0.8154.112",
            "userAgent": "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/159.0.8154.112 Safari/537.36",
        });
        let chrome = identity(&version, "x86_64", "7.0.0-15-generic").unwrap();
        assert_eq!(
            chrome["userAgent"],
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36"
        );
        let meta = &chrome["userAgentMetadata"];
        assert_eq!(
            meta["brands"][1],
            json!({ "brand": "Google Chrome", "version": "159" })
        );
        assert_eq!(meta["fullVersionList"][0]["version"], "159.0.8154.112");
        assert_eq!(meta["fullVersionList"][2]["version"], "99.0.0.0");
        assert_eq!(meta["architecture"], "x86");
        assert_eq!(meta["bitness"], "64");
        assert!(identity(&json!({ "product": "Firefox" }), "x86_64", "").is_none());
    }
}
