//! Opening "Editar" on the agent page, the editor on a blank agent for
//! "Novo agente" or on an agent proposed ("Editar antes"), and what the
//! page does once it saves.

use gpui::{AppContext, Context, Window};

use super::editor_place::{Computer, Kit, Ready};
use super::{AgentPage, agent_sheet, editor, editor_role, editor_sheet};
use dcc_core::domain::agent_guide::GUIDE_PRESET;
use dcc_core::domain::agent_proposal::AgentProposal;
use dcc_core::domain::provider::ProviderDescriptor;

use crate::data::agent_place::machine_of;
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

    /// "Novo agente": the editor on a blank agent of the person's, to live
    /// on the computer on screen unless another is picked.
    pub(crate) fn open_new_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_on(editor_role::blank_agent(), self.place.clone(), window, cx);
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
        // On the computer of who proposed it: its projects are named there.
        let machine = machine_of(&proposal.agent_id).map(str::to_string);
        self.edit_on(draft_record(&proposal), machine, window, cx);
        self.editing_proposal = Some(proposal);
    }

    /// The sheet on an agent of the team.
    pub(super) fn edit(&mut self, agent: AgentRecord, window: &mut Window, cx: &mut Context<Self>) {
        let machine = machine_of(&agent.id).map(str::to_string);
        self.edit_on(agent, machine, window, cx);
    }

    fn edit_on(
        &mut self,
        agent: AgentRecord,
        machine: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing_proposal = None;
        let new = agent.id.is_empty();
        let composer = self.composer.read(cx);
        let catalog = composer.catalog.as_deref().cloned().unwrap_or_default();
        // A task being written for a machine: that catalog is the machine's.
        let ours = composer.machine().is_none();
        let computers = self.computers(cx);
        // A machine that cannot take a new agent now leaves it to this one.
        let machine = machine.filter(|machine| {
            computers.iter().any(|computer| {
                computer.machine.as_ref() == Some(machine) && (!new || computer.ready == Ready::Yes)
            })
        });
        let start = |place: &Option<String>| {
            computers
                .iter()
                .find(|computer| computer.machine == *place)
                .cloned()
                .unwrap_or_default()
        };
        let mut agent = agent;
        let kit = match &machine {
            Some(id) => {
                // Its projects as its own computer names them.
                if let Some(team) = self.sidebar.read(cx).machine_team(id).filter(|_| !new) {
                    agent = team.own_record(&agent);
                }
                start(&machine).blank_kit(&catalog)
            }
            None => self.kit_here(&agent, start(&None), &catalog, ours, cx),
        };
        let teammates = kit
            .teammates
            .into_iter()
            .filter(|(id, ..)| *id != agent.id)
            .collect();
        // A new agent starts on the model the composer has now (a
        // machine's, on its Coordinator's), as its own.
        if new && agent.provider_id.is_none() {
            (agent.provider_id, agent.model) = (kit.picked.provider_id, kit.picked.model);
        }
        let here = (new && machine.is_some()).then(|| {
            self.kit_here(
                &editor_role::blank_agent(),
                start(&None),
                &catalog,
                ours,
                cx,
            )
        });
        let editor = cx.new(|cx| {
            let mut editor = editor::AgentEditor::new(agent, kit.catalog, window, cx)
                .with_computers(computers, here)
                .with_projects(kit.projects)
                .with_teammates(teammates)
                .with_skill_options(kit.skills)
                .with_project_folders(kit.folders);
            if new {
                editor.starts_on(machine, cx);
            }
            editor.home.read = kit.read;
            editor.read_home(cx);
            editor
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

    /// What the form picks from on this computer.
    fn kit_here(
        &self,
        agent: &AgentRecord,
        computer: Computer,
        catalog: &[ProviderDescriptor],
        ours: bool,
        cx: &Context<Self>,
    ) -> Kit {
        let projects = self.sidebar.read(cx).projects();
        // The skills of the projects it works in (every one when it works
        // in all of them), to pin.
        let roots: Vec<String> = projects
            .iter()
            .filter(|project| agent.works_in(&project.project_id))
            .map(|project| project.root_path.clone())
            .collect();
        let mut kit = computer.blank_kit(catalog);
        kit.read = ours;
        kit.accounts = crate::data::account_selection::known().unwrap_or_default();
        if cfg!(test) {
            return kit;
        }
        kit.skills = editor_sheet::skill_options(&roots);
        // "Novo agente" fills its folders from the template (`editor_paths`):
        // the scan of each project, read once here.
        for project in projects.iter().filter(|_| agent.id.is_empty()) {
            if !kit.folders.iter().any(|(id, _)| *id == project.project_id) {
                kit.folders.push((
                    project.project_id.clone(),
                    crate::data::team_arrival::scan_folders(std::path::Path::new(
                        &project.root_path,
                    )),
                ));
            }
        }
        kit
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
                let api = api.of_agent(&proposal.agent_id);
                let _ = api.dismiss_agent_proposal(&proposal);
                api.read_back();
            })
            .detach();
    }
}
