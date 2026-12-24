//! The project shown in the code column of a multi-project task, for the
//! rest of the window: the list comes from the sidebar, a new terminal
//! opens in the picked project's folder, and what is sent to the agent
//! about it says where it is.

use gpui::Context;

use super::Shell;
use crate::data::task_place::TaskPlace;
use crate::i18n::{Args, Translate};

impl Shell {
    /// The open task's projects into the column (it only redraws when they
    /// changed), and the terminal after the one shown.
    pub(super) fn sync_projects(&mut self, cx: &mut Context<Self>) {
        let projects = self
            .conversation
            .read(cx)
            .task_id()
            .and_then(|task| self.sidebar.read(cx).projects_of(task));
        self.code_column
            .update(cx, |column, cx| column.set_projects(projects, cx));
        self.sync_terminal_place(cx);
    }

    /// The terminal follows the open task, and in it the project shown: the
    /// tabs stay, a new one opens in that project.
    pub(super) fn sync_terminal_place(&mut self, cx: &mut Context<Self>) {
        let mut place = super::terminal::place_of(self.conversation.read(cx), cx);
        let column = self.code_column.read(cx);
        if let (Some(place), Some(project)) = (place.as_mut(), column.other_project()) {
            // The checkout's own branch, once read: it is born at the commit.
            let branch = column
                .status
                .as_ref()
                .and_then(|status| status.current_branch.clone())
                .unwrap_or_else(|| project.branch.clone());
            place.root_path = Some(project.root_path.clone());
            place.worktree_path = project.worktree_path.clone();
            place.project_label = project.name.clone();
            place.context.workspace_name = project.name.clone();
            place.context.branch = branch.clone();
            place.branch = Some(branch);
        }
        self.terminal
            .update(cx, |dock, cx| dock.set_place(place, cx));
    }

    /// A file of a checkout for the agent, whose conversation runs in the
    /// task's first project.
    pub(super) fn agent_path(&self, root: Option<&str>, path: &str, cx: &gpui::App) -> String {
        match root {
            Some(root) => self.code_column.read(cx).agent_path(root, path),
            None => path.to_string(),
        }
    }

    /// A request about the project shown, saying which one it is when it is
    /// not the conversation's own.
    pub(super) fn ask_in_project(&self, prompt: &str, cx: &gpui::App) -> String {
        let Some(project) = self.code_column.read(cx).other_project() else {
            return prompt.to_string();
        };
        let path = TaskPlace::of(project.checkout(), None).map(|place| place.root);
        let heading = cx.t_with(
            "codeColumn.projects.askIn",
            &Args::default()
                .with("name", project.name.clone())
                .with("path", path.unwrap_or_default()),
        );
        format!("{heading}\n\n{prompt}")
    }
}
