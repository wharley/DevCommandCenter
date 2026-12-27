//! Opening "Editar" on the agent page, the editor on a blank agent for
//! "Novo agente" or on an agent proposed ("Editar antes"), and what the
//! page does once it saves.

use gpui::{AppContext, Context, Window};

use super::{
    AgentPage, agent_sheet, editor, editor_chain, editor_projects, editor_role, editor_sheet,
};
use dcc_core::domain::agent_guide::GUIDE_PRESET;
use dcc_core::domain::agent_proposal::AgentProposal;

use crate::data::agent_proposals::draft_record;
use crate::data::agents::AgentRecord;

impl AgentPage {
    /// The sidebar reads DCC's database again (tests feed it themselves).
    fn reload_agents(&mut self, cx: &mut Context<Self>) {
        if !cfg!(test) {
            self.sidebar
                .update(cx, |sidebar, cx| sidebar.reload_now(cx));
        }
    }

    /// "Novo agente": the editor on a blank agent of the person's.
    pub(crate) fn open_new_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // It is made on this computer.
        self.set_place(None, cx);
        self.edit(editor_role::blank_agent(), window, cx);
    }

    /// "Editar antes" on an agent proposed: the editor filled with it; once
    /// created, the proposal is answered.
    pub(crate) fn edit_proposal(
        &mut self,
        proposal: AgentProposal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.room_open = false;
        self.edit(draft_record(&proposal), window, cx);
        self.editing_proposal = Some(proposal);
    }

    pub(super) fn edit(&mut self, agent: AgentRecord, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_proposal = None;
        let catalog = self
            .composer
            .read(cx)
            .catalog
            .as_deref()
            .cloned()
            .unwrap_or_default();
        let options = editor_projects::project_options(self.sidebar.read(cx).projects());
        // The skills of the projects it works in (every one when it works
        // in all of them), to pin.
        let roots: Vec<String> = self
            .sidebar
            .read(cx)
            .projects()
            .iter()
            .filter(|project| agent.works_in(&project.project_id))
            .map(|project| project.root_path.clone())
            .collect();
        let skills = if cfg!(test) {
            Vec::new()
        } else {
            editor_sheet::skill_options(&roots)
        };
        // "Novo agente" fills its folders from the template (`editor_paths`):
        // the scan of each project, read once here.
        let folders = if cfg!(test) || !agent.id.is_empty() {
            Vec::new()
        } else {
            let mut seen: Vec<(String, dcc_core::domain::agent_suggestions::ProjectFolders)> =
                Vec::new();
            for project in self.sidebar.read(cx).projects() {
                if !seen.iter().any(|(id, _)| *id == project.project_id) {
                    seen.push((
                        project.project_id.clone(),
                        crate::data::team_arrival::scan_folders(std::path::Path::new(
                            &project.root_path,
                        )),
                    ));
                }
            }
            seen
        };
        let teammates = editor_chain::callable(self.team(cx), &agent.id);
        // A new agent starts on the model the composer has now, as its own.
        let mut agent = agent;
        if agent.id.is_empty() && agent.provider_id.is_none() {
            let session = &self.composer.read(cx).session;
            agent.provider_id = session.provider_id.clone();
            agent.model = session.model.clone();
        }
        let editor = cx.new(|cx| {
            editor::AgentEditor::new(agent, catalog, window, cx)
                .with_projects(options)
                .with_teammates(teammates)
                .with_skill_options(skills)
                .with_project_folders(folders)
        });
        let events = cx.subscribe(&editor, |page, _, event, cx| match event {
            editor::EditorEvent::Closed => {
                page.editor = None;
                page.editing_proposal = None;
                page.sheet_view = agent_sheet::SheetView::Form;
                cx.notify();
            }
            editor::EditorEvent::More(view) => page.set_sheet_view(*view, cx),
            // The sidebar reads the agents again right away.
            editor::EditorEvent::Saved => page.reload_agents(cx),
            // Off the team: the Coordinator's page, who is always there.
            editor::EditorEvent::Deleted => {
                page.reload_agents(cx);
                if let Some(id) = page.coordinator_id(cx) {
                    page.show(id, cx);
                }
            }
            // The new agent's page, once the sidebar has read it.
            editor::EditorEvent::Created(id) => {
                let id = id.clone();
                page.answer_edited_proposal(cx);
                page.reload_agents(cx);
                page.show(id, cx);
            }
        });
        self.editor = Some((editor, events));
        cx.notify();
    }

    /// The Coordinator's id: the page "Excluir agente" falls back on.
    fn coordinator_id(&self, cx: &Context<Self>) -> Option<String> {
        self.team(cx)
            .iter()
            .find(|agent| agent.preset.as_deref() == Some(GUIDE_PRESET))
            .map(|agent| agent.id.clone())
    }

    /// The proposal just created from the editor leaves the room.
    fn answer_edited_proposal(&mut self, cx: &mut Context<Self>) {
        let (Some(proposal), Some(api)) = (self.editing_proposal.take(), self.api.clone()) else {
            return;
        };
        cx.background_executor()
            .spawn(async move {
                let _ = api.dismiss_agent_proposal(&proposal);
            })
            .detach();
    }
}
