//! Skills as a page beside the rail: made the first time it is opened and
//! kept after, so a draft waits while another place is on screen. It is told
//! the projects and tasks as they change; a change recounts the rail's badge.

use gpui::{AnyElement, AppContext, Context, Entity, IntoElement, Subscription, Window};

use super::{Shell, Surface};
use crate::screens::skills::{Skills, SkillsEvent};

pub(super) type OpenSkills = (Entity<Skills>, Subscription);

impl Shell {
    pub(super) fn open_skills(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.skills.is_none() {
            let skills = cx.new(|cx| Skills::new(window, cx));
            let events = cx.subscribe(&skills, |shell, _, event, cx| match event {
                SkillsEvent::NewTask(root) => shell.new_task_for_skills(root, cx),
                SkillsEvent::Changed => shell
                    .sidebar
                    .update(cx, |sidebar, cx| sidebar.refresh_skill_count(cx)),
            });
            self.skills = Some((skills, events));
        }
        self.show(Surface::Skills, cx);
        self.feed_skills(cx);
        let open = self.sidebar.read(cx).open_task_id();
        if let Some((skills, _)) = &self.skills {
            skills.update(cx, |skills, cx| skills.enter(open, cx));
        }
    }

    /// The projects and tasks, while the page shows.
    pub(super) fn feed_skills(&mut self, cx: &mut Context<Self>) {
        if self.surface != Surface::Skills {
            return;
        }
        let places = self.sidebar.read(cx).skill_places();
        if let Some((skills, _)) = &self.skills {
            skills.update(cx, |skills, cx| skills.set_places(places, cx));
        }
    }

    fn new_task_for_skills(&mut self, root: &str, cx: &mut Context<Self>) {
        let projects = self.sidebar.read(cx).projects();
        let project = projects
            .iter()
            .find(|project| project.root_path == root)
            .cloned();
        self.show(Surface::NewTask, cx);
        if let Some(project) = project {
            self.new_task
                .update(cx, |new_task, cx| new_task.select_project(&project, cx));
        }
    }

    pub(super) fn skills_page_element(&self) -> AnyElement {
        self.skills
            .as_ref()
            .map(|(skills, _)| skills.clone().into_any_element())
            .unwrap_or_else(|| gpui::div().into_any_element())
    }
}
