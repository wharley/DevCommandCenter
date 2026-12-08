//! One Browser page per task: the native app keeps each task's page alive
//! while another task is on screen, so the desktop keeps each page's
//! lifecycle, visibility, grant and maps apart ([`BrowserPage`]). A page is
//! found by its scope (workspace and session) or by its lifecycle token;
//! tokens are unique across pages, so a report or an operation can never
//! reach another task's page. The audit ring is one for the process.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use crate::browser_commands::{BrowserAuditRecord, BrowserPage, MAX_BROWSER_AUDIT_ENTRIES};

/// Every task's Browser page.
#[derive(Clone)]
pub struct BrowserState {
    pages: Arc<Mutex<HashMap<String, BrowserPage>>>,
    audit: Arc<Mutex<VecDeque<BrowserAuditRecord>>>,
    tokens: Arc<AtomicU64>,
}

impl Default for BrowserState {
    fn default() -> Self {
        Self {
            pages: Arc::default(),
            audit: Arc::new(Mutex::new(VecDeque::with_capacity(
                MAX_BROWSER_AUDIT_ENTRIES,
            ))),
            tokens: Arc::new(AtomicU64::new(0)),
        }
    }
}

fn key(workspace_id: &str, session_id: Option<&str>) -> String {
    format!("{}\u{1f}|{}", workspace_id, session_id.unwrap_or(""))
}

impl BrowserState {
    /// The scope's page, a closed one the first time it is asked for.
    pub fn page(&self, workspace_id: &str, session_id: Option<&str>) -> BrowserPage {
        let Ok(mut pages) = self.pages.lock() else {
            return BrowserPage::sharing(self.audit.clone(), self.tokens.clone());
        };
        pages
            .entry(key(workspace_id, session_id))
            .or_insert_with(|| BrowserPage::sharing(self.audit.clone(), self.tokens.clone()))
            .clone()
    }

    /// The open page whose lifecycle this token is.
    pub fn page_by_token(&self, lifecycle_token: u64) -> Option<BrowserPage> {
        self.all()
            .into_iter()
            .find(|page| page.open_token() == Some(lifecycle_token))
    }

    /// Every page the desktop knows.
    pub fn all(&self) -> Vec<BrowserPage> {
        self.pages
            .lock()
            .map(|pages| pages.values().cloned().collect())
            .unwrap_or_default()
    }

    /// How many pages are open now.
    pub fn open_count(&self) -> usize {
        self.all()
            .iter()
            .filter(|page| page.open_token().is_some())
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_scope_has_its_own_page_and_the_same_one_every_time() {
        let state = BrowserState::default();
        let first = state.page("task-a", Some("s1"));
        let again = state.page("task-a", Some("s1"));
        let other = state.page("task-b", Some("s2"));
        assert!(first.same_page(&again));
        assert!(!first.same_page(&other));
        assert_eq!(state.all().len(), 2);
        assert_eq!(state.open_count(), 0);
        assert!(state.page_by_token(1).is_none());
    }

    #[tokio::test]
    async fn two_tasks_keep_their_own_page_token_and_visibility() {
        use crate::browser_commands::{
            browser_page_is_operable, page_driver, remote_browser_close, remote_browser_report,
            PageDriver,
        };
        use crate::http_api::PageReport;
        let state = BrowserState::default();
        let (a, b) = (state.page("task-a", Some("s-a")), state.page("task-b", Some("s-b")));
        let token_a = a.pretend_open("task-a", Some("s-a"));
        let token_b = b.pretend_open("task-b", Some("s-b"));
        assert_ne!(token_a, token_b, "tokens are unique across pages");
        assert_eq!(state.open_count(), 2);
        assert!(state.page_by_token(token_a).unwrap().same_page(&a));
        assert!(state.page_by_token(token_b).unwrap().same_page(&b));
        // An operation goes to its own page's token only.
        assert!(matches!(page_driver(&a), Ok(PageDriver::Remote(token)) if token == token_a));
        assert!(matches!(page_driver(&b), Ok(PageDriver::Remote(token)) if token == token_b));
        // B went behind another task; A still shows.
        remote_browser_report(&b, token_b, PageReport::Visibility { visible: false })
            .await
            .unwrap();
        assert!(!b.is_visible());
        assert!(a.is_visible());
        // Its agent still works on it, out of view.
        assert!(browser_page_is_operable(&b, b.is_visible()).unwrap());
        // One page's token is stale on the other.
        assert!(remote_browser_report(&a, token_b, PageReport::Visibility { visible: false })
            .await
            .is_err());
        // Closing A leaves B open.
        remote_browser_close(&a, Some(token_a)).await.unwrap();
        assert!(state.page_by_token(token_a).is_none());
        assert!(!browser_page_is_operable(&a, a.is_visible()).unwrap(), "closed");
        assert!(state.page_by_token(token_b).is_some());
        assert_eq!(state.open_count(), 1);
    }
}
