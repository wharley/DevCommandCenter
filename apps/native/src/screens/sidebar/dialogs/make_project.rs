//! "Transformar em projeto" (`docs/mockups/conversa-sem-projeto.html`,
//! screen 3, local): asks only the name. The folder and the conversation stay
//! as they are.

use gpui::{AnyElement, Context, Entity, Focusable, FontWeight, Subscription, Window};
use gpui::{div, prelude::*, px};

use super::{SidebarDialog, conversation_path};
use crate::data::desktop_api::{ApiError, DesktopApi};
use crate::data::machine_lists;
use crate::data::task_place::TaskPlace;
use crate::i18n::Translate;
use crate::project::{GlyphSize, ProjectGlyph};
use crate::screens::sidebar::{Sidebar, SidebarEvent};
use crate::theme::ActiveTheme;
use crate::ui::{
    Button, ButtonSize, ButtonVariant, Dialog, TextInput, TextInputEvent, Toaster, dialog_footer,
    dialog_header, spinner,
};
use dcc_core::domain::no_project::words_of_folder;
use dcc_infra::workspace_deletion::conversation::CONVERSATION_BUSY;

pub struct MakeProjectDialog {
    task_id: String,
    root_path: String,
    pub(in crate::screens::sidebar) name: Entity<TextInput>,
    busy: bool,
    _name_events: Subscription,
}

/// As its folder is called; its own title when the folder has only a day.
fn suggested_name(root_path: &str, title: &str) -> String {
    root_path
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .and_then(words_of_folder)
        .unwrap_or(title)
        .to_string()
}

impl Sidebar {
    pub(crate) fn open_make_project(
        &mut self,
        task_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self.state.task(task_id) else {
            return;
        };
        let (task_id, root_path) = (task.id.clone(), task.root_path.clone());
        let suggested = suggested_name(&root_path, &task.name);
        let placeholder = cx.t("noProject.projectName");
        let name = cx.new(|cx| {
            TextInput::new(window, cx)
                .with_max_len(80)
                .with_placeholder(placeholder)
        });
        name.update(cx, |input, cx| {
            input.set_text(suggested, cx);
            input.focus_and_select_all(window, cx);
        });
        let events =
            cx.subscribe_in(
                &name,
                window,
                |this, _, event: &TextInputEvent, _, cx| match event {
                    TextInputEvent::Submitted => this.confirm_make_project(cx),
                    TextInputEvent::Changed => cx.notify(),
                    TextInputEvent::Cancelled | TextInputEvent::Blurred => {}
                },
            );
        self.dialog = Some(SidebarDialog::MakeProject(MakeProjectDialog {
            task_id,
            root_path,
            name,
            busy: false,
            _name_events: events,
        }));
        cx.notify();
    }

    fn make_project_dialog(&mut self) -> Option<&mut MakeProjectDialog> {
        match self.dialog.as_mut()? {
            SidebarDialog::MakeProject(dialog) => Some(dialog),
            _ => None,
        }
    }

    pub(in crate::screens::sidebar) fn confirm_make_project(&mut self, cx: &mut Context<Self>) {
        let Some(SidebarDialog::MakeProject(dialog)) = self.dialog.as_mut() else {
            return;
        };
        let name = dialog.name.read(cx).text().trim().to_string();
        if dialog.busy || name.is_empty() {
            return;
        }
        dialog.busy = true;
        let id = dialog.task_id.clone();
        let machine = TaskPlace::machine_of(&dialog.root_path);
        let api = self.terminal_api.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (asked, on) = (id.clone(), machine.clone());
            let result = cx
                .background_executor()
                .spawn(async move {
                    let api: DesktopApi = match api {
                        Some(api) => api,
                        None => TaskPlace::api_of_task(&asked)?,
                    };
                    api.make_conversation_a_project(&asked, &name)?;
                    // This computer's copy of the machine's list, before the
                    // sidebar reads it.
                    if let Some(machine) = on {
                        machine_lists::read_now(&machine);
                    }
                    Ok(())
                })
                .await;
            let _ = this.update(cx, |sidebar, cx| {
                sidebar.finish_make_project(id, machine, result, cx)
            });
        })
        .detach();
    }

    fn finish_make_project(
        &mut self,
        task_id: String,
        machine: Option<String>,
        result: Result<(), ApiError>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                if self.make_project_dialog().is_some() {
                    self.dialog = None;
                }
                cx.emit(SidebarEvent::ConversationBecameProject { task_id, machine });
                self.reload_now(cx);
            }
            Err(error) => {
                if let Some(dialog) = self.make_project_dialog() {
                    dialog.busy = false;
                }
                let message = match &error {
                    ApiError::Refused { code, .. } if code == CONVERSATION_BUSY => {
                        cx.t("noProject.projectBusy")
                    }
                    _ => {
                        eprintln!("[dcc-native] conversation into project: {error}");
                        cx.t("noProject.projectFailed")
                    }
                };
                Toaster::error(message, cx);
            }
        }
        cx.notify();
    }
}

