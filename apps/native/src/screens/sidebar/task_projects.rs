//! The projects of the task on screen for its code column
//! (`code_column::projects`): who they are and where each one's delivery
//! stands. Their git is read here, with every other task's; the column
//! hands back what it read closer.

use gpui::Context;

use super::Sidebar;
use crate::data::git_watch::GitSnapshot;
use crate::data::project_delivery;
use crate::screens::code_column::projects::{TaskProject, TaskProjects};

impl Sidebar {
    /// None for a task of one project.
    pub fn projects_of(&self, task_id: &str) -> Option<TaskProjects> {
        let task = self.state.task(task_id)?;
        if task.members.len() < 2 {
            return None;
        }
        let list = task
            .members
            .iter()
            .map(|member| {
                let project = self.project_at(&member.root_path);
                let delivery = self
                    .state
                    .git
                    .get(&member.id)
                    .map(|snapshot| project_delivery::of(&member.branch, snapshot))
                    .unwrap_or_default();
                TaskProject {
                    id: member.id.clone(),
                    name: member.project_name.clone(),
                    icon: project.and_then(|project| project.icon.clone()),
                    color: project.and_then(|project| project.color.clone()),
                    seed: project
                        .map(|project| project.root_path.clone())
                        .unwrap_or_else(|| member.root_path.clone()),
                    root_path: member.root_path.clone(),
                    worktree_path: member.worktree_path.clone(),
                    branch: member.branch.clone(),
                    delivery,
                }
            })
            .collect();
        Some(TaskProjects {
            task_id: task.id.clone(),
            name: task.name.clone(),
            list,
        })
    }

    /// The code column read this project's git just now.
    pub fn git_was_read(&mut self, id: String, read: GitSnapshot, cx: &mut Context<Self>) {
        let before = self.state.git.insert(id, read.clone());
        let same = before.is_some_and(|before| {
            before.git == read.git && before.pr == read.pr && before.committed == read.committed
        });
        if !same {
            self.sync_items();
            cx.notify();
        }
    }

    /// Something was delivered: these are read again on the next pass, and
    /// keep what they say until then.
    pub fn read_git_again(&mut self, ids: &[String]) {
        for id in ids {
            if let Some(snapshot) = self.state.git.get_mut(id) {
                snapshot.git_at = snapshot.git_at.map(|_| 0);
                snapshot.pr_at = snapshot.pr_at.map(|_| 0);
                snapshot.diff_at = snapshot.diff_at.map(|_| 0);
            }
        }
    }
}
