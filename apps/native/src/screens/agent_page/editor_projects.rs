//! "Projetos" of an agent: where it works — every project or the ones the
//! person picks (the sheet's menu, `editor_sheet`). Its call buttons in a
//! task and its triggers follow this.

use super::editor::AgentEditor;
use crate::data::tasks::Project;

/// One choice per project (a project can have several checkouts), labeled by
/// its first one's name, in the sidebar's order.
pub(crate) fn project_options(projects: &[Project]) -> Vec<(String, String)> {
    dcc_core::domain::project_names::project_names(
        projects
            .iter()
            .map(|project| (project.project_id.as_str(), project.display_name.as_str())),
    )
}

impl AgentEditor {
    /// Picks or drops `project`; none left is every project.
    pub(crate) fn toggle_project(&mut self, project: &str) {
        if let Some(index) = self.projects.iter().position(|id| id == project) {
            self.projects.remove(index);
        } else {
            self.projects.push(project.to_string());
        }
    }
}
