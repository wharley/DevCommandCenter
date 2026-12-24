//! "Remover projeto": drops a project and its tasks from DCC; the folder on
//! disk stays, unless DCC cloned it for a consultation ("Só consultar").

use gpui::{AnyElement, App, Context, SharedString, Window, div, prelude::*, px};

use super::{SidebarDialog, refusal_message};
use crate::data::deletion::DeleteError;
use crate::data::project_removal::{self, RemoveError};
use crate::data::task_place::TaskPlace;
use crate::data::tasks::Project;
use crate::data::{loader, machine_places};
use crate::i18n::{Args, Translate};
use crate::screens::sidebar::{Sidebar, SidebarEvent};
use crate::theme::ActiveTheme;
use crate::ui::{
    Button, ButtonSize, ButtonVariant, Dialog, Toaster, dialog_footer, dialog_header, spinner,
};

pub struct RemoveProjectDialog {
    /// The machine that has it; none for this Mac.
    machine: Option<String>,
    repository_id: String,
    label: String,
    root_path: String,
    task_count: usize,
    busy: bool,
}

impl Sidebar {
    /// `openProjectRemovalDialog`: the project and how many tasks go with it.
    pub(crate) fn open_remove_project(
        &mut self,
        project: &Project,
        machine: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let root = project.root_path.trim();
        // A machine's tasks keep their folder marked with it.
        let key = TaskPlace {
            machine: machine.clone(),
            root: root.to_string(),
            task: None,
        }
        .path_here();
        let task_count = self
            .state
            .data
            .tasks
            .iter()
            .filter(|task| task.project_key() == key)
            .count();
        self.dialog = Some(SidebarDialog::RemoveProject(RemoveProjectDialog {
            machine,
            repository_id: project.id.clone(),
            label: project.display_name.clone(),
            root_path: root.to_string(),
            task_count,
            busy: false,
        }));
        cx.notify();
    }

    /// The machine, the project and how many tasks go with it.
    #[cfg(test)]
    pub(crate) fn removing_project(&self) -> Option<(Option<&str>, &str, usize)> {
        match self.dialog.as_ref()? {
            SidebarDialog::RemoveProject(dialog) => Some((
                dialog.machine.as_deref(),
                dialog.repository_id.as_str(),
                dialog.task_count,
            )),
            _ => None,
        }
    }

    fn remove_project_dialog(&mut self) -> Option<&mut RemoveProjectDialog> {
        match self.dialog.as_mut()? {
            SidebarDialog::RemoveProject(dialog) => Some(dialog),
            _ => None,
        }
    }

    fn confirm_remove_project(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.remove_project_dialog() else {
            return;
        };
        if dialog.busy {
            return;
        }
        dialog.busy = true;
        let repository_id = dialog.repository_id.clone();
        let machine = dialog.machine.clone();
        cx.notify();
        let db_path = loader::database_path();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    project_removal::remove_project(&db_path, machine.as_deref(), &repository_id)
                })
                .await;
            let _ = this.update(cx, |sidebar, cx| sidebar.finish_remove_project(result, cx));
        })
        .detach();
    }

    fn finish_remove_project(&mut self, result: Result<(), RemoveError>, cx: &mut Context<Self>) {
        match result {
            Ok(()) => {
                if let Some(dialog) = self.remove_project_dialog() {
                    let event = SidebarEvent::ProjectRemoved {
                        machine: dialog.machine.clone(),
                        repository_id: dialog.repository_id.clone(),
                    };
                    cx.emit(event);
                }
                self.dialog = None;
                self.reload_now(cx);
            }
            Err(error) => {
                if let Some(dialog) = self.remove_project_dialog() {
                    dialog.busy = false;
                }
                Toaster::error(why(&error, cx), cx);
            }
        }
        cx.notify();
    }
}

/// What the person reads when a project was not removed.
fn why(error: &RemoveError, cx: &App) -> SharedString {
    match error {
        RemoveError::Busy => cx.t("sidebar.removeProjectBusy"),
        RemoveError::InOtherTasks(names) => cx.t_with(
            "sidebar.removeProjectInOtherTasks",
            &Args::default().with("tasks", names.join(", ")),
        ),
        RemoveError::MachineAway => cx.t("sidebar.removeProjectMachineAway"),
        RemoveError::MachineLost => cx.t("sidebar.removeProjectMachineLost"),
        RemoveError::MachineOld => cx.t("sidebar.removeProjectMachineOld"),
        RemoveError::Delete(error) => refusal_message(error, cx).unwrap_or_else(|| match error {
            DeleteError::UnappliedEdits(_) => cx.t("sidebar.deleteWorkspaceUnappliedEditsBlocked"),
            DeleteError::Failed(message) if message.contains("Undo recovery is still active") => {
                cx.t("sidebar.deleteWorkspaceUndoRecoveryActive")
            }
            DeleteError::Failed(message) if message.starts_with("memory export must") => {
                cx.t("sidebar.removeProjectMemory")
            }
            DeleteError::Failed(message) if !message.is_empty() => message.clone().into(),
            _ => cx.t("sidebar.removeProjectError"),
        }),
    }
}