fn name_field(
    dialog: &MakeProjectDialog,
    window: &Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let focused = dialog.name.focus_handle(cx).is_focused(window);
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(12.0))
                .line_height(px(17.0))
                .font_weight(FontWeight::MEDIUM)
                .child(cx.t("noProject.projectName")),
        )
        .child(
            div()
                .debug_selector(|| "make-project-name".into())
                .flex()
                .items_center()
                .gap(px(8.0))
                .h(px(34.0))
                .px(px(10.0))
                .rounded(px(9.0))
                .border_1()
                .border_color(if focused { colors.ring } else { colors.input })
                .text_size(px(13.0))
                // The animal it has on the lists from then on.
                .child(
                    ProjectGlyph::new(None, None, Some(&dialog.root_path)).size(GlyphSize::Small),
                )
                .child(div().flex_1().min_w_0().child(dialog.name.clone())),
        )
        .into_any_element()
}

pub fn render(
    dialog: &MakeProjectDialog,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let busy = dialog.busy;
    let unnamed = dialog.name.read(cx).text().trim().is_empty();
    let muted = cx.theme().colors.muted_foreground;
    let footer = dialog_footer(
        [
            Button::new("make-project-cancel")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Default)
                .disabled(busy)
                .child(cx.t("sidebar.cancel"))
                .on_click(cx.listener(|sidebar, _, _, cx| sidebar.close_dialog(cx)))
                .into_any_element(),
            Button::new("make-project-confirm")
                .size(ButtonSize::Default)
                .disabled(busy || unnamed)
                .when(busy, |button| {
                    button.child(spinner("make-project-busy", 14.0))
                })
                .child(cx.t(if busy {
                    "noProject.projectMaking"
                } else {
                    "noProject.projectConfirm"
                }))
                .on_click(cx.listener(|sidebar, _, _, cx| sidebar.confirm_make_project(cx)))
                .into_any_element(),
        ],
        cx,
    );
    let field = name_field(dialog, window, cx);
    let path = conversation_path(&dialog.root_path, cx);
    let close = cx.entity().downgrade();
    Dialog::new("make-project-dialog", move |_: &mut Window, cx| {
        let _ = close.update(cx, |sidebar, cx| {
            // Halfway there is nothing to cancel any more.
            if sidebar
                .make_project_dialog()
                .is_some_and(|dialog| !dialog.busy)
            {
                sidebar.close_dialog(cx)
            }
        });
    })
    .max_width(440.0)
    .initial_focus(dialog.name.focus_handle(cx))
    .close_button(!busy)
    .child(dialog_header(
        cx.t("noProject.projectTitle"),
        Some(cx.t("noProject.projectDescription")),
        cx,
    ))
    .child(field)
    .child(
        div().flex().flex_col().gap(px(8.0)).child(path).child(
            div()
                .text_size(px(12.0))
                .line_height(px(17.0))
                .text_color(muted)
                .child(cx.t("noProject.projectFolder")),
        ),
    )
    .child(footer)
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::suggested_name;

    #[test]
    fn the_name_comes_from_the_folder_or_the_title() {
        let name = |folder: &str| {
            suggested_name(&format!("/Users/ana/.dcc/conversas/{folder}"), "Clientes")
        };
        assert_eq!(name("2027-01-01-planilha-vps-4f2a9c1e"), "planilha-vps");
        assert_eq!(name("2027-01-01-4f2a9c1e"), "Clientes");
    }
}
