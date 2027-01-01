//! The agents that live on each paired machine, as its task list last said
//! (`TaskList::team`): the same records as this computer's team, their ids
//! marked with the machine (`agent_place`). Read with the tasks: no request
//! of their own, and a machine that is away keeps its last team.

use std::collections::HashMap;

use dcc_core::domain::agent_conversation::{home_agent_id, home_project_id};
use dcc_core::domain::no_project::is_persons_project;
use dcc_core::domain::project_names::project_names;
use dcc_infra::db::AgentSessionBinding;
use dcc_server::task_list::TaskList;
use dcc_server::team_care::TeamCare;

use super::agent_place::on_machine;
use super::agents::{AgentRecord, Inputs, inputs_of, records};
use super::machine_care::marked;
use super::machine_lists::Reach;
use super::tasks::{Project, repository_display_name};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MachineTeam {
    pub machine: String,
    pub name: String,
    pub reach: Reach,
    /// When it was last read (RFC 3339), once it does not answer.
    pub read_at: Option<String>,
    /// None from a DCC older than the teams, or before the first read.
    pub agents: Option<Vec<AgentRecord>>,
    /// Its projects, as its own agents name them: id and name.
    pub projects: Vec<(String, String)>,
    /// Where each agent works, by those ids (`AgentRecord::projects` says
    /// this computer's). What goes back to the machine says these.
    pub own_projects: HashMap<String, Vec<String>>,
    /// Its routines, triggers and proposals (`machine_care`); none from a
    /// DCC older than them.
    pub care: Option<TeamCare>,
}

impl MachineTeam {
    /// It answers, and its DCC says nothing of its agents. One that does
    /// not answer is away, never old.
    pub fn is_old(&self) -> bool {
        self.agents.is_none() && self.reach == Reach::Online
    }

    /// Fills the team from the machine's `list`.
    pub(super) fn fill(&mut self, list: &TaskList, machine_projects: &HashMap<String, Project>) {
        self.agents = team_of(&self.machine, list, machine_projects);
        self.projects = project_names(
            list.repositories
                .iter()
                .filter(|repository| is_persons_project(&repository.project_id.0))
                .map(|repository| {
                    (
                        repository.project_id.0.clone(),
                        repository_display_name(repository),
                    )
                })
                .collect::<Vec<_>>()
                .iter()
                .map(|(id, name)| (id.as_str(), name.as_str())),
        );
        self.own_projects = list
            .team
            .iter()
            .flatten()
            .map(|agent| (on_machine(&self.machine, &agent.id), agent.projects.clone()))
            .collect();
        self.care = list.care.clone().map(|care| marked(&self.machine, care));
    }

    /// The agent as its own computer has it: its projects by their ids there.
    pub fn own_record(&self, agent: &AgentRecord) -> AgentRecord {
        AgentRecord {
            projects: self
                .own_projects
                .get(&agent.id)
                .cloned()
                .unwrap_or_default(),
            ..agent.clone()
        }
    }
}

/// The team in `list`, the machine's folders already marked;
/// `machine_projects` says which project of this computer each one is.
fn team_of(
    machine: &str,
    list: &TaskList,
    machine_projects: &HashMap<String, Project>,
) -> Option<Vec<AgentRecord>> {
    let project = |id: &String| {
        list.repositories
            .iter()
            .find(|repository| repository.project_id.0 == *id)
            .and_then(|repository| machine_projects.get(&repository.root_path))
            .map_or_else(|| id.clone(), |project| project.project_id.clone())
    };
    let agents = list
        .team
        .as_ref()?
        .iter()
        .cloned()
        .map(|mut agent| {
            agent.id = on_machine(machine, &agent.id);
            for id in &mut agent.may_call {
                *id = on_machine(machine, id);
            }
            agent.projects = agent.projects.iter().map(project).collect();
            agent
        })
        .collect();
    let bindings: Vec<AgentSessionBinding> = list
        .agent_sessions
        .iter()
        .map(|session| session.binding.clone())
        .map(|mut binding| {
            let id = on_machine(machine, &binding.agent_id);
            if home_agent_id(&binding.project_id) == Some(binding.agent_id.as_str()) {
                binding.project_id = home_project_id(&id);
            }
            binding.agent_id = id;
            binding
        })
        .collect();
    let mut inputs = Inputs::new();
    inputs_of(list.sessions.values().flatten(), &mut inputs);
    Some(records(agents, &bindings, &inputs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_machine_that_answers_can_be_old() {
        let team = |reach| MachineTeam {
            reach,
            ..MachineTeam::default()
        };
        assert!(team(Reach::Online).is_old());
        assert!(!team(Reach::Away).is_old());
        assert!(!team(Reach::Connecting).is_old());
        let read = MachineTeam {
            agents: Some(Vec::new()),
            ..team(Reach::Online)
        };
        assert!(!read.is_old());
    }
}
