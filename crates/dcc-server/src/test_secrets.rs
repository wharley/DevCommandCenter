//! The passwords DCC typed in each session's pages, so that whatever a page
//! makes of them (an echo on the screen, a console line, the address) never
//! reaches the agent. In memory only, and never printed.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde_json::Value;
use zeroize::Zeroizing;

/// Shorter ones are common words and numbers: hiding them would spoil the
/// page's own text and tell what they are.
pub const MIN_CHARS: usize = 5;
const HIDDEN: &str = "[hidden by DCC]";

type Secrets = HashMap<String, Vec<Zeroizing<String>>>;

fn held() -> &'static Mutex<Secrets> {
    static HELD: OnceLock<Mutex<Secrets>> = OnceLock::new();
    HELD.get_or_init(Default::default)
}

fn with<T>(act: impl FnOnce(&mut Secrets) -> T) -> T {
    act(&mut held().lock().unwrap_or_else(|lock| lock.into_inner()))
}

pub fn remember(session_id: &str, secret: &str) {
    with(|held| {
        let known = held.entry(session_id.to_string()).or_default();
        if !known.iter().any(|one| one.as_str() == secret) {
            known.push(Zeroizing::new(secret.to_string()));
        }
    });
}

/// What is typed is dotted in a picture whatever its size.
pub fn of(session_id: &str) -> Vec<Zeroizing<String>> {
    with(|held| held.get(session_id).cloned().unwrap_or_default())
}

/// `text` with every secret out of it, plain or as an address writes it.
fn hide(text: &mut String, secrets: &[Zeroizing<String>]) -> bool {
    let mut found = false;
    for secret in secrets.iter().filter(|one| one.chars().count() >= MIN_CHARS) {
        let form: String = url::form_urlencoded::byte_serialize(secret.as_bytes()).collect();
        let path = form.replace('+', "%20");
        // As it reads inside a JSON answer turned into text.
        let json = serde_json::to_string(secret.as_str()).unwrap_or_default();
        let json = json.trim_matches('"');
        for written in [secret.as_str(), form.as_str(), path.as_str(), json] {
            if written.is_empty() {
                continue;
            }
            if text.contains(written) {
                *text = text.replace(written, HIDDEN);
                found = true;
            }
        }
    }
    found
}

fn walk(value: &mut Value, key: &str, secrets: &[Zeroizing<String>], address: &mut bool) {
    match value {
        // A picture's bytes: `hide_typed` took care of it.
        Value::String(_) if key == "data" => {}
        Value::String(text) => {
            if hide(text, secrets) && key == "url" {
                *address = true;
            }
        }
        Value::Array(items) => {
            for item in items {
                walk(item, key, secrets, address);
            }
        }
        Value::Object(fields) => {
            for (key, field) in fields {
                walk(field, key, secrets, address);
            }
        }
        _ => {}
    }
}

/// A tool's answer as the agent may read it.
pub fn redact(session_id: &str, response: &mut Value) {
    let secrets = of(session_id);
    if secrets.is_empty() {
        return;
    }
    let mut address = false;
    walk(response, "", &secrets, &mut address);
    if address {
        // The anchor no longer matches the page, so say why.
        *response = serde_json::json!({"content":[{"type":"text","text":"This page's address has the test account's password in it, so DCC does not show the page. The sign-in form sends it in the address (GET instead of POST): that is a defect to fix or to report."}],"isError":true});
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_answer_never_has_what_dcc_typed() {
        remember("redact-1", "s3nha & boa");
        let mut answer = json!({
            "content": [{"type":"text","text":"Olá, sua senha é s3nha & boa."}],
            "structuredContent": {"events": [{"message": "login s3nha+%26+boa ok"}]},
        });
        redact("redact-1", &mut answer);
        let text = answer.to_string();
        assert!(!text.contains("nha & boa") && !text.contains("%26"), "{text}");
        assert!(text.contains("Olá, sua senha é [hidden by DCC]."));

        let mut page = json!({"structuredContent":{"anchor":{"url":"http://localhost/?p=s3nha%20%26%20boa"}}});
        redact("redact-1", &mut page);
        assert_eq!(page["isError"], true);
        assert!(!page.to_string().contains("s3nha"));

        let mut other = json!({"text":"s3nha & boa"});
        redact("redact-2", &mut other);
        assert_eq!(other["text"], "s3nha & boa", "another session has none");
    }

    #[test]
    fn a_short_password_does_not_spoil_the_page() {
        remember("redact-3", "1234");
        let mut answer = json!({"text":"Pedido 12345"});
        redact("redact-3", &mut answer);
        assert_eq!(answer["text"], "Pedido 12345");
        assert_eq!(of("redact-3").len(), 1, "still dotted in pictures");
    }
}
