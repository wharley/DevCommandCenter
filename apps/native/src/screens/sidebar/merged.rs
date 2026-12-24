//! The tasks whose pull request merged, as the sidebar's rows read it: for
//! the shell to tell the agent the work started with (`shell::shipped`).

use super::Sidebar;
use crate::data::project_delivery::{Need, all_merged};
use crate::data::recap::PrState;
use crate::data::tasks::TaskSummary;

/// A task with a merged pull request.
#[derive(Clone, Debug, PartialEq)]
pub struct MergedTask {
    pub id: String,
    pub name: String,
    /// The project's own checkout, which outlives the task's worktree: the
    /// pull request is read from it after the task is completed.
    pub checkout: String,
    pub number: u32,
}

impl Sidebar {
    /// Every task whose own pull request merged; of several projects, once
    /// all that changed are.
    pub fn merged_tasks(&self) -> Vec<MergedTask> {
        self.state
            .data
            .tasks
            .iter()
            .filter_map(|task: &TaskSummary| {
                if !task.members.is_empty() {
                    return self.merged_projects(task);
                }
                let meta = self.state.row_git(task).meta?;
                (meta.pr_state == Some(PrState::Merged)).then_some(())?;
                Some(MergedTask {
                    id: task.id.clone(),
                    name: task.name.clone(),
                    checkout: task.root_path.clone(),
                    number: meta.pr_number?,
                })
            })
            .collect()
    }

    fn merged_projects(&self, task: &TaskSummary) -> Option<MergedTask> {
        let deliveries = self.state.deliveries(task);
        all_merged(&deliveries).then_some(())?;
        let (member, number) = task
            .members
            .iter()
            .zip(&deliveries)
            .find(|(_, delivery)| delivery.need() == Need::Delivered)
            .and_then(|(member, delivery)| Some((member, delivery.request.as_ref()?.0)))?;
        Some(MergedTask {
            id: task.id.clone(),
            name: task.name.clone(),
            checkout: member.root_path.clone(),
            number,
        })
    }
}
