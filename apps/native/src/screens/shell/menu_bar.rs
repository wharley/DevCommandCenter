//! A task picked in the menu bar panel (`menu-bar-open-task`): its
//! conversation, on the session the panel chose.

use gpui::Context;

use super::{Shell, Surface};
use crate::screens::code_column::CodeColumnTab;

impl Shell {
    pub fn open_from_menu_bar(
        &mut self,
        task_id: String,
        session_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.reveal_task(&task_id, cx));
        self.conversation.update(cx, |conversation, cx| {
            conversation.open(&task_id, session_id, cx)
        });
        self.show(Surface::Conversation, cx);
    }

    /// A floating conversation taken over: the task, what was being written
    /// there and, when asked, its changes.
    pub fn open_from_float(
        &mut self,
        task_id: String,
        session_id: Option<String>,
        changes: bool,
        cx: &mut Context<Self>,
    ) {
        self.open_from_menu_bar(task_id, session_id, cx);
        let composer = self.conversation.read(cx).composer.clone();
        composer.update(cx, |composer, cx| composer.adopt_draft(cx));
        if changes {
            self.set_code_column(true, Some(CodeColumnTab::Changes), cx);
        }
    }
}
