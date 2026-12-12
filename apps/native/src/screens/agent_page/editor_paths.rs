//! "Pastas" on "Novo agente": a template picked (Frontend, Backend, Mobile,
//! CI) fills them with what the scan of its projects finds for that kind
//! (`agent_suggestions::template_paths`), as the suggestion card does — a
//! specialist starts with its part of the code. What the person types stays
//! theirs: the fill only replaces an empty field or its own last fill.

use dcc_core::domain::agent_suggestions::{ProjectFolders, template_paths};
use gpui::{AnyElement, Context, div, prelude::*, px};

use super::editor::{AgentEditor, boxed, field};
use crate::i18n::Translate;

impl AgentEditor {
    /// The scan of each project the person can pick, by project id.
    pub(crate) fn with_project_folders(mut self, folders: Vec<(String, ProjectFolders)>) -> Self {
        self.project_folders = folders;
        self
    }

    /// The scans of the projects picked; none picked is every project.
    fn picked_folders(&self) -> Vec<ProjectFolders> {
        self.project_folders
            .iter()
            .filter(|(id, _)| self.projects.is_empty() || self.projects.contains(id))
            .map(|(_, folders)| folders.clone())
            .collect()
    }

    /// The paths `template` finds in the projects picked.
    pub(crate) fn paths_for(&self, template: &str) -> Vec<String> {
        template_paths(template, &self.picked_folders())
    }

    /// Fills "Pastas" for the template picked, unless the person wrote them.
    pub(crate) fn fill_paths(&mut self, cx: &mut Context<Self>) {
        if !self.is_new() {
            return;
        }
        let paths = self
            .template
            .map(|template| self.paths_for(template).join(", "))
            .unwrap_or_default();
        let typed = self.paths.read(cx).text().trim().to_string();
        if !typed.is_empty() && typed != self.paths_filled {
            return;
        }
        self.paths_filled = paths.clone();
        self.paths.update(cx, |input, cx| input.set_text(paths, cx));
    }

    /// The field on "Onde trabalha?".
    pub(super) fn paths_field(&self, cx: &mut Context<Self>) -> AnyElement {
        field(
            cx.t("agents.sheet.paths"),
            Some(cx.t("agents.newAgent.pathsHint")),
            boxed(
                div()
                    .debug_selector(|| "agent-editor-paths-input".into())
                    .flex_1()
                    .min_w_0()
                    .font_family("Geist Mono")
                    .text_size(px(12.0))
                    .child(self.paths.clone())
                    .into_any_element(),
                cx,
            )
            .debug_selector(|| "agent-editor-paths".into())
            .h(px(32.0))
            .flex()
            .items_center()
            .into_any_element(),
            cx,
        )
    }
}
