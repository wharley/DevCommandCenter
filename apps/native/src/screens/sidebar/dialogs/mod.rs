//! The sidebar's dialogs: delete a task, remove a project, clean up completed
//! tasks and edit a project. One open at a time; each file holds one dialog's
//! state, actions and drawing.

mod cleanup;
mod delete_conversation;
mod delete_task;
mod make_project;
mod project_edit;
mod remove_project;
mod terminal_lifecycle;

use gpui::{AnyElement, App, Context, SharedString, Window, div, prelude::*, px};

use super::Sidebar;
use crate::data::deletion::DeleteError;
use crate::data::loader;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::Icon;

pub use cleanup::CleanupDialog;
pub use delete_conversation::DeleteConversationDialog;
pub use delete_task::DeleteTaskDialog;
pub use make_project::MakeProjectDialog;
pub use project_edit::ProjectEditDialog;
pub use remove_project::RemoveProjectDialog;
pub use terminal_lifecycle::TerminalLifecycleDialog;

pub enum SidebarDialog {
    DeleteTask(DeleteTaskDialog),
    DeleteConversation(DeleteConversationDialog),
    MakeProject(MakeProjectDialog),
    RemoveProject(RemoveProjectDialog),
    Cleanup(CleanupDialog),
    EditProject(Box<ProjectEditDialog>),
    TerminalLifecycle(TerminalLifecycleDialog),
}

impl Sidebar {
    pub(super) fn close_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialog = None;
        cx.notify();
    }

    /// Re-reads the rail right away after a write.
    pub(crate) fn reload_now(&mut self, cx: &mut Context<Self>) {
        let db_path = loader::database_path();
        let untitled = cx.t("sidebar.newWorkspace").to_string();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { loader::load(&db_path, &untitled) })
                .await;
            let _ = this.update(cx, |sidebar, cx| match loaded {
                Ok(data) => sidebar.apply(data, cx),
                Err(error) => eprintln!("[dcc-native] sidebar data: {error:#}"),
            });
        })
        .detach();
    }
}

/// The toast for a refusal every deletion shares; `None` for the ones the
/// dialog handles itself.
pub(super) fn refusal_message(error: &DeleteError, cx: &App) -> Option<gpui::SharedString> {
    match error {
        DeleteError::DesktopOpen => Some(cx.t("native.desktopOpen")),
        DeleteError::MemoryPending => Some(cx.t("native.memoryPending")),
        DeleteError::UnappliedEdits(_) | DeleteError::Failed(_) => None,
    }
}

/// `rounded-lg border border-border/70 bg-muted/20 px-3 py-2.5 text-sm`: the
/// boxes the deletion dialogs put facts in.
pub(super) fn fact_box(cx: &App) -> gpui::Div {
    let colors = &cx.theme().colors;
    div()
        .min_w_0()
        .rounded(cx.theme().radius.lg)
        .border_1()
        .border_color(colors.border.opacity(0.7))
        .bg(colors.muted.opacity(0.2))
        .px(px(12.0))
        .py(px(10.0))
        .text_size(px(14.0))
        .line_height(px(20.0))
        .text_color(colors.muted_foreground)
}

/// `~/.dcc/conversas/…` instead of the whole home.
fn short_path(path: &str) -> String {
    let path = crate::data::machines::remote_path(path).unwrap_or_else(|| path.to_string());
    match path.find("/.dcc/conversas/") {
        Some(at) => format!("~{}", &path[at..]),
        None => path,
    }
}

/// A conversation's folder, on one line.
fn conversation_path(root_path: &str, cx: &App) -> gpui::Div {
    let theme = cx.theme();
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(8.0))
        .rounded(px(9.0))
        .bg(theme.colors.muted)
        .px(px(10.0))
        .py(px(8.0))
        .text_color(theme.colors.muted_foreground)
        .child(Icon::new("folder").size(14.0).stroke(1.8))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(theme.fonts.mono.clone())
                .text_size(px(12.0))
                .line_height(px(17.0))
                .child(SharedString::from(short_path(root_path))),
        )
}

pub(super) fn amber_box(cx: &App) -> gpui::Div {
    let amber = crate::theme::tailwind::AMBER_500;
    fact_box(cx)
        .border_color(amber.alpha(0.4))
        .bg(amber.alpha(0.1))
        .text_color(cx.theme().colors.foreground)
}

pub fn render(
    sidebar: &Sidebar,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> Option<AnyElement> {
    Some(match sidebar.dialog.as_ref()? {
        SidebarDialog::DeleteTask(dialog) => delete_task::render(sidebar, dialog, cx),
        SidebarDialog::DeleteConversation(dialog) => delete_conversation::render(dialog, cx),
        SidebarDialog::MakeProject(dialog) => make_project::render(dialog, window, cx),
        SidebarDialog::RemoveProject(dialog) => remove_project::render(dialog, cx),
        SidebarDialog::Cleanup(dialog) => cleanup::render(sidebar, dialog, window, cx),
        SidebarDialog::EditProject(dialog) => project_edit::render(sidebar, dialog, window, cx),
        SidebarDialog::TerminalLifecycle(dialog) => terminal_lifecycle::render(dialog, cx),
    })
}

#[cfg(test)]
mod tests {
    use super::short_path;

    #[test]
    fn the_folder_reads_from_the_home() {
        assert_eq!(
            short_path("/Users/ana/.dcc/conversas/2027-01-01-planilha-4f2a"),
            "~/.dcc/conversas/2027-01-01-planilha-4f2a"
        );
        assert_eq!(
            short_path("dcc-machine://m-1/root/.dcc/conversas/2027-01-01-x"),
            "~/.dcc/conversas/2027-01-01-x"
        );
        assert_eq!(short_path("/srv/outra"), "/srv/outra");
    }
}
