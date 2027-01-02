//! The projects of a multi-project task in the code column
//! (`docs/mockups/entrega-por-projeto.html`, local): one row each under the
//! tabs, saying where its delivery stands. The one picked is what the whole
//! column shows: files, changes, history, the rail and the header's button.
//! A task of one project has no list.
//!
//! The rows come from the sidebar, which reads every project's git; the
//! picked one's from the column itself, which reads it closer and hands
//! what it read back (`share_read`).

pub(crate) mod batch;
mod batch_view;
pub(crate) mod view;

pub(super) use batch_view::batch_dialog;

#[cfg(test)]
mod tests;

use dcc_core::domain::workspace_git::WorkspacePrStatusOutput;
use gpui::Context;

use super::{CodeColumn, Loaded};
use crate::data::git_watch::{DiffTotals, GitSnapshot};
use crate::data::project_delivery::{self, ProjectDelivery};
use crate::data::task_place::TaskPlace;
use crate::data::time::now_ms;

/// One project of the open task.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskProject {
    /// Its own workspace: what its delivery is asked for.
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    /// Picks its animal when it has no icon of its own.
    pub seed: String,
    pub root_path: String,
    pub worktree_path: Option<String>,
    pub branch: String,
    pub delivery: ProjectDelivery,
}

impl TaskProject {
    /// Where its work is.
    pub fn checkout(&self) -> &str {
        self.worktree_path.as_deref().unwrap_or(&self.root_path)
    }
}

/// The open task's projects, in its order: the first is where its
/// conversation is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaskProjects {
    pub task_id: String,
    pub name: String,
    pub list: Vec<TaskProject>,
}

impl TaskProjects {
    /// Each project in a worktree of its own; else the agent works on the
    /// projects' own checkouts.
    pub fn isolated(&self) -> bool {
        self.list
            .iter()
            .all(|project| project.worktree_path.is_some())
    }
}

#[derive(Default)]
pub(crate) struct Projects {
    /// The task's own checkout, where the column starts.
    pub task_root: Option<String>,
    pub task: Option<TaskProjects>,
    /// "Sem mudanças: …" opened.
    pub unchanged_open: bool,
    /// "Entregar os N", open.
    pub batch: Option<batch::Batch>,
}

impl Projects {
    /// The task's checkout: another one starts over. False when it is the
    /// same task, whose picked project stays.
    pub fn start(&mut self, root: Option<&str>) -> bool {
        if self.task_root.as_deref() == root {
            return false;
        }
        self.task_root = root.map(str::to_string);
        self.task = None;
        self.unchanged_open = false;
        // A delivery on its way goes on, and still says how it ended.
        if self
            .batch
            .as_ref()
            .is_some_and(|batch| batch.stage != batch::Stage::Running)
        {
            self.batch = None;
        }
        true
    }
}

impl CodeColumn {
    /// The open task's projects as the sidebar reads them; none for a task
    /// of one project.
    pub fn set_projects(&mut self, task: Option<TaskProjects>, cx: &mut Context<Self>) {
        let task = task.filter(|task| task.list.len() > 1);
        if task == self.projects.task {
            return;
        }
        self.projects.task = task;
        // Another project may be the last one that was missing.
        self.complete_if_merged(cx);
        cx.notify();
    }

    pub(crate) fn project_list(&self) -> &[TaskProject] {
        self.projects.task.as_ref().map_or(&[], |task| &task.list)
    }

    /// The project the column shows; none for a task of one project, and
    /// while a delegation's worktree is under review.
    pub fn shown_project(&self) -> Option<&TaskProject> {
        let root = self.root.as_deref()?;
        self.project_list()
            .iter()
            .find(|project| project.checkout() == root)
    }

    /// The project shown when it is not the one the conversation is in.
    pub fn other_project(&self) -> Option<&TaskProject> {
        self.shown_project()
            .filter(|project| Some(project.checkout()) != self.projects.task_root.as_deref())
    }

    /// Shows a project: the whole column follows.
    pub(crate) fn show_project(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(checkout) = self
            .project_list()
            .iter()
            .find(|project| project.id == id)
            .map(|project| project.checkout().to_string())
        else {
            return;
        };
        if self.root.as_deref() == Some(checkout.as_str()) || self.delivery.busy {
            return;
        }
        self.delegation_review = None;
        self.selected = None;
        self.open_diff = None;
        self.switch_root(Some(checkout), cx);
        // The person is choosing: the tab they are on stays.
        self.files_while_empty = Some(false);
    }

