//! Who is watching a task's tab from another computer's Browser panel: the
//! page's frames (latest wins, so a slow link shows the newest picture and
//! never a queue of old ones) and what the panel shows around them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::sync::{mpsc, Notify};

use super::tabs::Scope;

/// One watcher's side: the newest frame waiting, and the rest in order.
pub struct Watching {
    pub id: u64,
    pub frame: Arc<Mutex<Option<Value>>>,
    pub ready: Arc<Notify>,
    pub events: mpsc::UnboundedReceiver<(String, Value)>,
}

struct Watcher {
    scope: Scope,
    frame: Arc<Mutex<Option<Value>>>,
    ready: Arc<Notify>,
    events: mpsc::UnboundedSender<(String, Value)>,
}

#[derive(Default)]
pub struct Views {
    next: u64,
    watchers: HashMap<u64, Watcher>,
    /// Each tab's last frame, so an unchanged one is not sent again.
    last: HashMap<Scope, Value>,
    /// Each watched tab's title as last read (the page sets it at will).
    titles: HashMap<Scope, String>,
    /// The test account DCC is signing in on each tab, by name.
    signing: HashMap<Scope, String>,
}

impl Views {
    pub fn attach(&mut self, scope: Scope) -> Watching {
        self.next += 1;
        let frame = Arc::new(Mutex::new(self.last.get(&scope).cloned()));
        let ready = Arc::new(Notify::new());
        let (events, receiver) = mpsc::unbounded_channel();
        if frame.lock().map(|frame| frame.is_some()).unwrap_or(false) {
            ready.notify_one();
        }
        if let Some(title) = self.titles.get(&scope) {
            let _ = events.send(("page".into(), serde_json::json!({ "title": title })));
        }
        if let Some(name) = self.signing.get(&scope) {
            let _ = events.send(("signingIn".into(), serde_json::json!({ "name": name })));
        }
        self.watchers.insert(
            self.next,
            Watcher {
                scope,
                frame: frame.clone(),
                ready: ready.clone(),
                events,
            },
        );
        Watching {
            id: self.next,
            frame,
            ready,
            events: receiver,
        }
    }

    /// The watcher left; the tab it watched when nobody else does.
    pub fn detach(&mut self, id: u64) -> Option<Scope> {
        let scope = self.watchers.remove(&id)?.scope;
        if self.watched(&scope) {
            return None;
        }
        self.titles.remove(&scope);
        Some(scope)
    }

    pub fn watched(&self, scope: &Scope) -> bool {
        self.watchers
            .values()
            .any(|watcher| &watcher.scope == scope)
    }

    /// The tabs watched by anyone but these watchers.
    pub fn seen_by_others_than(&self, ids: &[u64]) -> Vec<Scope> {
        let mut scopes: Vec<Scope> = self
            .watchers
            .iter()
            .filter(|(id, _)| !ids.contains(id))
            .map(|(_, watcher)| watcher.scope.clone())
            .collect();
        scopes.sort();
        scopes.dedup();
        scopes
    }

    /// DCC signs an account in on the tab (`Some`), or no longer does.
    pub fn signing_in(&mut self, scope: &Scope, name: Option<String>) {
        self.send(scope, "signingIn", serde_json::json!({ "name": name }));
        match name {
            Some(name) => self.signing.insert(scope.clone(), name),
            None => self.signing.remove(scope),
        };
    }

    pub fn scopes(&self) -> Vec<Scope> {
        let mut scopes: Vec<Scope> = self.watchers.values().map(|w| w.scope.clone()).collect();
        scopes.sort();
        scopes.dedup();
        scopes
    }

    /// A new picture of the tab; `false` when it is the same as the last.
    pub fn frame(&mut self, scope: &Scope, frame: Value) -> bool {
        if self
            .last
            .get(scope)
            .map(|last| last["data"] == frame["data"])
            == Some(true)
        {
            return false;
        }
        for watcher in self.watchers.values().filter(|w| &w.scope == scope) {
            if let Ok(mut slot) = watcher.frame.lock() {
                *slot = Some(frame.clone());
            }
            watcher.ready.notify_one();
        }
        self.last.insert(scope.clone(), frame);
        true
    }

