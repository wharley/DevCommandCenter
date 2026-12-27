//! The teams of every computer: this one's agents and each paired machine's
//! (`data::machine_team`). An agent lives on one computer and is found by its
//! id wherever that is (`data::agent_place`), so its name, face and state are
//! never taken from another computer's agent of the same id (Orca
//! `ddffbfd2d4f`).

use super::Sidebar;
use crate::data::agent_place::machine_of;
use crate::data::agents::AgentRecord;
use crate::data::machine_lists::Reach;
use crate::data::machine_team::MachineTeam;

impl Sidebar {
    /// Each paired machine and its team, by the machine's id.
    pub fn machine_teams(&self) -> &[MachineTeam] {
        &self.state.data.machine_teams
    }

    pub fn machine_team(&self, machine: &str) -> Option<&MachineTeam> {
        self.machine_teams()
            .iter()
            .find(|team| team.machine == machine)
    }

    /// The team of a computer: a machine's, or this one's (`None`).
    pub fn team(&self, place: Option<&str>) -> &[AgentRecord] {
        match place {
            None => self.agents(),
            Some(machine) => self
                .machine_team(machine)
                .and_then(|team| team.agents.as_deref())
                .unwrap_or_default(),
        }
    }

    /// Every agent, this computer's first.
    pub fn everyone(&self) -> impl Iterator<Item = &AgentRecord> {
        self.agents().iter().chain(
            self.machine_teams()
                .iter()
                .flat_map(|team| team.agents.iter().flatten()),
        )
    }

    /// An agent by its id, wherever it lives.
    pub fn agent(&self, id: &str) -> Option<&AgentRecord> {
        self.team(machine_of(id))
            .iter()
            .find(|agent| agent.id == id)
    }

    /// Whether the agent `id` can be answered now: it lives here, or on a
    /// machine that is not away.
    pub fn answers(&self, id: &str) -> bool {
        machine_of(id).is_none_or(|machine| {
            self.machine_team(machine)
                .is_some_and(|team| team.reach != Reach::Away)
        })
    }
}
