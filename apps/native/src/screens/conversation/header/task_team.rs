//! `TaskTeam`: the resident agents that can work in the open task, and why
//! one waits (a turn runs; the reviewer with nothing to review). No button
//! of its own: the reviewer is asked from the delivery menu
//! (`ReviewAsk`), a colleague from the task's "…" menu in the sidebar
//! ("Passar para um agente…"). Only the agents that work in the task's
//! project count. The shell sets the agents and the task's changes, the
//! conversation whether it runs and its project.

use dcc_core::domain::agent_call::call_block_key;
use gpui::{Context, SharedString};

use crate::data::agent_place::machine_of;
use crate::data::agents::AgentRecord;

/// "Pedir revisão ao Revisor" in the delivery menu: the reviewer of the
/// task's team, and why it waits.
#[derive(Clone, Debug, PartialEq)]
pub struct ReviewAsk {
    pub agent_id: String,
    pub name: SharedString,
    pub avatar: dcc_core::domain::agent::AgentAvatar,
    pub blocked: Option<&'static str>,
}

#[derive(Default)]
pub struct TaskTeam {
    pub agents: Vec<AgentRecord>,
    /// A turn runs in the task.
    pub busy: bool,
    /// Anything to review; `None` while git is read.
    pub has_changes: Option<bool>,
    /// The open task's project.
    pub project_id: Option<String>,
    /// The open task and the machine it runs on (none: this computer).
    pub task_id: Option<String>,
    pub machine: Option<String>,
}

impl TaskTeam {
    pub fn set_agents(&mut self, agents: Vec<AgentRecord>, cx: &mut Context<Self>) {
        if self.agents != agents {
            self.agents = agents;
            cx.notify();
        }
    }

    pub fn set_project(&mut self, project_id: Option<String>, cx: &mut Context<Self>) {
        if self.project_id != project_id {
            self.project_id = project_id;
            cx.notify();
        }
    }

    pub fn set_task(&mut self, task: String, machine: Option<String>, cx: &mut Context<Self>) {
        if self.task_id.as_deref() != Some(task.as_str()) || self.machine != machine {
            self.task_id = Some(task);
            self.machine = machine;
            cx.notify();
        }
    }

    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        if self.busy != busy {
            self.busy = busy;
            cx.notify();
        }
    }

    pub fn set_has_changes(&mut self, has_changes: Option<bool>, cx: &mut Context<Self>) {
        if self.has_changes != has_changes {
            self.has_changes = has_changes;
            cx.notify();
        }
    }

    /// The agents that work in this task's project: this computer's, and
    /// those that live on the machine the task runs on.
    pub fn team(&self) -> impl Iterator<Item = &AgentRecord> {
        self.agents.iter().filter(|agent| {
            let lives = machine_of(&agent.id);
            (lives.is_none() || lives == self.machine.as_deref())
                && self
                    .project_id
                    .as_deref()
                    .is_none_or(|project| agent.works_in(project))
        })
    }

    /// Why this agent waits, as the text that says it.
    pub fn block_key(&self, agent: &AgentRecord) -> Option<&'static str> {
        call_block_key(agent.preset.as_deref(), self.busy, self.has_changes)
    }

    /// The task's reviewer, for the delivery menu: the one that already has
    /// its review here (one conversation per task), else the one of the
    /// computer the task runs on, else this one's, called there.
    pub fn review_ask(&self) -> Option<ReviewAsk> {
        let reviewer = self
            .team()
            .filter(|agent| agent.preset.as_deref() == Some("reviewer"))
            .max_by_key(|agent| {
                let reviewed = agent
                    .sessions
                    .iter()
                    .any(|session| Some(&session.workspace_id) == self.task_id.as_ref());
                (reviewed, machine_of(&agent.id).is_some())
            })?;
        Some(ReviewAsk {
            agent_id: reviewer.id.clone(),
            name: reviewer.name.clone().into(),
            avatar: reviewer.avatar.clone(),
            blocked: self.block_key(reviewer),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::TaskTeam;
    use crate::data::agents::{AgentRecord, AgentSession, AgentState};

    fn reviewer(id: &str, reviewed: Option<&str>) -> AgentRecord {
        let session = |task: &str| AgentSession {
            session_id: format!("s-{id}"),
            workspace_id: task.into(),
            state: AgentState::Idle,
            completed_at: None,
            project_id: "p".into(),
            title: None,
            updated_at: "1".into(),
        };
        AgentRecord {
            id: id.into(),
            name: id.into(),
            preset: Some("reviewer".into()),
            sessions: reviewed.map(session).into_iter().collect(),
            ..crate::screens::agent_page::blank_agent()
        }
    }

    fn picked(machine: Option<&str>, agents: Vec<AgentRecord>) -> Option<String> {
        let team = TaskTeam {
            agents,
            project_id: Some("p".into()),
            task_id: Some("t".into()),
            machine: machine.map(str::to_string),
            ..TaskTeam::default()
        };
        team.review_ask().map(|ask| ask.agent_id)
    }

    #[test]
    fn a_task_is_reviewed_by_the_reviewer_of_its_computer() {
        let both = || vec![reviewer("rev", None), reviewer("rev@vps", None)];
        assert_eq!(picked(None, both()).as_deref(), Some("rev"));
        assert_eq!(picked(Some("vps"), both()).as_deref(), Some("rev@vps"));
        // Another machine's never comes.
        assert_eq!(picked(Some("casa"), both()).as_deref(), Some("rev"));
        // Without one there, this computer's goes as a visitor.
        let here = vec![reviewer("rev", None)];
        assert_eq!(picked(Some("vps"), here).as_deref(), Some("rev"));
        // Whoever already reviews the task goes on with it.
        let begun = vec![reviewer("rev", Some("t")), reviewer("rev@vps", None)];
        assert_eq!(picked(Some("vps"), begun).as_deref(), Some("rev"));
    }
}
