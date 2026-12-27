//! What the pull request cards do (`data::pr_ask`, drawn by
//! `room_pr_ask_view`). "Agora" commits the task's changes, pushes its
//! branch and opens the pull request through the route "Entregar sem
//! perguntar" calls, with the text DCC writes with no model; a refusal
//! (the checks before a push, no forge login) shows on the card, which
//! stays open. "Sim, fazer merge" merges through Pull Requests' own route,
//! only the commit the card showed and only when GitHub takes it; a refusal
//! shows and the card reads the pull request again. Only these clicks
//! answer: a "yes" typed in the conversation never does.

use std::collections::{HashMap, HashSet};

use gpui::{BorrowAppContext, Context};

use super::room::TeamRoom;
use crate::data::desktop_api::{ApiError, RequestInput};
use crate::data::pr_ask_store::{Answer, PrAsks};
use crate::data::pr_hub::{Detail, Item, MERGE_METHODS, merge_blocked};
use crate::data::pr_merge_readiness::waiting_on;
use crate::i18n::Translate;
use crate::ui::Toaster;

/// The checks of the commit a merge card asks about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Checks {
    None,
    Green,
    Running,
    Failing(String),
}

/// A merge card's reading of its pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MergeLook {
    pub(crate) head: String,
    pub(crate) method: &'static str,
    pub(crate) checks: Checks,
    /// Why "Sim, fazer merge" would be refused now (a locale key).
    pub(crate) held: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Loading,
    Ready(MergeLook),
    Failed(String),
}

/// The cards' state in this view; the answers are `PrAsks`'.
#[derive(Default)]
pub(crate) struct PrAskRoom {
    pub(crate) busy: HashSet<String>,
    pub(crate) errors: HashMap<String, String>,
    pub(crate) looks: HashMap<String, Look>,
}

pub(crate) fn ship_key(task_id: &str) -> String {
    format!("{task_id}:ship")
}

pub(crate) fn merge_key(task_id: &str, number: u32) -> String {
    format!("{task_id}:{number}")
}

fn item(root: &str, number: u32) -> Item {
    Item {
        repository_root: root.to_string(),
        number,
        provider: "github".into(),
        ..Item::default()
    }
}

/// What the card reads of the pull request: its commit, the method the
/// repository allows first, the checks and what holds the merge.
pub(crate) fn merge_look(detail: &Detail) -> Result<MergeLook, &'static str> {
    let checks_state = if detail.checks.iter().any(|check| check.state == "failure") {
        "failure"
    } else if detail.checks.iter().any(|check| check.state == "pending") {
        "pending"
    } else {
        "success"
    };
    let mut item = item("", 0);
    item.checks_state = checks_state.to_string();
    if let Some(key) = merge_blocked(&item, Some(&Ok(detail.clone()))) {
        return Err(key);
    }
    let merge = detail
        .merge_capabilities
        .as_ref()
        .ok_or("pullRequests.merge.unsupportedProvider")?;
    let method = MERGE_METHODS
        .into_iter()
        .find(|method| {
            merge
                .allowed_methods
                .iter()
                .any(|allowed| allowed == method)
        })
        .ok_or("pullRequests.merge.noMethods")?;
    let checks = match detail.checks.iter().find(|check| check.state == "failure") {
        Some(check) => Checks::Failing(check.name.clone()),
        None if checks_state == "pending" => Checks::Running,
        None if detail.checks.is_empty() => Checks::None,
        None => Checks::Green,
    };
    Ok(MergeLook {
        head: merge.head_sha.clone().unwrap_or_default(),
        method,
        checks,
        held: waiting_on(&item, merge).map(|wait| wait.key()),
    })
}

fn message(error: ApiError, cx: &gpui::App) -> String {
    match error {
        ApiError::Failed(message) if !message.is_empty() => message,
        _ => cx.t("pullRequests.merge.error").to_string(),
    }
}

impl TeamRoom {
    /// This computer's DCC, wherever the agent that asks lives: a pull
    /// request is opened and merged from here.
    fn pr_api(&self) -> Option<crate::data::desktop_api::DesktopApi> {
        Some(self.api.as_ref()?.of_this_computer())
    }

    pub(super) fn answer_pr(
        &mut self,
        task_id: &str,
        number: Option<u32>,
        answer: Answer,
        cx: &mut Context<Self>,
    ) {
        // The branch as git reads it now: a completed task's is not read.
        let branch = self
            .sidebar
            .read(cx)
            .task_ask(task_id, false)
            .and_then(|ask| ask.facts.git.map(|git| git.branch));
        if cx.has_global::<PrAsks>() {
            cx.update_global::<PrAsks, _>(|asks, _| asks.put(task_id, number, answer, branch));
        }
        cx.notify();
    }

