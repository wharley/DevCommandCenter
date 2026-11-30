//! "Só consultar" in "Clonar" (`dcc_core::domain::consult`): a repository
//! that is not on this computer, cloned only to be read and asked about.
//! The folder and the project come from the URL, the task works in the
//! folder itself, and deleting the task removes the project and the folder.

use std::path::PathBuf;

use dcc_core::application::CreateWorkspaceFromUrlInput;
use dcc_core::application::linked_task::infer_project_id_from_workspace_root;
use dcc_core::domain::consult::consult_root;
use dcc_core::domain::project::ProjectId;
use gpui::{AnyElement, App, Context, FontWeight, div, prelude::*, px};

use super::OpenProjectDialog;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::Checkbox;

impl OpenProjectDialog {
    /// Where the repository in the URL field would be cloned.
    pub(crate) fn consult_target(&self, cx: &App) -> Option<PathBuf> {
        let url = self.repository_url.read(cx).text().trim().to_string();
        consult_root(&dirs::home_dir()?, &url)
    }

    pub(super) fn consult_input(&self, cx: &App) -> Option<CreateWorkspaceFromUrlInput> {
        let root = self.consult_target(cx)?.to_string_lossy().to_string();
        let name = self.name.read(cx).text().trim().to_string();
        Some(CreateWorkspaceFromUrlInput {
            project_id: ProjectId(infer_project_id_from_workspace_root(&root)),
            repository_url: self.repository_url.read(cx).text().trim().to_string(),
            workspace_root: root,
            base_branch: self.clone_base.read(cx).text().trim().to_string(),
            name: (!name.is_empty()).then_some(name),
            consult: true,
        })
    }

    fn toggle_consult(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            self.consult = !self.consult;
            cx.notify();
        }
    }
}

/// The checkbox under the URL and, checked, where the copy goes.
pub(super) fn consult_toggle(
    dialog: &OpenProjectDialog,
    cx: &mut Context<OpenProjectDialog>,
) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let (busy, on) = (dialog.busy, dialog.consult);
    let entity = cx.entity().downgrade();
    let detail = if !on {
        cx.t("workspaceDialog.consultOff")
    } else {
        match dialog.consult_target(cx) {
            Some(path) => cx.t_with(
                "workspaceDialog.consultOn",
                &Args::default().with("path", tilde(&path).as_str()),
            ),
            None => cx.t("workspaceDialog.consultNeedsUrl"),
        }
    };
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .id("open-project-consult")
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(11.5))
                .when(!busy, |row| {
                    row.cursor_pointer()
                        .on_click(cx.listener(|dialog, _, _, cx| dialog.toggle_consult(cx)))
                })
                .child(
                    Checkbox::new("open-project-consult-box", on)
                        .side(14.0)
                        .disabled(busy)
                        .on_toggle(move |_, _, cx| {
                            let _ = entity.update(cx, |dialog, cx| dialog.toggle_consult(cx));
                        }),
                )
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(cx.t("workspaceDialog.consultOnly")),
                ),
        )
        .child(
            div()
                .pl(px(22.0))
                .text_size(px(10.5))
                .line_height(px(15.0))
                .text_color(colors.muted_foreground)
                .child(detail),
        )
        .into_any_element()
}

/// `~/.dcc/consultas/acme/api` instead of the whole home path.
fn tilde(path: &std::path::Path) -> String {
    match dirs::home_dir().and_then(|home| path.strip_prefix(home).ok().map(PathBuf::from)) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}