/// Whether DCC cloned the folder for a consultation, here or on a machine
/// (whose home is what comes before `.dcc`).
fn is_consult(dialog: &RemoveProjectDialog) -> bool {
    let root = std::path::Path::new(&dialog.root_path);
    let home = match dialog.machine {
        Some(_) => root
            .ancestors()
            .find(|path| path.ends_with(".dcc"))
            .and_then(|path| path.parent())
            .map(std::path::Path::to_path_buf),
        None => dirs::home_dir(),
    };
    home.is_some_and(|home| dcc_core::domain::consult::is_consult_root(&home, root))
}

pub fn render(dialog: &RemoveProjectDialog, cx: &mut Context<Sidebar>) -> AnyElement {
    let busy = dialog.busy;
    let colors = cx.theme().colors.clone();
    let radius = cx.theme().radius;
    let mono = cx.theme().fonts.mono.clone();
    let machine = dialog
        .machine
        .as_deref()
        .map(|id| machine_places::of_machine(id).name);
    let header = dialog_header(
        cx.t_with(
            "sidebar.removeProjectTitle",
            &Args::default().with("label", dialog.label.as_str()),
        ),
        Some(match &machine {
            Some(machine) => cx.t_with(
                "sidebar.removeProjectDescriptionMachine",
                &Args::count(dialog.task_count as i64).with("machine", machine.as_str()),
            ),
            None => cx.t_with(
                "sidebar.removeProjectDescription",
                &Args::count(dialog.task_count as i64),
            ),
        }),
        cx,
    );
    let path = (!dialog.root_path.is_empty()).then(|| {
        div()
            .rounded(radius.lg)
            .border_1()
            .border_color(colors.border.opacity(0.7))
            .bg(colors.muted.opacity(0.3))
            .px(px(12.0))
            .py(px(8.0))
            .text_size(px(12.0))
            .line_height(px(16.0))
            .text_color(colors.muted_foreground)
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(colors.foreground)
                            .child(cx.t("sidebar.removeProjectPathLabel")),
                    )
                    // `break-all`: a long path wraps inside the box.
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(mono)
                            .child(SharedString::from(dialog.root_path.clone())),
                    ),
            )
    });
    let consult = is_consult(dialog);
    let warning = div()
        .text_size(px(12.0))
        .line_height(px(20.0))
        .text_color(colors.muted_foreground)
        .child(match &machine {
            Some(machine) => cx.t_with(
                "sidebar.removeProjectWarningMachine",
                &Args::default().with("machine", machine.as_str()),
            ),
            None => cx.t("sidebar.removeProjectWarning"),
        })
        .when(consult, |warning| {
            warning.child(
                div()
                    .mt(px(6.0))
                    .text_color(colors.foreground)
                    .child(cx.t("sidebar.removeProjectConsult")),
            )
        });
    let footer = dialog_footer(
        [
            Button::new("remove-project-cancel")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Default)
                .disabled(busy)
                .child(cx.t("sidebar.cancel"))
                .on_click(cx.listener(|this, _, _, cx| this.close_dialog(cx)))
                .into_any_element(),
            Button::new("remove-project-confirm")
                .variant(ButtonVariant::Destructive)
                .size(ButtonSize::Default)
                .disabled(busy)
                .when(busy, |button| {
                    button.child(spinner("remove-project-busy", 14.0))
                })
                .child(if busy {
                    cx.t("sidebar.removeProjectConfirming")
                } else {
                    cx.t("sidebar.removeProjectConfirm")
                })
                .on_click(cx.listener(|this, _, _, cx| this.confirm_remove_project(cx)))
                .into_any_element(),
        ],
        cx,
    );
    let close = cx.entity().downgrade();
    Dialog::new("remove-project-dialog", move |_: &mut Window, cx| {
        let _ = close.update(cx, |sidebar, cx| sidebar.close_dialog(cx));
    })
    .close_button(!busy)
    .child(header)
    .children(path)
    .child(warning)
    .child(footer)
    .into_any_element()
}