    /// "Agora": commit, push and open the pull request.
    pub(super) fn ship_now(&mut self, task_id: String, cx: &mut Context<Self>) {
        let key = ship_key(&task_id);
        let Some(api) = self.pr_api() else {
            Toaster::error(cx.t("native.desktopClosed"), cx);
            return;
        };
        if !self.pr_ask.busy.insert(key.clone()) {
            return;
        }
        self.pr_ask.errors.remove(&key);
        cx.notify();
        let id = task_id.clone();
        cx.spawn(async move |room, cx| {
            let sent = cx
                .background_executor()
                .spawn(async move {
                    let token = api.changes_token(&id)?;
                    api.create_request_with(
                        &id,
                        &RequestInput {
                            title: None,
                            body: None,
                            draft: false,
                            changes_token: Some(token),
                            commit: None,
                        },
                    )
                })
                .await;
            let _ = room.update(cx, |room, cx| {
                room.pr_ask.busy.remove(&key);
                match sent {
                    Ok(()) => {
                        room.answer_pr(&task_id, None, Answer::Opened, cx);
                        if !cfg!(test) {
                            room.sidebar
                                .update(cx, |sidebar, cx| sidebar.reload_now(cx));
                        }
                    }
                    Err(error) => {
                        let text = message(error, cx);
                        room.pr_ask.errors.insert(key, text);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads the pull request a merge card asks about, once.
    pub(super) fn look_up(
        &mut self,
        task_id: &str,
        number: u32,
        root: &str,
        cx: &mut Context<Self>,
    ) {
        let key = merge_key(task_id, number);
        let Some(api) = self.pr_api() else {
            return;
        };
        if self.pr_ask.looks.contains_key(&key) {
            return;
        }
        self.pr_ask.looks.insert(key.clone(), Look::Loading);
        let item = item(root, number);
        cx.spawn(async move |room, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.pr_hub_detail(&item, false) })
                .await;
            let _ = room.update(cx, |room, cx| {
                let look = match read {
                    Ok(detail) => match merge_look(&detail) {
                        Ok(look) => Look::Ready(look),
                        Err(reason) => Look::Failed(cx.t(reason).to_string()),
                    },
                    Err(error) => Look::Failed(message(error, cx)),
                };
                room.pr_ask.looks.insert(key, look);
                cx.notify();
            });
        })
        .detach();
    }

    /// "Sim, fazer merge": the commit the card showed, nothing else.
    pub(super) fn merge_now(
        &mut self,
        task_id: String,
        number: u32,
        root: String,
        cx: &mut Context<Self>,
    ) {
        let key = merge_key(&task_id, number);
        let (Some(api), Some(Look::Ready(look))) =
            (self.pr_api(), self.pr_ask.looks.get(&key).cloned())
        else {
            return;
        };
        if !self.pr_ask.busy.insert(key.clone()) {
            return;
        }
        self.pr_ask.errors.remove(&key);
        cx.notify();
        let item = item(&root, number);
        cx.spawn(async move |room, cx| {
            let merged = cx
                .background_executor()
                .spawn(
                    async move { api.pr_hub_merge(&item, look.method, &look.head, false, false) },
                )
                .await;
            let _ = room.update(cx, |room, cx| {
                room.pr_ask.busy.remove(&key);
                match merged {
                    Ok((status, _)) => {
                        room.answer_pr(&task_id, Some(number), Answer::Merged, cx);
                        let done = match status.as_str() {
                            "merged" => "pullRequests.merge.success",
                            "queued" => "pullRequests.merge.queued",
                            _ => "pullRequests.merge.submitted",
                        };
                        Toaster::success(cx.t(done), cx);
                        if !cfg!(test) {
                            room.sidebar
                                .update(cx, |sidebar, cx| sidebar.reload_now(cx));
                        }
                    }
                    Err(error) => {
                        let text = message(error, cx);
                        room.pr_ask.errors.insert(key.clone(), text);
                        // What changed since (a new commit, the base) is
                        // read again before the card asks again.
                        room.pr_ask.looks.remove(&key);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::pr_hub::{Check, MergeCapabilities};

    fn detail(checks: &[(&str, &str)], status: &str) -> Detail {
        Detail {
            checks: checks
                .iter()
                .map(|(name, state)| Check {
                    name: name.to_string(),
                    state: state.to_string(),
                    details_url: None,
                })
                .collect(),
            merge_capabilities: Some(MergeCapabilities {
                allowed_methods: vec!["squash".into(), "rebase".into()],
                viewer_can_merge: true,
                mergeable: Some("MERGEABLE".into()),
                head_sha: Some("a41f9c2".into()),
                merge_state_status: Some(status.into()),
                ..MergeCapabilities::default()
            }),
            ..Detail::default()
        }
    }

    #[test]
    fn the_card_reads_the_commit_its_checks_and_what_holds_it() {
        let clean = merge_look(&detail(&[("test", "success")], "CLEAN")).unwrap();
        assert_eq!(clean.head, "a41f9c2");
        assert_eq!(clean.method, "squash", "the first the repository allows");
        assert_eq!(clean.checks, Checks::Green);
        assert_eq!(clean.held, None);
        let failing = merge_look(&detail(&[("lint", "failure")], "BLOCKED")).unwrap();
        assert_eq!(failing.checks, Checks::Failing("lint".into()));
        assert_eq!(failing.held, Some("pullRequests.merge.wait.checksFailing"));
        let behind = merge_look(&detail(&[], "BEHIND")).unwrap();
        assert_eq!(behind.checks, Checks::None);
        assert_eq!(behind.held, Some("pullRequests.merge.wait.behind"));
        let mut conflict = detail(&[], "DIRTY");
        conflict.merge_capabilities.as_mut().unwrap().mergeable = Some("CONFLICTING".into());
        assert_eq!(
            merge_look(&conflict),
            Err("pullRequests.merge.conflictsBlocked")
        );
    }
}
