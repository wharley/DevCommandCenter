//! The second half of a session import: the site's localStorage items
//! (where many web apps keep their login token) set in the page, which is
//! on that same origin, before it reloads. `Pending` waits for the
//! cookie store and the page and adds up what each really took.

use dcc_infra::browser_sessions::LocalStorageItem;
use futures::channel::oneshot::Receiver;

/// What was handed to the page, waiting for its answers.
pub struct Pending {
    /// Left out before anything reached the page.
    pub skipped: usize,
    /// The cookie store's imported and skipped.
    pub cookies: Receiver<(usize, usize)>,
    /// The page's answer to `script` and how many items it was given.
    pub storage: Option<(Receiver<String>, usize)>,
}

impl Pending {
    /// Imported and skipped, cookies and items together.
    pub async fn finish(self) -> Result<(usize, usize), String> {
        let (cookies, cookies_skipped) = self
            .cookies
            .await
            .map_err(|_| "Browser session import was cancelled".to_string())?;
        let (items, items_skipped) = match self.storage {
            None => (0, 0),
            Some((answer, given)) => {
                let raw = answer
                    .await
                    .map_err(|_| "Browser session import was cancelled".to_string())?;
                let set = parse_count(&raw).unwrap_or(0).min(given);
                (set, given - set)
            }
        };
        Ok((
            cookies + items,
            self.skipped + cookies_skipped + items_skipped,
        ))
    }
}

/// Sets each item in the page's localStorage; answers how many it took (a
/// full quota or a blocked storage leaves the rest out).
pub fn script(items: &[LocalStorageItem]) -> String {
    let pairs: Vec<[&str; 2]> = items
        .iter()
        .map(|item| [item.key.as_str(), item.value.as_str()])
        .collect();
    let json = serde_json::to_string(&pairs).unwrap_or_else(|_| "[]".into());
    format!(
        "(() => {{ let set = 0; for (const [key, value] of {json}) {{ \
         try {{ window.localStorage.setItem(key, value); set += 1; }} catch (_) {{}} }} \
         return set; }})()"
    )
}

/// The page's JSON answer as a count.
fn parse_count(raw: &str) -> Option<usize> {
    let number = serde_json::from_str::<serde_json::Value>(raw).ok()?;
    number.as_u64().map(|count| count as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, value: &str) -> LocalStorageItem {
        LocalStorageItem {
            key: key.into(),
            value: value.into(),
        }
    }

    #[test]
    fn the_script_carries_items_as_json_never_as_code() {
        let script = script(&[item("accessToken", "a\"b</script>"), item("x", "`${1}`")]);
        assert!(script.contains(r#"[["accessToken","a\"b</script>"],["x","`${1}`"]]"#));
        assert!(script.contains("window.localStorage.setItem(key, value)"));
    }

    #[test]
    fn cookies_and_items_add_up() {
        let (cookie_reply, cookies) = futures::channel::oneshot::channel();
        let (page_reply, answer) = futures::channel::oneshot::channel();
        cookie_reply.send((2, 1)).unwrap();
        page_reply.send("2".to_string()).unwrap();
        let pending = Pending {
            skipped: 1,
            cookies,
            storage: Some((answer, 3)),
        };
        assert_eq!(futures::executor::block_on(pending.finish()), Ok((4, 3)));
    }

    #[test]
    fn a_page_that_answers_nonsense_took_nothing() {
        assert_eq!(parse_count("null"), None);
        assert_eq!(parse_count("\"2\""), None);
        assert_eq!(parse_count("3"), Some(3));
    }
}
