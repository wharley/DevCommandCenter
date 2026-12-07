//! A reply's ```` ```html ```` block as a page on the stage, cut off from
//! the network: the document is served from memory with a policy that lets
//! in only what the block itself carries (its inline styles and scripts,
//! `data:` images and fonts), as T3 Code previews an agent's HTML. Anything
//! the page asks of the internet is refused, and each refusal is reported
//! back (`BLOCKED`) so the stage can say what stayed out.

use std::borrow::Cow;
use std::sync::Arc;

/// Nothing from outside the document: no fetch, frame, form or remote
/// style, script, image or font.
pub const POLICY: &str = "default-src 'none'; \
    script-src 'unsafe-inline' 'unsafe-eval' blob: data:; \
    style-src 'unsafe-inline' data: blob:; \
    img-src data: blob:; font-src data: blob:; media-src data: blob:; \
    connect-src 'none'; frame-src 'none'; worker-src blob:; \
    form-action 'none'; base-uri 'none'";

/// Where the page reports a refused address (before the page's own code).
pub const BLOCKED: &str = "dcc-blocked:";

/// Each address the policy refused, once per load.
pub const REPORT_BLOCKED: &str = r#"
(function () {
  var seen = {};
  document.addEventListener('securitypolicyviolation', function (event) {
    var uri = String(event.blockedURI || '');
    if (!/^(https?|wss?):/i.test(uri) || seen[uri]) return;
    seen[uri] = true;
    window.ipc.postMessage('dcc-blocked:' + uri);
  }, true);
})();
"#;

/// A fragment (no `<html>` nor `<body>`) gets a minimal document around it.
pub fn document(source: &str) -> String {
    let lower = source.to_ascii_lowercase();
    if lower.contains("<html") || lower.contains("<body") {
        return source.to_string();
    }
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         </head><body>{source}</body></html>"
    )
}

/// The block's `<title>`, when it has one worth a tab.
pub fn title(source: &str) -> Option<String> {
    let lower = source.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let open = start + lower[start..].find('>')? + 1;
    let close = open + lower[open..].find("</title")?;
    let text = source[open..close]
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return None;
    }
    Some(match text.char_indices().nth(40) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text,
    })
}

/// The document at the page's address, with the policy; nothing else.
pub fn respond(html: &Arc<str>, path: &str) -> wry::http::Response<Cow<'static, [u8]>> {
    let found = matches!(path, "" | "/" | "/index.html");
    let builder = wry::http::Response::builder()
        .header("Content-Security-Policy", POLICY)
        .header("Cache-Control", "no-store");
    let response = if found {
        builder
            .status(200)
            .header("Content-Type", "text/html; charset=utf-8")
            .body(Cow::Owned(document(html).into_bytes()))
    } else {
        builder
            .status(404)
            .header("Content-Type", "text/plain; charset=utf-8")
            .body(Cow::Borrowed(&[][..]))
    };
    response.unwrap_or_else(|_| wry::http::Response::new(Cow::Borrowed(&[][..])))
}

/// The block page may only be itself (and what the engine makes).
pub fn navigation_allowed(url: &str, base: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with(base)
        || lower.starts_with("about:")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fragment_gets_a_document_and_a_page_keeps_its_own() {
        let fragment = document("<h1>Oi</h1>");
        assert!(fragment.starts_with("<!doctype html>"));
        assert!(fragment.contains("<body><h1>Oi</h1></body>"));
        let page = "<!doctype html><html><body>ok</body></html>";
        assert_eq!(document(page), page);
    }

    #[test]
    fn the_title_is_read_and_kept_short() {
        assert_eq!(
            title("<title> Resumo &amp; total </title>").as_deref(),
            Some("Resumo & total")
        );
        assert_eq!(title("<h1>sem título</h1>"), None);
        assert_eq!(title("<title>  </title>"), None);
        let long = format!("<title>{}</title>", "a".repeat(60));
        assert_eq!(title(&long).unwrap().chars().count(), 41);
    }

    #[test]
    fn only_the_document_is_served_and_always_under_the_policy() {
        let html: Arc<str> = Arc::from("<p>oi</p>");
        let page = respond(&html, "/index.html");
        assert_eq!(page.status(), 200);
        assert_eq!(
            page.headers().get("Content-Security-Policy").unwrap(),
            POLICY
        );
        assert!(String::from_utf8_lossy(page.body()).contains("<p>oi</p>"));
        let other = respond(&html, "/../segredo.txt");
        assert_eq!(other.status(), 404);
        assert!(other.headers().contains_key("Content-Security-Policy"));
        assert!(POLICY.contains("connect-src 'none'"));
        assert!(!POLICY.contains("https:"));
    }

    #[test]
    fn the_page_never_navigates_to_the_web() {
        let base = "dccpreview://localhost/";
        assert!(navigation_allowed(
            "dccpreview://localhost/index.html",
            base
        ));
        assert!(navigation_allowed("about:blank", base));
        assert!(!navigation_allowed("https://example.com", base));
        assert!(!navigation_allowed("file:///etc/passwd", base));
    }
}
