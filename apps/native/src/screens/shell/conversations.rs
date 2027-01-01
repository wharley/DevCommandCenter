//! Conversations without a project, as the window starts and shows them.

use gpui::Context;

use super::{Shell, Surface};

impl Shell {
    /// ⌥⌘N: on the computer "Nova tarefa" shows while it is on screen.
    pub(super) fn new_conversation(&mut self, cx: &mut Context<Self>) {
        let shown = self.surface == Surface::NewTask;
        self.new_task.update(cx, |new_task, cx| {
            if shown {
                new_task.start_conversation(cx)
            } else {
                new_task.start_conversation_anywhere(cx)
            }
        });
    }

    /// The task on screen is one.
    pub(super) fn conversation_open(&self, cx: &gpui::App) -> bool {
        self.conversation.read(cx).without_project()
    }

    /// Its header, columns and composer follow once it is read again; a
    /// machine's projects are also listed by "Nova tarefa".
    pub(super) fn conversation_became_project(
        &mut self,
        task_id: &str,
        machine: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.conversation.update(cx, |conversation, cx| {
            if conversation.task_id() == Some(task_id) {
                conversation.refresh_now(cx);
            }
        });
        if let Some(machine) = machine {
            self.new_task
                .update(cx, |new_task, cx| new_task.project_added(machine, cx));
        }
    }

    /// The one on screen was deleted: "Nova tarefa" takes its place.
    pub(super) fn conversation_deleted(&mut self, task_id: &str, cx: &mut Context<Self>) {
        crate::app::float_chat::close(task_id, cx);
        if self.conversation.read(cx).task_id() != Some(task_id) {
            return;
        }
        self.conversation
            .update(cx, |conversation, cx| conversation.close(cx));
        if self.surface == Surface::Conversation {
            self.show(Surface::NewTask, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::super::Surface;
    use super::super::tests::open_shell;
    use crate::data::conversation::Conversation;
    use crate::prefs::Prefs;
    use crate::screens::code_column::CodeColumnTab;

    #[gpui::test]
    fn only_its_files_open_and_once_deleted_the_page_goes(cx: &mut TestAppContext) {
        let prefs = Prefs {
            code_column_open: false,
            code_column_tab: CodeColumnTab::Changes,
            ..Prefs::default()
        };
        let (shell, cx, _dir) = open_shell(cx, prefs);
        shell.update(cx, |shell, cx| {
            shell.conversation.update(cx, |view, cx| {
                view.show_for_tests(
                    Conversation {
                        task_id: "c".into(),
                        project_id: Some("dcc-conversation-1".into()),
                        ..Conversation::default()
                    },
                    cx,
                )
            });
            shell.show(Surface::Conversation, cx);
            assert!(shell.conversation_open(cx));

            shell.toggle_code_column(CodeColumnTab::Changes, cx);
            assert!(!shell.prefs.code_column_open, "nothing of Git to open");
            shell.toggle_code_column(CodeColumnTab::Files, cx);
            assert!(shell.prefs.code_column_open);
            assert_eq!(shell.prefs.code_column_tab, CodeColumnTab::Changes);

            shell.conversation_deleted("another", cx);
            assert!(shell.surface == Surface::Conversation);
            shell.conversation_deleted("c", cx);
            assert!(shell.surface == Surface::NewTask);
            assert!(shell.conversation.read(cx).data().is_none());
        });
    }
}
