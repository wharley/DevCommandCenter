//! `TaskTeam`: the resident agents that can work in the open task, and why
//! one waits (a turn runs; the reviewer with nothing to review). No button
//! of its own: the reviewer is asked from the delivery menu
//! (`ReviewAsk`), a colleague from the task's "…" menu in the sidebar
//! ("Passar para um agente…"). Only the agents that work in the task's
//! project count. The shell sets the agents and the task's changes, the
//! conversation whether it runs and its project.

use dcc_core::domain::agent_call::call_block_key;
use gpui::{Context, SharedString};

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

    /// The agents that work in this task's project.
    pub fn team(&self) -> impl Iterator<Item = &AgentRecord> {
        self.agents.iter().filter(|agent| {
            self.project_id
                .as_deref()
                .is_none_or(|project| agent.works_in(project))
        })
    }

    /// Why this agent waits, as the text that says it.
    pub fn block_key(&self, agent: &AgentRecord) -> Option<&'static str> {
        call_block_key(agent.preset.as_deref(), self.busy, self.has_changes)
    }

    /// The team's reviewer, for the delivery menu.
    pub fn review_ask(&self) -> Option<ReviewAsk> {
        let reviewer = self
            .team()
            .find(|agent| agent.preset.as_deref() == Some("reviewer"))?;
        Some(ReviewAsk {
            agent_id: reviewer.id.clone(),
            name: reviewer.name.clone().into(),
            avatar: reviewer.avatar.clone(),
            blocked: self.block_key(reviewer),
        })
    }
}
