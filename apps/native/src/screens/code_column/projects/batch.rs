//! "Entregar os 2": every project waiting for the person committed, sent
//! and with its pull request open, one at a time, in the task's order. The
//! messages are reviewed first; one that stops does not undo the others,
//! says how far it got and can be tried again from there.

use gpui::{AppContext, Context, Entity, Task, Window};

use super::super::{CodeColumn, CodeColumnEvent};
use super::TaskProject;
use crate::data::checkout_reads::CheckoutReads;
use crate::data::delivery_rail::Standing;
use crate::data::desktop_api::{
    ApiError, CommitSuggestion, DesktopApi, RequestInput, ReviewedCommit,
};
use crate::data::git_watch::run_blocking;
use crate::data::task_place::TaskPlace;
use crate::i18n::Translate;
use crate::ui::Toaster;
use crate::ui::text_input::TextInput;

/// What a project still needs to be delivered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Steps {
    pub commit: bool,
    pub push: bool,
    pub request: bool,
}

impl Steps {
    fn of(project: &TaskProject) -> Self {
        let standing = project.delivery.standing;
        let commit = standing == Some(Standing::ToCommit);
        Self {
            commit,
            push: commit || standing == Some(Standing::ToPush),
            request: !project.delivery.request_open,
        }
    }

    /// Under `codeColumn.projects.batch.steps`.
    pub fn key(self) -> &'static str {
        match (self.commit, self.push, self.request) {
            (true, _, true) => "commitPushRequest",
            (true, _, false) => "commitPush",
            (false, true, true) => "pushRequest",
            (false, true, false) => "push",
            (false, false, _) => "request",
        }
    }
}

/// The commit being prepared: everything staged when nothing is, with its
/// suggested message.
#[derive(Debug, PartialEq)]
pub(crate) enum Prepared {
    Loading,
    Ready(Option<CommitSuggestion>),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Outcome {
    Waiting,
    Running,
    /// Its pull request, when the forge already lists it.
    Delivered(Option<(u32, Option<String>)>),
    Stopped(String),
}

pub(crate) struct Item {
    pub project: TaskProject,
    pub picked: bool,
    /// What it needed when the review opened, and what is left of it.
    pub steps: Steps,
    pub left: Steps,
    /// The commit's message, else the pull request's title; none when there
    /// is nothing to write.
    pub message: Option<Entity<TextInput>>,
    pub prepared: Prepared,
    pub outcome: Outcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Review,
    Running,
    Done,
}

pub(crate) struct Batch {
    pub items: Vec<Item>,
    pub stage: Stage,
    /// The ✨ writing an item's message.
    pub drafting: Option<(usize, Task<()>)>,
    _prepare: Vec<Task<()>>,
    _run: Option<Task<()>>,
}

impl Batch {
    pub fn picked(&self) -> usize {
        self.items.iter().filter(|item| item.picked).count()
    }

