//! The badge on the Skills tool: how much context the open task's checkout
//! gives its agents (`skills_detect_context`), counted off the UI thread when
//! the task changes and every half minute.

use gpui::Context;

use super::Sidebar;
use crate::data::skill_places::SkillPlaces;
use dcc_infra::skills_context::total_skill_context_count;

impl Sidebar {
    /// Where the Skills page can go.
    pub fn skill_places(&self) -> SkillPlaces {
        SkillPlaces::new(self.projects(), self.tasks(), |root| {
            self.project_at(root).cloned()
        })
    }

    pub fn open_task_id(&self) -> Option<String> {
        self.state.selected_task_id.clone()
    }

    pub fn refresh_skill_count(&mut self, cx: &mut Context<Self>) {
        let root = self
            .state
            .selected_task_id
            .as_deref()
            .and_then(|id| self.state.task(id))
            .map(|task| {
                task.worktree_path
                    .as_deref()
                    .map(str::trim)
                    .filter(|path| !path.is_empty())
                    .unwrap_or(task.root_path.trim())
                    .to_string()
            });
        let Some(root) = root.filter(|root| !root.is_empty()) else {
            if self.skill_count != 0 {
                self.skill_count = 0;
                cx.notify();
            }
            return;
        };
        cx.spawn(async move |this, cx| {
            let count = cx
                .background_executor()
                .spawn(async move {
                    crate::data::skills_checkout::read(&root)
                        .ok()
                        .map(|read| total_skill_context_count(&read.detections))
                })
                .await;
            // A machine that does not answer leaves the count as it was.
            let Some(count) = count else {
                return;
            };
            let _ = this.update(cx, |sidebar, cx| {
                if sidebar.skill_count != count {
                    sidebar.skill_count = count;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
