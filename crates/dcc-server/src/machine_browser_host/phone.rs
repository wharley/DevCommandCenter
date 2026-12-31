//! A task's page on the person's phone, while a test waits for them
//! (`test_page`): the page takes the phone's size, and has its own back
//! before the agent goes on. It never opens a page, only shows the one the
//! test is on.

use serde_json::Value;
use tokio::sync::oneshot;

use super::commands::Command;
use super::tabs::Scope;
use super::views::Watching;
use super::{person, Host};

/// Beyond the recorder's own (`recording`), as wide as it keeps.
const RECORDED_WIDTH: u32 = 1280;

pub enum PhoneStep {
    /// Whether the task has a page here to show.
    Has {
        scope: Scope,
        reply: oneshot::Sender<bool>,
    },
    Open {
        scope: Scope,
        size: (u32, u32),
        reply: oneshot::Sender<Result<Watching, String>>,
    },
    /// Answered once the page has its size back.
    Leave {
        scope: Scope,
        reply: oneshot::Sender<()>,
    },
}

/// A page as it was before the phone.
pub(super) struct OnPhone {
    view: u64,
    /// The tab it is, by its DevTools session: another one keeps its size.
    session: String,
    size: (u32, u32),
    before: (u32, u32),
}

impl Host {
    pub(super) async fn phone(&mut self, step: PhoneStep) {
        match step {
            PhoneStep::Has { scope, reply } => {
                let has = self
                    .tabs
                    .get_mut(&scope)
                    .is_some_and(|tab| tab.token.is_some());
                let _ = reply.send(has);
            }
            PhoneStep::Open { scope, size, reply } => {
                let opened = self.show_on_phone(scope, size).await;
                self.say_watched();
                let _ = reply.send(opened);
            }
            PhoneStep::Leave { scope, reply } => {
                self.leave_phone(&scope, reply);
                self.say_watched();
            }
        }
    }

    async fn show_on_phone(
        &mut self,
        scope: Scope,
        size: (u32, u32),
    ) -> Result<Watching, String> {
        let gone = || "the page is closed".to_string();
        let (cdp, session) = self.page_of(&scope).ok_or_else(gone)?;
        let tab = self.tabs.get_mut(&scope).ok_or_else(gone)?;
        let size = person::size(size.0, size.1);
        let mut before = tab.size;
        tab.size = size;
        if let Some(earlier) = self.phones.remove(&scope) {
            if earlier.session == session {
                before = earlier.before;
            }
            self.views.detach(earlier.view);
        }
        let watching = self.views.attach(scope.clone());
        if let Some(url) = self.urls.get(&session).filter(|url| !url.is_empty()) {
            let news = serde_json::json!({ "url": url, "loading": false });
            self.views.send(&scope, "page", news);
        }
        self.phones.insert(
            scope,
            OnPhone {
                view: watching.id,
                session: session.clone(),
                size,
                before,
            },
        );
        person::fit(&cdp, &session, size.0, size.1).await;
        Ok(watching)
    }

    fn leave_phone(&mut self, scope: &Scope, reply: oneshot::Sender<()>) {
        let Some(phone) = self.phones.remove(scope) else {
            let _ = reply.send(());
            return;
        };
        let alone = self.views.detach(phone.view).is_some();
        let recorder = self.recorders.get(scope).map(|one| one.view);
        let panel = !self
            .views
            .seen_by_others_than(&recorder.into_iter().collect::<Vec<_>>())
            .iter()
            .all(|seen| seen != scope);
        let Some((cdp, session)) = self.page_of(scope).filter(|(_, now)| *now == phone.session)
        else {
            let _ = reply.send(());
            return;
        };
        // A panel that sized the page meanwhile keeps what it asked for.
        let back = self.tabs.get_mut(scope).and_then(|tab| {
            (tab.size == phone.size).then(|| {
                tab.size = phone.before;
                phone.before
            })
        });
        tokio::spawn(async move {
            if let Some((width, height)) = back {
                person::resize(&cdp, &session, width, height).await;
                if panel {
                    person::watch(&cdp, &session, width, height).await;
                }
            }
            if !panel {
                person::unwatch(&cdp, &session).await;
                if !alone {
                    person::watch_small(&cdp, &session, RECORDED_WIDTH).await;
                }
            }
            let _ = reply.send(());
        });
    }
}

/// Asks the host; `None` where no browser runs (the Mac, or the plugin).
pub async fn ask<T>(make: impl FnOnce(oneshot::Sender<T>) -> PhoneStep) -> Option<T> {
    super::commands::ask(|reply| Command::Phone(make(reply))).await
}

/// What `apply` answered for a script, as the value it is.
pub fn evaluated(answer: &Value) -> Value {
    answer["evaluated"]
        .as_str()
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or(Value::Null)
}
