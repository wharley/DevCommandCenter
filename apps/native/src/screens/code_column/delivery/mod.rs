//! The review's delivery header (`GitSectionHeader`): the branch, the pull
//! request's link, and the button that takes the task's next step —
//! commit and push (after a preview of the message), push, create or open
//! the pull request, merge it — plus the bar to bring the base in when the
//! branch is behind. The steps run in the desktop (`workspace_delivery`);
//! the pull request's state is read here, from the forge's CLI, with the
//! status.

mod actions;
mod blocked;
mod conflicts;
mod details;
mod dialogs;
mod dock;
#[cfg(test)]
mod dock_tests;
mod draft;
#[cfg(test)]
mod draft_tests;
mod header;
mod overlay;
mod pull;
mod rail;
mod request;
mod requested;
#[cfg(test)]
pub(super) mod tests;
mod toolbar;

pub use details::DeliveryDetails;
pub(super) use dialogs::field;
pub(super) use dock::failure_reason;
pub use dock::{DockControls, DockProject};
pub(super) use draft::DraftField;
pub(crate) use header::header;
pub use overlay::DeliveryOverlay;
pub(crate) use requested::RequestedStep;
pub(crate) use toolbar::toolbar;

use dcc_core::domain::commit_mode::{CommitButtonStatus, CommitMode, resolve_commit_mode};
use dcc_core::domain::workspace::Workspace;
use dcc_core::domain::workspace_git::WorkspacePrStatusOutput;
use dcc_core::domain::workspace_recap::RecapDeliveryPolicy;
use gpui::{Context, Entity};

use super::CodeColumn;
use crate::ui::text_area::TextArea;

/// How often the status loop reads the pull request again.
const PR_EVERY: std::time::Duration = std::time::Duration::from_secs(30);
/// A commit's or pull request's text scrolls inside its field past these
/// heights, so a long ✨ draft never stretches the dialog.
pub(super) const BODY_MAX_HEIGHT: f32 = 200.0;
pub(super) const SUBJECT_MAX_HEIGHT: f32 = 96.0;

/// A step that asks first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirm {
    Merge,
    SyncBase,
    /// "Concluir merge" with the conflicts resolved outside the resolver.
    CompleteMerge,
}

/// Which header opened the commit preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewOrigin {
    /// The review's "Commitar e enviar".
    Review,
    /// The conversation's menu: a commit, pushed or not.
    Dock { push: bool },
}

/// "Revisar mensagem do commit": the staged snapshot's message, editable.
pub(crate) struct Preview {
    pub origin: PreviewOrigin,
    pub subject: Entity<TextArea>,
    pub body: Entity<TextArea>,
    pub staged_files: u32,
    pub fingerprint: String,
}

/// The task and when the person last brought it back: once per return.
pub(crate) type Completion = (String, Option<String>);

#[derive(Default)]
pub(crate) struct Delivery {
    /// The task whose checkout this is (its id runs the steps; its state and
    /// worktree decide the completion after a merge).
    pub task: Option<Workspace>,
    pub pr: Option<WorkspacePrStatusOutput>,
    /// When and for which branch the pull request was last read.
    pub pr_read: Option<(std::time::Instant, Option<String>)>,
    /// A step is running (`isGitActionInProgress`).
    pub busy: bool,
    pub syncing: bool,
    /// The status is being read again.
    pub reading: bool,
    pub button: Option<CommitButtonStatus>,
    pub confirm: Option<Confirm>,
    pub preview: Option<Preview>,
    /// The conversation menu's preview is being prepared (it pushes or not).
    pub preparing: Option<bool>,
    /// "Criar PR" from the conversation's menu.
    pub request: Option<request::RequestDialog>,
    /// The ✨ writing a field of either dialog.
    pub drafting: Option<draft::Drafting>,
    /// The task completed after its merge, once.
    pub completed: Option<Completion>,
    /// `.dcc.toml`'s delivery policy and its before-merge checks, read with
    /// the pull request (`workspaceProjectAutomationConfig`).
    pub policy: Option<(RecapDeliveryPolicy, i64)>,
    /// The merge's conflict state, while git reports one (every 5s).
    pub conflicts: Option<dcc_core::domain::merge_conflict::WorkspaceGitConflictStateOutput>,
    pub _conflicts: Option<gpui::Task<()>>,
    /// When each task's own branch was last fetched.
    pub upstream: pull::UpstreamFetches,
    /// The before-push checks stopped a push: their report, in a dialog.
    pub blocked: Option<Box<dcc_core::domain::merge_conflict::WorkspaceGitValidationReport>>,
}

