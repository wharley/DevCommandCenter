//! The open pages of this machine's browser: one tab per task, like the
//! Mac's Browser, with T3 Code's limits — a tab nobody used for 30 minutes
//! closes, at most 8 stay open (the one unused longest gives its place to a
//! new task), and the browser itself closes 5 minutes after its last tab.

use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const TAB_LIMIT: usize = 8;
pub const TAB_IDLE: Duration = Duration::from_secs(30 * 60);
pub const BROWSER_IDLE: Duration = Duration::from_secs(5 * 60);

/// (workspace, session): the task the page belongs to.
pub type Scope = (String, String);

/// The conversation the page belongs to: none for a Browser opened before
/// the task has one, whose page is under the task's own id.
pub fn conversation(scope: &Scope) -> Option<String> {
    (scope.1 != scope.0).then(|| scope.1.clone())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub target_id: String,
    /// The DevTools session the page's commands and events use.
    pub session: String,
    /// The desktop's lifecycle token, once the page is the task's Browser.
    pub token: Option<u64>,
    /// Where an agent's open is taking it, until the page says something.
    pub heading: Option<String>,
    /// The page's, in CSS pixels, as it was last asked for.
    pub size: (u32, u32),
    pub used: Instant,
}

#[derive(Default)]
pub struct Tabs {
    by_scope: HashMap<Scope, Tab>,
    /// When the last tab went away (for the browser's own idle close).
    empty_since: Option<Instant>,
}

impl Tabs {
    pub fn get_mut(&mut self, scope: &Scope) -> Option<&mut Tab> {
        self.by_scope.get_mut(scope)
    }

    pub fn insert(&mut self, scope: Scope, tab: Tab) {
        self.empty_since = None;
        self.by_scope.insert(scope, tab);
    }

    pub fn remove(&mut self, scope: &Scope, now: Instant) -> Option<Tab> {
        let tab = self.by_scope.remove(scope);
        if self.by_scope.is_empty() && self.empty_since.is_none() {
            self.empty_since = Some(now);
        }
        tab
    }

    /// Every tab, for when the browser itself went away.
    pub fn drain(&mut self, now: Instant) -> Vec<Tab> {
        let tabs = self.by_scope.drain().map(|(_, tab)| tab).collect();
        self.empty_since = Some(now);
        tabs
    }

    pub fn by_token(&mut self, token: u64) -> Option<&mut Tab> {
        self.by_scope
            .values_mut()
            .find(|tab| tab.token == Some(token))
    }

    pub fn scope_of_token(&self, token: u64) -> Option<Scope> {
        self.by_scope
            .iter()
            .find(|(_, tab)| tab.token == Some(token))
            .map(|(scope, _)| scope.clone())
    }

    pub fn scope_of_session(&self, session: &str) -> Option<Scope> {
        self.by_scope
            .iter()
            .find(|(_, tab)| tab.session == session)
            .map(|(scope, _)| scope.clone())
    }

    pub fn scope_of_target(&self, target: &str) -> Option<Scope> {
        self.by_scope
            .iter()
            .find(|(_, tab)| tab.target_id == target)
            .map(|(scope, _)| scope.clone())
    }

    /// The tabs nobody used for `TAB_IDLE`.
    pub fn idle(&self, now: Instant) -> Vec<Scope> {
        self.by_scope
            .iter()
            .filter(|(_, tab)| now.saturating_duration_since(tab.used) >= TAB_IDLE)
            .map(|(scope, _)| scope.clone())
            .collect()
    }

    /// The tab that gives its place to a new task, when all are taken.
    pub fn to_reclaim(&self) -> Option<Scope> {
        if self.by_scope.len() < TAB_LIMIT {
            return None;
        }
        self.by_scope
            .iter()
            .min_by_key(|(_, tab)| tab.used)
            .map(|(scope, _)| scope.clone())
    }

    /// The browser has had no tab for `BROWSER_IDLE`.
    pub fn browser_idle(&self, now: Instant) -> bool {
        self.by_scope.is_empty()
            && self
                .empty_since
                .is_some_and(|since| now.saturating_duration_since(since) >= BROWSER_IDLE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(n: usize) -> Scope {
        (format!("w{n}"), format!("s{n}"))
    }

    fn tab(n: usize, used: Instant) -> Tab {
        Tab {
            target_id: format!("T{n}"),
            session: format!("S{n}"),
            token: Some(n as u64),
            heading: None,
            size: (1280, 800),
            used,
        }
    }

    #[test]
    fn a_ninth_task_takes_the_place_of_the_one_unused_longest() {
        let start = Instant::now();
        let mut tabs = Tabs::default();
        for n in 0..TAB_LIMIT - 1 {
            tabs.insert(scope(n), tab(n, start + Duration::from_secs(10 + n as u64)));
        }
        assert_eq!(tabs.to_reclaim(), None, "a place is still free");
        tabs.insert(scope(7), tab(7, start));
        assert_eq!(tabs.to_reclaim(), Some(scope(7)));
        assert_eq!(tabs.scope_of_session("S3"), Some(scope(3)));
        assert_eq!(tabs.scope_of_target("T4"), Some(scope(4)));
        assert_eq!(
            tabs.by_token(5).map(|tab| tab.target_id.clone()).as_deref(),
            Some("T5")
        );
    }

    #[test]
    fn an_unused_tab_closes_after_30_minutes_and_the_browser_5_after_the_last() {
        let start = Instant::now();
        let mut tabs = Tabs::default();
        tabs.insert(scope(1), tab(1, start));
        tabs.insert(scope(2), tab(2, start + TAB_IDLE));
        assert_eq!(tabs.idle(start + TAB_IDLE), vec![scope(1)]);
        assert!(!tabs.browser_idle(start + TAB_IDLE), "tabs are open");
        let closed = start + TAB_IDLE;
        tabs.remove(&scope(1), closed);
        tabs.remove(&scope(2), closed);
        assert!(!tabs.browser_idle(closed + BROWSER_IDLE - Duration::from_secs(1)));
        assert!(tabs.browser_idle(closed + BROWSER_IDLE));
        tabs.insert(scope(3), tab(3, closed));
        assert!(!tabs.browser_idle(closed + BROWSER_IDLE * 2), "a new tab");
        assert_eq!(tabs.drain(closed).len(), 1);
        assert!(tabs.browser_idle(closed + BROWSER_IDLE));
    }

    #[test]
    fn a_page_opened_before_the_first_conversation_belongs_to_the_task() {
        let page = |session: &str| conversation(&("w-1".into(), session.into()));
        assert_eq!(page("w-1"), None);
        assert_eq!(page("s-1").as_deref(), Some("s-1"));
    }

    #[test]
    fn a_browser_never_opened_is_not_idle() {
        assert!(!Tabs::default().browser_idle(Instant::now() + BROWSER_IDLE * 10));
    }
}
