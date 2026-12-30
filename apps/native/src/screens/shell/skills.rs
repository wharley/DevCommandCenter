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
            let events = cx.subscribe_in(&skills, window, |shell, _, event, window, cx| match event {
                SkillsEvent::NewTask(root) => shell.new_task_for_skills(root, cx),
                SkillsEvent::AskAgent { task, text } => {
                    shell.ask_in_task(task, text.clone(), window, cx)
                }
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

    /// To the task's conversation, with `text` in its composer once it shows.
    fn ask_in_task(
        &mut self,
        task: &str,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_when_shown = Some((task.to_string(), text));
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.reveal_task(task, cx));
        self.conversation
            .update(cx, |conversation, cx| conversation.open(task, None, cx));
        self.show(Surface::Conversation, cx);
        self.ask_waiting(window, cx);
    }

    /// The request waiting for the task on screen goes in its composer.
    pub(super) fn ask_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((task, text)) = self.ask_when_shown.clone() else {
            return;
        };
        let conversation = self.conversation.read(cx);
        if conversation.data().map(|data| data.task_id.as_str()) != Some(task.as_str()) {
            return;
        }
        let composer = conversation.composer.clone();
        if composer.update(cx, |composer, cx| composer.append_text(&text, window, cx)) {
            self.ask_when_shown = None;
        }
    }

    pub(super) fn skills_page_element(&self) -> AnyElement {
        self.skills
            .as_ref()
            .map(|(skills, _)| skills.clone().into_any_element())
            .unwrap_or_else(|| gpui::div().into_any_element())
    }
}