    /// Something every watcher of the tab sees, in order.
    pub fn send(&self, scope: &Scope, event: &str, data: Value) {
        for watcher in self.watchers.values().filter(|w| &w.scope == scope) {
            let _ = watcher.events.send((event.to_string(), data.clone()));
        }
    }

    /// The tab's title as read now; its watchers hear it when it changed.
    pub fn title(&mut self, scope: &Scope, title: String) {
        if !self.watched(scope) || self.titles.get(scope) == Some(&title) {
            return;
        }
        self.send(scope, "page", serde_json::json!({ "title": title }));
        self.titles.insert(scope.clone(), title);
    }

    /// The tab is gone: its watchers hear it, and its picture is forgotten.
    pub fn closed(&mut self, scope: &Scope) {
        self.send(scope, "closed", Value::Object(Default::default()));
        self.last.remove(scope);
        self.titles.remove(scope);
        self.signing.remove(scope);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scope(name: &str) -> Scope {
        (name.to_string(), "s".to_string())
    }

    #[test]
    fn a_watcher_gets_the_newest_frame_and_never_the_same_twice() {
        let mut views = Views::default();
        let mut watching = views.attach(scope("w"));
        assert!(views.frame(&scope("w"), json!({ "data": "a" })));
        assert!(views.frame(&scope("w"), json!({ "data": "b" })));
        assert!(!views.frame(&scope("w"), json!({ "data": "b" })));
        assert_eq!(
            watching.frame.lock().unwrap().take(),
            Some(json!({ "data": "b" }))
        );
        // Another task's frames are not this watcher's.
        views.frame(&scope("other"), json!({ "data": "c" }));
        assert_eq!(*watching.frame.lock().unwrap(), None);
        views.send(&scope("w"), "page", json!({ "url": "x" }));
        assert_eq!(watching.events.try_recv().unwrap().0, "page");
    }

    #[test]
    fn a_new_watcher_starts_from_the_last_picture() {
        let mut views = Views::default();
        let first = views.attach(scope("w"));
        views.frame(&scope("w"), json!({ "data": "a" }));
        let second = views.attach(scope("w"));
        assert_eq!(*second.frame.lock().unwrap(), Some(json!({ "data": "a" })));
        // The tab stays watched until its last watcher leaves.
        assert_eq!(views.detach(first.id), None);
        assert_eq!(views.detach(second.id), Some(scope("w")));
        assert!(views.scopes().is_empty());
    }

    #[test]
    fn a_recorder_is_nobody_seeing_the_page() {
        let mut views = Views::default();
        let recorder = views.attach(scope("w")).id;
        assert!(views.watched(&scope("w")), "its picture is drawn");
        assert!(views.seen_by_others_than(&[recorder]).is_empty());
        views.signing_in(&scope("w"), Some("Lojista".into()));
        // Who comes in the middle sees the strip too.
        let mut panel = views.attach(scope("w"));
        assert_eq!(views.seen_by_others_than(&[recorder]), [scope("w")]);
        assert_eq!(
            panel.events.try_recv().unwrap(),
            ("signingIn".into(), json!({ "name": "Lojista" }))
        );
        views.signing_in(&scope("w"), None);
        assert_eq!(panel.events.try_recv().unwrap().1, json!({ "name": null }));
    }

    #[test]
    fn a_title_reaches_its_watchers_once_and_a_new_one_at_once() {
        let mut views = Views::default();
        let mut first = views.attach(scope("w"));
        views.title(&scope("w"), "Checkout".into());
        views.title(&scope("w"), "Checkout".into());
        views.title(&scope("x"), "nobody watches".into());
        assert_eq!(
            first.events.try_recv().unwrap(),
            ("page".into(), json!({ "title": "Checkout" }))
        );
        assert!(first.events.try_recv().is_err());
        let mut second = views.attach(scope("w"));
        assert_eq!(
            second.events.try_recv().unwrap(),
            ("page".into(), json!({ "title": "Checkout" }))
        );
    }
}
