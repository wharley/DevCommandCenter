//! Whose team the page and its rooms show. An agent lives on one computer:
//! the page shows one computer at a time, each with a room of its own (its
//! conversations, its drafts, its messages on their way), kept while another
//! one is on screen. Opening an agent goes to its computer.

use gpui::{App, Context};

use super::AgentPage;
use super::room::TeamRoom;
use super::team_foot::TeamOnScreen;
use crate::data::agent_place::machine_of;
use crate::data::agents::AgentRecord;
use crate::data::desktop_api::DesktopApi;
use crate::data::machine_lists::Reach;
use crate::data::machine_team::MachineTeam;

impl AgentPage {
    /// The team of the computer on screen.
    pub(crate) fn team<'a>(&self, cx: &'a App) -> &'a [AgentRecord] {
        self.sidebar.read(cx).team(self.place.as_deref())
    }

    /// The computer on screen's DCC: its conversations stop there.
    pub(super) fn place_api(&self) -> Option<DesktopApi> {
        let api = self.api.clone()?;
        Some(match self.place.as_deref() {
            Some(machine) => api.on_machine(machine),
            None => api,
        })
    }

    /// The machine on screen; none for this computer.
    pub(super) fn machine<'a>(&self, cx: &'a App) -> Option<&'a MachineTeam> {
        self.sidebar.read(cx).machine_team(self.place.as_deref()?)
    }

    /// Another computer comes on screen; its room comes back as it was left.
    pub(crate) fn set_place(&mut self, place: Option<String>, cx: &mut Context<Self>) {
        if self.place == place {
            return;
        }
        if let Some(room) = self.room.take() {
            self.rooms.insert(self.place.clone(), room);
        }
        self.room = self.rooms.remove(&place);
        self.scope.set(place.clone());
        self.place = place;
        let shown = self
            .machine(cx)
            .map(|team| (team.machine.clone(), team.name.clone()));
        cx.set_global(TeamOnScreen(shown));
        self.editor = None;
        self.info.shown = [0, 0];
        self.connectors_on = None;
        super::agent_card::close(self, cx);
        self.read_connectors(cx);
        cx.notify();
    }

    /// The conversation of the team that lives on `place`.
    pub(crate) fn open_team(&mut self, place: Option<String>, cx: &mut Context<Self>) {
        self.set_place(place, cx);
        self.open_room(None, cx);
    }

    /// Agentes opened for the first time: the computer it was left on.
    pub(crate) fn open_saved_room(&mut self, cx: &mut Context<Self>) {
        let paired = |id: &String| self.sidebar.read(cx).machine_team(id).is_some();
        match self.saved_place.take().filter(paired) {
            Some(machine) => self.open_team(Some(machine), cx),
            None => self.open_room(None, cx),
        }
    }

    /// A machine no longer paired leaves the screen, and its room goes.
    pub(super) fn follow_computers(&mut self, cx: &mut Context<Self>) {
        let paired: Vec<String> = self
            .sidebar
            .read(cx)
            .machine_teams()
            .iter()
            .map(|team| team.machine.clone())
            .collect();
        let gone = |place: &Option<String>| place.as_ref().is_some_and(|id| !paired.contains(id));
        if gone(&self.place) {
            self.open_team(None, cx);
        }
        self.rooms.retain(|place, _| !gone(place));
    }
}

impl TeamRoom {
    /// The team of the computer this room is on.
    pub(crate) fn team<'a>(&self, cx: &'a App) -> &'a [AgentRecord] {
        self.sidebar.read(cx).team(self.place.as_deref())
    }

    /// The machine this room is on; none for this computer.
    pub(super) fn machine<'a>(&self, cx: &'a App) -> Option<&'a MachineTeam> {
        self.sidebar.read(cx).machine_team(self.place.as_deref()?)
    }

    /// The projects of this room's computer, as its agents name them.
    pub(super) fn project_names(&self, cx: &App) -> Vec<(String, String)> {
        match self.place.is_some() {
            true => self
                .machine(cx)
                .map(|team| team.projects.clone())
                .unwrap_or_default(),
            false => super::editor_projects::project_options(self.sidebar.read(cx).projects()),
        }
    }

    /// Whether this room is on this computer: what only its window does
    /// (check-ins, projects that arrive, what leaves without asking).
    pub(super) fn is_here(&self) -> bool {
        self.place.is_none()
    }

    /// Whether the room's machine does not answer.
    pub(super) fn is_away(&self, cx: &App) -> bool {
        self.machine(cx)
            .is_some_and(|team| team.reach == Reach::Away)
    }

    /// Whether `agent_id` is of the computer this room is on.
    pub(super) fn lives_here(&self, agent_id: &str) -> bool {
        machine_of(agent_id) == self.place.as_deref()
    }
}
