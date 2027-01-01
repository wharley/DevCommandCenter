//! "Apagar esta conversa?" (`docs/mockups/conversa-sem-projeto.html`, screen
//! 5, local): the files it made stay in its folder unless the person ticks
//! that they go too.

use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*, px};

use super::{SidebarDialog, refusal_message};
use crate::data::conversations::Folder;
use crate::data::deletion::{self, DeleteError, DeleteTask};
use crate::data::loader;
use crate::data::task_place::TaskPlace;
use crate::i18n::{Args, Translate};
use crate::screens::sidebar::{Sidebar, SidebarEvent};
use crate::theme::ActiveTheme;
use crate::ui::{
    Button, ButtonSize, ButtonVariant, Checkbox, Dialog, Icon, Toaster, dialog_footer,
    dialog_header, spinner,
};
use dcc_infra::workspace_deletion::conversation::CONVERSATION_BUSY;

/// What its folder holds.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Files {
    Reading,
    Read(Folder),
    /// Nobody answered: nothing of the folder is offered to go.
    Unread,
}

pub struct DeleteConversationDialog {
    task_id: String,
    files: Files,
    delete_files: bool,
    busy: bool,
}

impl DeleteConversationDialog {
    /// The files to speak of; none for an empty folder.
    fn kept(&self) -> Option<&Folder> {
        match &self.files {
            Files::Read(folder) if folder.files > 0 => Some(folder),
            _ => None,
        }
    }

    /// Only what the dialog listed and the person ticked.
    pub(in crate::screens::sidebar) fn takes_files(&self) -> bool {
        self.delete_files && self.kept().is_some()
    }
}

impl Sidebar {
    pub(in crate::screens::sidebar) fn open_delete_conversation(
        &mut self,
        task_id: &str,
        cx: &mut Context<Self>,
    ) {
        if self.state.task(task_id).is_none() {
            return;
        }
        self.dialog = Some(SidebarDialog::DeleteConversation(
            DeleteConversationDialog {
                task_id: task_id.to_string(),
                files: Files::Reading,
                delete_files: false,
                busy: false,
            },
        ));
        cx.notify();
        let id = task_id.to_string();
        let api = self.terminal_api.clone();
        cx.spawn(async move |this, cx| {
            let asked = id.clone();
            let read = cx
                .background_executor()
                .spawn(async move {
                    api.or_else(|| TaskPlace::api_of_task(&asked).ok())?
                        .conversation_folder(&asked)
                        .ok()
                })
                .await;
            let _ = this.update(cx, |sidebar, cx| {
                let files = read.map_or(Files::Unread, Files::Read);
                sidebar.conversation_files_read(&id, files, cx)
            });
        })
        .detach();
    }

    fn conversation_files_read(&mut self, task_id: &str, files: Files, cx: &mut Context<Self>) {
        if let Some(dialog) = self.delete_conversation_dialog()
            && dialog.task_id == task_id
        {
            dialog.files = files;
            cx.notify();
        }
    }

    fn delete_conversation_dialog(&mut self) -> Option<&mut DeleteConversationDialog> {
        match self.dialog.as_mut()? {
            SidebarDialog::DeleteConversation(dialog) => Some(dialog),
            _ => None,
        }
    }

    fn confirm_delete_conversation(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.delete_conversation_dialog() else {
            return;
        };
        if dialog.busy || dialog.files == Files::Reading {
            return;
        }
        dialog.busy = true;
        let request = DeleteTask {
            task_id: dialog.task_id.clone(),
            delete_files: dialog.takes_files(),
            ..DeleteTask::default()
        };
        let terminals = self.terminal_api.clone();
        cx.notify();
        let db_path = loader::database_path();
        cx.spawn(async move |this, cx| {
            let id = request.task_id.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let deleted = deletion::delete_task(&db_path, &request);
                    // Programs left in its terminals have no conversation.
                    if deleted.is_ok()
                        && let Some(api) =
                            terminals.or_else(|| TaskPlace::api_of_task(&request.task_id).ok())
                        && let Err(error) = api.end_task_terminals(&[request.task_id.clone()])
                    {
                        eprintln!("[dcc-native] ending the conversation's terminals: {error}");
                    }
                    deleted
                })
                .await;
            let _ = this.update(cx, |sidebar, cx| {
                sidebar.finish_delete_conversation(id, result, cx)
            });
        })
        .detach();
    }

    fn finish_delete_conversation(
        &mut self,
        task_id: String,
        result: Result<(), DeleteError>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                self.dialog = None;
                self.state.forget(&task_id);
                cx.emit(SidebarEvent::ConversationDeleted(task_id));
                self.reload_now(cx);
            }
            Err(error) => {
                if let Some(dialog) = self.delete_conversation_dialog() {
                    dialog.busy = false;
                }
                let message = match (refusal_message(&error, cx), &error) {
                    (Some(message), _) => message,
                    (_, DeleteError::Failed(text)) if text.contains(CONVERSATION_BUSY) => {
                        cx.t("noProject.deleteBusy")
                    }
                    (_, DeleteError::Failed(text)) if !text.is_empty() => text.clone().into(),
                    _ => cx.t("noProject.deleteFailed"),
                };
                Toaster::error(message, cx);
            }
        }
        cx.notify();
    }
}