    /// Every picked project is prepared and has its message.
    pub fn ready(&self, cx: &gpui::App) -> bool {
        self.picked() > 0
            && self
                .items
                .iter()
                .filter(|item| item.picked)
                .all(|item| item.ready(cx))
    }
}

impl Item {
    fn ready(&self, cx: &gpui::App) -> bool {
        matches!(self.prepared, Prepared::Ready(_))
            && self
                .message
                .as_ref()
                .is_none_or(|message| !message.read(cx).text().trim().is_empty())
    }
}

/// One project's delivery, off the window's thread.
struct Order {
    api: DesktopApi,
    reads: Result<CheckoutReads, ApiError>,
    id: String,
    message: String,
    left: Steps,
    prepared: Option<CommitSuggestion>,
}

struct Report {
    result: Result<Option<(u32, Option<String>)>, ApiError>,
    left: Steps,
}

fn carry_out(order: Order) -> Report {
    let Order {
        api,
        reads,
        id,
        message,
        left,
        prepared,
    } = order;
    let commit = |suggestion: CommitSuggestion| ReviewedCommit {
        message: message.clone(),
        body: suggestion.body.filter(|body| !body.trim().is_empty()),
        staged_fingerprint: suggestion.staged_fingerprint,
        push: true,
    };
    let sent = (|| {
        let commit = match (left.commit, prepared) {
            (false, _) => None,
            (true, Some(suggestion)) => Some(commit(suggestion)),
            // Trying again: the files may have moved since the review.
            (true, None) => Some(commit(api.prepare_commit(&id)?)),
        };
        if left.request {
            // Its checks, the commit, the push and the request, in one go.
            return api.create_request_with(
                &id,
                &RequestInput {
                    title: Some(message.clone()).filter(|title| !title.is_empty()),
                    commit,
                    ..RequestInput::default()
                },
            );
        }
        match commit {
            Some(commit) => api.commit_reviewed(
                &id,
                &commit.message,
                commit.body.as_deref(),
                &commit.staged_fingerprint,
                true,
            ),
            None => api.deliver(&id, "push"),
        }
    })();
    let reads = reads.ok();
    let status = reads.as_ref().and_then(|reads| reads.status().ok());
    match sent {
        Ok(()) => {
            let branch = status.and_then(|status| status.current_branch);
            let request = reads
                .and_then(|reads| run_blocking(reads.delivery(branch)).ok())
                .and_then(|delivery| delivery.pull_request)
                .and_then(|pr| Some((pr.number?, pr.url)));
            Report {
                result: Ok(request),
                left: Steps {
                    commit: false,
                    push: false,
                    request: false,
                },
            }
        }
        // How far it got, to say it and to go on from there.
        Err(error) => {
            let commit = left.commit
                && status
                    .as_ref()
                    .is_none_or(|status| !status.staged.is_empty());
            let push = commit
                || (left.push
                    && status
                        .as_ref()
                        .is_none_or(|status| status.ahead_of_remote_count > 0));
            Report {
                result: Err(error),
                left: Steps {
                    commit,
                    push,
                    ..left
                },
            }
        }
    }
}

impl CodeColumn {
    /// The projects whose next step is the person's.
    pub(crate) fn deliverable_count(&self) -> usize {
        self.project_deliveries()
            .iter()
            .filter(|delivery| delivery.deliverable())
            .count()
    }

    /// How many "Entregar os N" would take: none on the projects' own
    /// checkouts, or for a single one.
    pub fn batch_offer(&self) -> Option<usize> {
        let task = self.projects.task.as_ref()?;
        let count = self.deliverable_count();
        (task.isolated() && count > 1).then_some(count)
    }

    fn project_api(&self, project: &TaskProject) -> Result<DesktopApi, ApiError> {
        TaskPlace::reach(project.checkout(), self.endpoint.clone()).map(|(api, _)| api)
    }

    fn project_reads(&self, project: &TaskProject) -> Result<CheckoutReads, ApiError> {
        let place = TaskPlace::of(project.checkout(), None).ok_or(ApiError::DesktopClosed)?;
        self.reads_at(&place)
    }