    /// Back to the project the conversation is in.
    pub(crate) fn show_task_project(&mut self, cx: &mut Context<Self>) {
        if self.other_project().is_some() {
            let root = self.projects.task_root.clone();
            self.switch_root(root, cx);
        }
    }

    /// A file of a checkout as the agent finds it: the conversation runs in
    /// the first project, so the others' files go with their whole path.
    pub fn agent_path(&self, root: &str, path: &str) -> String {
        let elsewhere = Some(root) != self.projects.task_root.as_deref()
            && self
                .project_list()
                .iter()
                .any(|project| project.checkout() == root);
        match TaskPlace::of(root, None).filter(|_| elsewhere) {
            Some(place) => format!("{}/{path}", place.root.trim_end_matches('/')),
            None => path.to_string(),
        }
    }

    /// What the column itself read of the project it shows.
    fn own_read(&self) -> Option<GitSnapshot> {
        let status = self.status.clone()?;
        let Loaded::Ready(branch) = &self.changes.branch else {
            return None;
        };
        // Until the task is read, neither is its pull request.
        self.delivery.task.as_ref()?;
        let now = Some(now_ms());
        Some(GitSnapshot {
            git: Some(status),
            pr: self.delivery.pr.clone(),
            committed: Some(DiffTotals::of(branch)),
            git_at: now,
            pr_at: now,
            diff_at: now,
            imported_branch: None,
        })
    }

    /// The pull request the shown work is in: in a multi-project task, not
    /// one merged before what is changed now.
    pub(crate) fn current_pr(&self) -> Option<&WorkspacePrStatusOutput> {
        let pr = self.delivery.pr.as_ref();
        if self.project_list().is_empty() {
            return pr;
        }
        project_delivery::current_request(self.status.as_ref(), pr)
    }

    /// Every project's delivery, the shown one as the column has it now.
    pub(crate) fn project_deliveries(&self) -> Vec<ProjectDelivery> {
        let shown = self.shown_project().map(|project| project.id.as_str());
        let own = shown.and_then(|_| self.own_read());
        self.project_list()
            .iter()
            .map(|project| match &own {
                Some(own) if shown == Some(project.id.as_str()) => {
                    project_delivery::of(&project.branch, own)
                }
                _ => project.delivery.clone(),
            })
            .collect()
    }

    /// Files with uncommitted work in the projects not shown.
    pub(crate) fn other_projects_changes(&self) -> usize {
        let shown = self.shown_project().map(|project| project.id.as_str());
        self.project_list()
            .iter()
            .filter(|project| shown != Some(project.id.as_str()))
            .map(|project| project.delivery.changes as usize)
            .sum()
    }

    /// The other projects have nothing to deliver either.
    pub(crate) fn other_projects_unchanged(&self) -> bool {
        let shown = self.shown_project().map(|project| project.id.as_str());
        self.project_list()
            .iter()
            .filter(|project| shown != Some(project.id.as_str()))
            .all(|project| project.delivery.unchanged())
    }

    /// Another project has work to look at.
    pub fn others_have_changes(&self) -> bool {
        let shown = self.shown_project().map(|project| project.id.as_str());
        self.project_list()
            .iter()
            .filter(|project| shown != Some(project.id.as_str()))
            .any(|project| project.delivery.additions > 0 || project.delivery.deletions > 0)
    }

    /// Hands what was just read to the sidebar: its row and this list then
    /// say the same, also once another project is shown.
    pub(crate) fn share_read(&self, cx: &mut Context<Self>) {
        let (Some(project), Some(read)) = (self.shown_project(), self.own_read()) else {
            return;
        };
        let id = project.id.clone();
        if let Some(sidebar) = self.sidebar.as_ref().and_then(|sidebar| sidebar.upgrade()) {
            // Not now: the sidebar may be what this column is drawn from.
            cx.defer(move |cx| {
                sidebar.update(cx, |sidebar, cx| sidebar.git_was_read(id, read, cx));
            });
        }
    }
}
