//! One pull request, one Reviewer: which computer's agent answers for each
//! repository, trigger by trigger. A pull request and an issue belong to the
//! forge, not to a computer, so two computers with the same repository would
//! both answer them.
//!
//! This computer sees the others' last reading and gives way: while a
//! machine's agent holds a repository, nobody here answers for it, and it
//! comes back by itself when that agent stops, is deleted or its machine is
//! removed. A machine sees nobody, so what it leaves to another computer is
//! written on it (`TriggerChange::HandOver`).

use dcc_core::domain::agent_trigger::Trigger;
use dcc_tauri::agent_triggers::TriggerChange;
use gpui::App;

use super::Sidebar;
use crate::data::agent_place::machine_of;
use crate::data::agents::{AgentRecord, REVIEWER_PRESET};
use crate::data::machine_care::{runs_there, triggers_of};
use crate::data::repository_places::RepositoryPlace;

/// Another computer's agent, and what it answers for that this one's agent
/// works in too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Elsewhere {
    pub agent_id: String,
    pub agent_name: String,
    /// `owner/name` and the project's name.
    pub repositories: Vec<(String, String)>,
}

/// Where a trigger of an agent stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    /// The names of the projects it answers for now.
    pub holds: Vec<String>,
    pub elsewhere: Vec<Elsewhere>,
}

fn may(agent: &AgentRecord, trigger: Trigger) -> bool {
    !trigger.reviewer_only() || agent.preset.as_deref() == Some(REVIEWER_PRESET)
}

impl Sidebar {
    /// The projects of its own computer `agent` works in, each repository
    /// once.
    fn repositories_of(&self, agent: &AgentRecord) -> Vec<&RepositoryPlace> {
        let machine = machine_of(&agent.id);
        // Its projects by their ids on its own computer.
        let own = match machine {
            Some(machine) => match self.machine_team(machine) {
                Some(team) => team.own_record(agent),
                None => return Vec::new(),
            },
            None => agent.clone(),
        };
        let mut found: Vec<&RepositoryPlace> = Vec::new();
        for place in &self.state.data.repository_places {
            if place.machine.as_deref() == machine
                && own.works_in(&place.project_id)
                && !found
                    .iter()
                    .any(|known| known.repository == place.repository)
            {
                found.push(place);
            }
        }
        found
    }

    /// Whether `agent`'s own computer has it answer `trigger` for
    /// `repository`, whatever the others do.
    fn answers_for(
        &self,
        agent: &AgentRecord,
        trigger: Trigger,
        repository: &str,
        cx: &App,
    ) -> bool {
        let on = triggers_of(&agent.id, cx).is_some_and(|(triggers, id)| {
            triggers.is_on(id, trigger) && !triggers.is_handed_over(id, trigger, repository)
        });
        on && may(agent, trigger)
            && machine_of(&agent.id).is_none_or(|machine| runs_there(machine, trigger, cx))
            && self
                .repositories_of(agent)
                .iter()
                .any(|place| place.repository == repository)
    }

    /// The machine's agent that answers `trigger` for `repository`, as last
    /// read: nobody of this computer does then.
    pub fn answered_on_a_machine(
        &self,
        trigger: Trigger,
        repository: &str,
        cx: &App,
    ) -> Option<&AgentRecord> {
        let repository = repository.to_lowercase();
        self.machine_teams()
            .iter()
            .flat_map(|team| team.agents.iter().flatten())
            .find(|agent| self.answers_for(agent, trigger, &repository, cx))
    }

    /// Where `trigger` of `agent` stands.
    pub fn whose_turn(&self, agent: &AgentRecord, trigger: Trigger, cx: &App) -> Turn {
        let mut turn = Turn::default();
        if !trigger.by_repository() {
            return turn;
        }
        let place = machine_of(&agent.id);
        for repository in self.repositories_of(agent) {
            let slug = repository.repository.as_str();
            // A machine's first: this computer gives way to it.
            let other = self
                .machine_teams()
                .iter()
                .flat_map(|team| team.agents.iter().flatten())
                .chain(self.agents())
                .filter(|other| machine_of(&other.id) != place)
                .find(|other| self.answers_for(other, trigger, slug, cx));
            let mine = self.answers_for(agent, trigger, slug, cx);
            match other {
                // Both on: this computer's is the one that gives way.
                Some(other) if !(mine && machine_of(&other.id).is_none()) => {
                    let held = (repository.repository.clone(), repository.name.clone());
                    match turn
                        .elsewhere
                        .iter_mut()
                        .find(|known| known.agent_id == other.id)
                    {
                        Some(known) => known.repositories.push(held),
                        None => turn.elsewhere.push(Elsewhere {
                            agent_id: other.id.clone(),
                            agent_name: other.name.clone(),
                            repositories: vec![held],
                        }),
                    }
                }
                _ if mine => turn.holds.push(repository.name.clone()),
                _ => {}
            }
        }
        turn
    }

    /// What turns `trigger` of `agent` on, in order: each machine that
    /// answers for one of its repositories stops first ("Passar"), so at no
    /// moment two computers do.
    pub fn take_turn(
        &self,
        agent: &AgentRecord,
        trigger: Trigger,
        cx: &App,
    ) -> Vec<(String, TriggerChange)> {
        let hand = |repositories, over| TriggerChange::HandOver {
            trigger,
            repositories,
            over,
        };
        let mut changes: Vec<(String, TriggerChange)> = self
            .whose_turn(agent, trigger, cx)
            .elsewhere
            .into_iter()
            // This computer gives way by itself.
            .filter(|other| machine_of(&other.agent_id).is_some())
            .map(|other| {
                let repositories = other.repositories.into_iter().map(|(slug, _)| slug);
                (other.agent_id, hand(repositories.collect(), true))
            })
            .collect();
        let left = self.handed_over(agent, agent, trigger, cx);
        if !left.is_empty() {
            changes.push((agent.id.clone(), hand(left, false)));
        }
        changes.push((
            agent.id.clone(),
            TriggerChange::Switch { trigger, on: true },
        ));
        changes
    }

    /// Once `trigger` of `agent` is off: each machine takes back what it had
    /// left to it.
    pub fn give_turn_back(
        &self,
        agent: &AgentRecord,
        trigger: Trigger,
        cx: &App,
    ) -> Vec<(String, TriggerChange)> {
        let place = machine_of(&agent.id);
        self.machine_teams()
            .iter()
            .filter(|team| Some(team.machine.as_str()) != place)
            .flat_map(|team| team.agents.iter().flatten())
            .filter_map(|other| {
                let repositories = self.handed_over(other, agent, trigger, cx);
                (!repositories.is_empty()).then(|| {
                    let change = TriggerChange::HandOver {
                        trigger,
                        repositories,
                        over: false,
                    };
                    (other.id.clone(), change)
                })
            })
            .collect()
    }

    /// Of the repositories `agent` works in, the ones `by` left to another
    /// computer.
    fn handed_over(
        &self,
        by: &AgentRecord,
        agent: &AgentRecord,
        trigger: Trigger,
        cx: &App,
    ) -> Vec<String> {
        let Some((triggers, id)) = triggers_of(&by.id, cx) else {
            return Vec::new();
        };
        self.repositories_of(agent)
            .into_iter()
            .map(|place| place.repository.clone())
            .filter(|repository| triggers.is_handed_over(id, trigger, repository))
            .collect()
    }
}