    /// "Entregar os N": the review, each commit prepared as it opens.
    pub fn open_batch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.batch_offer().is_none() || self.delivery.busy || self.projects.batch.is_some() {
            return;
        }
        let task_name = self
            .projects
            .task
            .as_ref()
            .map(|task| task.name.clone())
            .unwrap_or_default();
        let deliveries = self.project_deliveries();
        let items: Vec<Item> = self
            .project_list()
            .to_vec()
            .into_iter()
            .zip(deliveries)
            .filter(|(_, delivery)| delivery.deliverable())
            .map(|(project, delivery)| {
                let project = TaskProject {
                    delivery,
                    ..project
                };
                let steps = Steps::of(&project);
                let message = (steps.commit || steps.request).then(|| {
                    let title = task_name.clone();
                    cx.new(|cx| {
                        let mut input = TextInput::new(window, cx);
                        if !steps.commit {
                            input.set_text(title, cx);
                        }
                        input
                    })
                });
                Item {
                    project,
                    picked: true,
                    steps,
                    left: steps,
                    message,
                    prepared: if steps.commit {
                        Prepared::Loading
                    } else {
                        Prepared::Ready(None)
                    },
                    outcome: Outcome::Waiting,
                }
            })
            .collect();
        let prepare = items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.steps.commit)
            .map(|(index, item)| {
                let (api, id) = (self.project_api(&item.project), item.project.id.clone());
                cx.spawn(async move |this, cx| {
                    let suggestion = cx
                        .background_executor()
                        .spawn(async move { api?.prepare_commit(&id) })
                        .await;
                    let _ = this.update(cx, |column, cx| {
                        column.batch_prepared(index, suggestion, cx);
                    });
                })
            })
            .collect();
        self.projects.batch = Some(Batch {
            items,
            stage: Stage::Review,
            drafting: None,
            _prepare: prepare,
            _run: None,
        });
        cx.notify();
    }

    fn batch_prepared(
        &mut self,
        index: usize,
        suggestion: Result<CommitSuggestion, ApiError>,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self
            .projects
            .batch
            .as_mut()
            .and_then(|batch| batch.items.get_mut(index))
        else {
            return;
        };
        item.prepared = match suggestion {
            Ok(suggestion) => {
                if let Some(message) = &item.message {
                    let subject = suggestion.subject.clone();
                    message.update(cx, |input, cx| input.set_text(subject, cx));
                }
                Prepared::Ready(Some(suggestion))
            }
            Err(error) => {
                item.picked = false;
                Prepared::Failed(error.text(cx))
            }
        };
        cx.notify();
    }

    pub(crate) fn pick_in_batch(&mut self, index: usize, picked: bool, cx: &mut Context<Self>) {
        if let Some(batch) = self.projects.batch.as_mut()
            && let Some(item) = batch.items.get_mut(index)
        {
            item.picked = picked && !matches!(item.prepared, Prepared::Failed(_));
            cx.notify();
        }
    }

    pub(crate) fn close_batch(&mut self, cx: &mut Context<Self>) {
        if self
            .projects
            .batch
            .as_ref()
            .is_some_and(|batch| batch.stage != Stage::Running)
        {
            self.projects.batch = None;
            // Opening it staged the files.
            self.refresh_git(cx);
            cx.notify();
        }
    }

    /// The ✨ of an item: writes its message, or stops writing it.
    pub(crate) fn draft_in_batch(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(batch) = self.projects.batch.as_mut() else {
            return;
        };
        if let Some((writing, _)) = &batch.drafting {
            if *writing == index {
                batch.drafting = None;
                cx.notify();
            }
            return;
        }
        let Some(item) = batch.items.get(index) else {
            return;
        };
        let field = if item.steps.commit {
            super::super::delivery::DraftField::CommitSubject
        } else {
            super::super::delivery::DraftField::RequestTitle
        };
        let (project, id) = (item.project.clone(), item.project.id.clone());
        let api = self.project_api(&project);
        let task = cx.spawn(async move |this, cx| {
            let text = cx
                .background_executor()
                .spawn(async move { api?.draft(&id, field.api_name(), None) })
                .await;
            let _ = this.update(cx, |column, cx| {
                let Some(batch) = column.projects.batch.as_mut() else {
                    return;
                };
                batch.drafting = None;
                match text {
                    Ok(text) => {
                        if let Some(message) = &batch.items[index].message {
                            message.update(cx, |input, cx| input.set_text(text, cx));
                        }
                    }
                    Err(error) => {
                        let reason = error.text(cx);
                        Toaster::error_with(cx.t("commit.draft.failed"), reason, cx);
                    }
                }
                cx.notify();
            });
        });
        if let Some(batch) = self.projects.batch.as_mut() {
            batch.drafting = Some((index, task));
        }
        cx.notify();
    }

    /// "Entregar os N", reviewed.
    pub(crate) fn run_batch(&mut self, cx: &mut Context<Self>) {
        let Some(batch) = self.projects.batch.as_mut() else {
            return;
        };
        if batch.stage != Stage::Review || !batch.ready(cx) {
            return;
        }
        batch.items.retain(|item| item.picked);
        let all = (0..batch.items.len()).collect();
        self.deliver_items(all, cx);
    }

    /// "Tentar de novo": one that stopped, from where it stopped.
    pub(crate) fn retry_in_batch(&mut self, index: usize, cx: &mut Context<Self>) {
        let stopped = self.projects.batch.as_ref().is_some_and(|batch| {
            batch.stage == Stage::Done
                && matches!(
                    batch.items.get(index).map(|item| &item.outcome),
                    Some(Outcome::Stopped(_))
                )
        });
        if stopped {
            self.deliver_items(vec![index], cx);
        }
    }

    fn deliver_items(&mut self, indexes: Vec<usize>, cx: &mut Context<Self>) {
        let Some(batch) = self.projects.batch.as_mut() else {
            return;
        };
        batch.drafting = None;
        batch.stage = Stage::Running;
        for index in &indexes {
            batch.items[*index].outcome = Outcome::Waiting;
        }
        self.delivery.busy = true;
        cx.notify();
        let run = cx.spawn(async move |this, cx| {
            for index in indexes {
                let Ok(Some(order)) = this.update(cx, |column, cx| column.batch_order(index, cx))
                else {
                    return;
                };
                let report = match order {
                    Ok(order) => {
                        cx.background_executor()
                            .spawn(async move { carry_out(order) })
                            .await
                    }
                    Err((error, left)) => Report {
                        result: Err(error),
                        left,
                    },
                };
                let _ = this.update(cx, |column, cx| column.batch_item_done(index, report, cx));
            }
            let _ = this.update(cx, |column, cx| column.batch_done(cx));
        });
        if let Some(batch) = self.projects.batch.as_mut() {
            batch._run = Some(run);
        }
    }

    #[allow(clippy::type_complexity)]
    fn batch_order(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<Result<Order, (ApiError, Steps)>> {
        let project = self
            .projects
            .batch
            .as_ref()?
            .items
            .get(index)?
            .project
            .clone();
        let (api, reads) = (self.project_api(&project), self.project_reads(&project));
        let item = self.projects.batch.as_mut()?.items.get_mut(index)?;
        item.outcome = Outcome::Running;
        cx.notify();
        let message = item
            .message
            .as_ref()
            .map(|message| message.read(cx).text().trim().to_string())
            .unwrap_or_default();
        // The reviewed snapshot is good for one try.
        let prepared = match std::mem::replace(&mut item.prepared, Prepared::Ready(None)) {
            Prepared::Ready(prepared) => prepared,
            _ => None,
        };
        let left = item.left;
        Some(match api {
            Ok(api) => Ok(Order {
                api,
                reads,
                id: project.id,
                message,
                left,
                prepared,
            }),
            Err(error) => Err((error, left)),
        })
    }

    fn batch_item_done(&mut self, index: usize, report: Report, cx: &mut Context<Self>) {
        let Some(item) = self
            .projects
            .batch
            .as_mut()
            .and_then(|batch| batch.items.get_mut(index))
        else {
            return;
        };
        item.left = report.left;
        item.outcome = match report.result {
            Ok(request) => Outcome::Delivered(request),
            Err(error) => Outcome::Stopped(super::super::delivery::failure_reason(error, cx)),
        };
        cx.notify();
    }

    fn batch_done(&mut self, cx: &mut Context<Self>) {
        self.delivery.busy = false;
        let mut ids = Vec::new();
        if let Some(batch) = self.projects.batch.as_mut() {
            batch.stage = Stage::Done;
            ids = batch
                .items
                .iter()
                .map(|item| item.project.id.clone())
                .collect();
        }
        if let Some(sidebar) = self.sidebar.as_ref().and_then(|sidebar| sidebar.upgrade()) {
            cx.defer(move |cx| {
                sidebar.update(cx, |sidebar, _| sidebar.read_git_again(&ids));
            });
        }
        self.refresh_git(cx);
        cx.notify();
    }

    /// "Ver mudanças" of one that stopped.
    pub(crate) fn see_batch_project(&mut self, index: usize, cx: &mut Context<Self>) {
        let id = self
            .projects
            .batch
            .as_ref()
            .and_then(|batch| batch.items.get(index))
            .map(|item| item.project.id.clone());
        self.close_batch(cx);
        if let Some(id) = id {
            self.show_project(&id, cx);
            cx.emit(CodeColumnEvent::ReviewChanges);
        }
    }
}