impl Delivery {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn button(&self) -> CommitButtonStatus {
        self.button.unwrap_or(CommitButtonStatus::Idle)
    }

    /// "PR", or "MR" on GitLab.
    pub fn request_label(&self) -> &'static str {
        if self.pr.as_ref().and_then(|pr| pr.provider.as_deref()) == Some("gitlab") {
            "MR"
        } else {
            "PR"
        }
    }
}

impl CodeColumn {
    /// The branch the header names (`gitBranch ?? workspaceBranch`).
    pub(crate) fn current_branch(&self) -> Option<String> {
        self.status
            .as_ref()
            .and_then(|status| status.current_branch.clone())
            .filter(|branch| !branch.is_empty() && branch != "HEAD")
    }

    /// The task's own branch (`workspace.branch`: the imported source's
    /// head, else its base).
    pub(crate) fn task_branch(&self) -> Option<String> {
        let task = self.delivery.task.as_ref()?;
        Some(
            task.source
                .as_ref()
                .map(|source| source.head_branch.clone())
                .unwrap_or_else(|| task.base_branch.clone()),
        )
        .filter(|branch| !branch.is_empty())
    }

    pub(crate) fn commit_mode(&self) -> CommitMode {
        let branch = self
            .current_branch()
            .or_else(|| self.task_branch())
            .unwrap_or_default();
        resolve_commit_mode(
            &branch,
            self.status.as_ref(),
            self.current_pr(),
            self.conflicts_ready(),
        )
    }

    /// The task and its pull request, the column shown or not: the
    /// conversation header's delivery needs them. With the status they are
    /// read every `PR_EVERY` (each read runs `gh`/`glab` several times), at
    /// once when the branch changes or a step asks (`force`).
    pub(crate) fn read_pull_request(&mut self, force: bool, cx: &mut Context<Self>) {
        let (Some(root), Some(Ok(reads))) = (self.root.clone(), self.reads()) else {
            return;
        };
        let branch = self.current_branch();
        let fresh = self
            .delivery
            .pr_read
            .as_ref()
            .is_some_and(|(at, read)| at.elapsed() < PR_EVERY && *read == branch);
        if !force && fresh {
            return;
        }
        self.delivery.pr_read = Some((std::time::Instant::now(), branch.clone()));
        self._pull_request = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { reads.delivery(branch).await })
                .await;
            // A machine that did not answer: what was read stays.
            let Ok(read) = read else {
                return;
            };
            let _ = this.update(cx, |column, cx| {
                if column.root.as_deref() != Some(root.as_str()) {
                    return;
                }
                let task_changed = column.delivery.task.as_ref().map(|task| &task.id)
                    != read.task.as_ref().map(|task| &task.id);
                column.delivery.task = read.task;
                column.history_task_read(cx);
                column.delivery.policy = read.policy;
                if let Some(pr) = read.pull_request {
                    column.delivery.pr = Some(pr);
                }
                column.share_read(cx);
                column.complete_if_merged(cx);
                if task_changed {
                    column.read_last_turn(cx);
                    if !cfg!(test) {
                        column.fetch_upstream(cx);
                    }
                }
                cx.notify();
            });
        }));
    }
}