/// `~/.dcc/conversas/…` instead of the whole home.
fn short_path(path: &str) -> String {
    let path = crate::data::machines::remote_path(path).unwrap_or_else(|| path.to_string());
    match path.find("/.dcc/conversas/") {
        Some(at) => format!("~{}", &path[at..]),
        None => path,
    }
}

fn files_block(
    dialog: &DeleteConversationDialog,
    folder: &Folder,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let theme = cx.theme();
    let colors = theme.colors.clone();
    let mono = theme.fonts.mono.clone();
    let (checked, busy) = (dialog.delete_files, dialog.busy);
    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .debug_selector(|| "delete-conversation-path".into())
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(8.0))
                .rounded(px(9.0))
                .bg(colors.muted)
                .px(px(10.0))
                .py(px(8.0))
                .text_color(colors.muted_foreground)
                .child(Icon::new("folder").size(14.0).stroke(1.8))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(mono)
                        .text_size(px(12.0))
                        .line_height(px(17.0))
                        .child(SharedString::from(short_path(&folder.root_path))),
                ),
        )
        .child(
            div()
                .id("delete-conversation-files")
                .debug_selector(|| "delete-conversation-files".into())
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(13.0))
                .line_height(px(19.0))
                .when(!busy, |row| {
                    row.cursor_pointer()
                        .on_click(cx.listener(move |sidebar, _, _, cx| {
                            if let Some(dialog) = sidebar.delete_conversation_dialog() {
                                dialog.delete_files = !checked;
                                cx.notify();
                            }
                        }))
                })
                .child(Checkbox::new("delete-conversation-files-box", checked).disabled(busy))
                .child(cx.t_with("noProject.deleteFiles", &Args::count(folder.files as i64))),
        )
        .into_any_element()
}

pub fn render(dialog: &DeleteConversationDialog, cx: &mut Context<Sidebar>) -> AnyElement {
    let busy = dialog.busy;
    let reading = dialog.files == Files::Reading;
    let description = match (&dialog.files, dialog.kept()) {
        (_, Some(folder)) if !dialog.delete_files => {
            cx.t_with("noProject.deleteKeeps", &Args::count(folder.files as i64))
        }
        (Files::Unread, _) => format!(
            "{} {}",
            cx.t("noProject.deleteDescription"),
            cx.t("noProject.folderUnread")
        )
        .into(),
        _ => cx.t("noProject.deleteDescription"),
    };
    let files = dialog
        .kept()
        .cloned()
        .map(|folder| files_block(dialog, &folder, cx));
    let footer = dialog_footer(
        [
            Button::new("delete-conversation-cancel")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Default)
                .disabled(busy)
                .child(cx.t("sidebar.cancel"))
                .on_click(cx.listener(|sidebar, _, _, cx| sidebar.close_dialog(cx)))
                .into_any_element(),
            Button::new("delete-conversation-confirm")
                .variant(ButtonVariant::Destructive)
                .size(ButtonSize::Default)
                .disabled(busy || reading)
                .when(busy || reading, |button| {
                    button.child(spinner("delete-conversation-busy", 14.0))
                })
                .child(cx.t(if busy {
                    "noProject.deleting"
                } else {
                    "noProject.delete"
                }))
                .on_click(cx.listener(|sidebar, _, _, cx| sidebar.confirm_delete_conversation(cx)))
                .into_any_element(),
        ],
        cx,
    );
    let close = cx.entity().downgrade();
    Dialog::new("delete-conversation-dialog", move |_: &mut Window, cx| {
        let _ = close.update(cx, |sidebar, cx| sidebar.close_dialog(cx));
    })
    .max_width(440.0)
    .close_button(!busy)
    .child(dialog_header(
        cx.t("noProject.deleteTitle"),
        Some(description),
        cx,
    ))
    .children(files)
    .child(footer)
    .into_any_element()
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
