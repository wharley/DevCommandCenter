//! B5 in the window: what the commit on the stage asks for. The agent gets
//! the commit (or its conflicts) in the composer, a conflicted file opens
//! in the editor, "Mudanças" comes forward, "Histórico" reads again after
//! an action, and "Nova tarefa daqui" creates a task of the commit's
//! project whose worktree starts at the commit. The editor's blame opens a
//! commit, asks the agent about a line, or shows a file's history.

use gpui::{Context, Window};

use super::{Shell, Surface};
use crate::screens::code_column::CodeColumnTab;
use crate::screens::commit_view::CommitViewEvent;
use crate::screens::file_view::BlameEvent;

impl Shell {
    pub(super) fn on_commit_event(
        &mut self,
        event: &CommitViewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            CommitViewEvent::AskAgent(prompt) => {
                self.stage.update(cx, |stage, cx| stage.show_chat(cx));
                let composer = self.conversation.read(cx).composer.clone();
                composer.update(cx, |composer, cx| composer.append_text(prompt, window, cx));
            }
            CommitViewEvent::OpenFile { root, path } => {
                let (root, path) = (root.clone(), path.clone());
                self.stage.update(cx, |stage, cx| {
                    stage.open_file(root, path, None, window, cx)
                });
            }
            CommitViewEvent::ShowChanges => {
                self.set_code_column(true, Some(CodeColumnTab::Changes), cx)
            }
            CommitViewEvent::HistoryChanged => {
                self.code_column
                    .update(cx, |column, cx| column.load_history(cx));
            }
            CommitViewEvent::NewTaskFrom { root, sha } => self.new_task_from(root, sha, cx),
            // The stage goes back to the Chat by itself.
            CommitViewEvent::Back => {}
        }
    }

    pub(super) fn on_blame_event(
        &mut self,
        event: &BlameEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            BlameEvent::OpenCommit { root, sha } => {
                let (root, sha) = (root.clone(), sha.clone());
                self.stage
                    .update(cx, |stage, cx| stage.open_commit(root, sha, window, cx));
            }
            BlameEvent::AskAgent(prompt) => {
                self.on_commit_event(&CommitViewEvent::AskAgent(prompt.clone()), window, cx)
            }
            BlameEvent::FileHistory(path) => {
                let path = path.clone();
                self.code_column
                    .update(cx, |column, cx| column.show_file_history(Some(path), cx));
                self.set_code_column(true, Some(CodeColumnTab::History), cx);
            }
            BlameEvent::ShowChanges => self.set_code_column(true, Some(CodeColumnTab::Changes), cx),
        }
    }

    /// The project of the checkout the commit was read in: on its machine,
    /// for a task of a machine.
    fn new_task_from(&mut self, root: &str, sha: &str, cx: &mut Context<Self>) {
        let sidebar = self.sidebar.read(cx);
        let found = sidebar
            .tasks()
            .iter()
            .find(|task| task.worktree_path.as_deref().unwrap_or(&task.root_path) == root)
            .and_then(|task| {
                let root = task.root_path.trim();
                sidebar
                    .projects()
                    .iter()
                    .find(|project| project.root_path.trim() == root)
                    .map(|project| (None, project.clone()))
                    .or_else(|| {
                        let (machine, project) = sidebar.machine_origin(root)?;
                        Some((Some(machine.clone()), project.clone()))
                    })
            });
        let Some((place, project)) = found else {
            crate::ui::Toaster::error(
                crate::i18n::Translate::t(&**cx, "commitView.newTaskNoProject"),
                cx,
            );
            return;
        };
        let sha = sha.to_string();
        self.show(Surface::Conversation, cx);
        self.new_task.update(cx, |new_task, cx| {
            new_task.create_in(place, &project, true, true, Some(sha), cx)
        });
    }
}
