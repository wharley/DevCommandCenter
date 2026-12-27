//! The resident agents as the sidebar knows them: each one's state across its
//! sessions, what the agent's page reads, and what "Agentes" counts.

use std::path::Path;

use super::Sidebar;
use crate::data::agents::{AgentRecord, AgentState, REVIEWER_PRESET, aggregate, lead};
use crate::data::pr_review_jobs::{JobStatus, PrReviewJob};
use crate::data::seen::SeenResults;

/// The reading markers the agents' states depend on.
pub struct AgentMarkers {
    /// Finished agent results the person opened (`agent-seen-results.ts`).
    pub seen: SeenResults,
}

impl AgentMarkers {
    pub fn load(dir: &Path) -> Self {
        let now = chrono::Local::now();
        Self {
            seen: SeenResults::load(
                &dir.join("agent-seen-results.json"),
                &now.to_utc().to_rfc3339(),
            ),
        }
    }
}

/// The pull request reviews of `agent`'s: this computer's Reviewer answers
/// for all that run here, a machine's agents for their own.
pub(super) fn reviews_of<'a>(
    agent: &'a AgentRecord,
    reviews: &'a [PrReviewJob],
) -> impl Iterator<Item = &'a PrReviewJob> {
    let here = agent.preset.as_deref() == Some(REVIEWER_PRESET)
        && crate::data::agent_place::machine_of(&agent.id).is_none();
    reviews.iter().filter(move |job| {
        if job.machine.is_none() {
            here
        } else {
            job.is_of(agent)
        }
    })
}

/// One agent and the state its mascot shows.
pub struct AgentView<'a> {
    pub agent: &'a AgentRecord,
    pub state: AgentState,
}

impl Sidebar {
    /// `useAgentsQuery`: each agent's state across its sessions; the
    /// reviewer's pull request reviews count too.
    pub(super) fn agent_views(&self) -> Vec<AgentView<'_>> {
        let running = self.running_agent_tasks();
        self.everyone()
            .map(|agent| {
                let mut sessions: Vec<(AgentState, bool)> = agent
                    .sessions
                    .iter()
                    .map(|session| {
                        let unread = session.state == AgentState::Done
                            && self
                                .agent_markers
                                .seen
                                .is_unread(&session.session_id, session.completed_at.as_deref());
                        (session.state, unread)
                    })
                    .collect();
                sessions.extend(reviews_of(agent, &self.pr_reviews).map(|job| {
                    let state = if job.status == JobStatus::Running {
                        AgentState::Working
                    } else {
                        AgentState::Done
                    };
                    (state, job.unread())
                }));
                // A task it opened that still runs: it is at work, not done.
                sessions.extend(
                    running
                        .iter()
                        .filter(|task| task.agent_id == agent.id)
                        .map(|_| (AgentState::Working, false)),
                );
                AgentView {
                    agent,
                    state: aggregate(&sessions),
                }
            })
            .collect()
    }
}

/// What the agent's page reads (`AgentView` in `use-agents.ts`).
#[derive(Clone, Debug, PartialEq)]
pub struct AgentPageData {
    pub agent: AgentRecord,
    pub state: AgentState,
    /// Per session, whether its finished result is unread.
    pub unread: Vec<bool>,
    /// Task names by id (`workspaceNames`).
    pub task_names: std::collections::HashMap<String, String>,
    /// Project names by project id (`projectLabels`).
    pub project_labels: std::collections::HashMap<String, String>,
    /// The reviewer's pull request reviews (`prReviews`).
    pub pr_reviews: Vec<PrReviewJob>,
    /// The agent's own conversation task, once it has one.
    pub home_task: Option<String>,
}

impl Sidebar {
    pub fn agent_page(&self, id: &str) -> Option<AgentPageData> {
        let view = self
            .agent_views()
            .into_iter()
            .find(|view| view.agent.id == id)?;
        let unread = view
            .agent
            .sessions
            .iter()
            .map(|session| {
                session.state == AgentState::Done
                    && self
                        .agent_markers
                        .seen
                        .is_unread(&session.session_id, session.completed_at.as_deref())
            })
            .collect();
        let data = &self.state.data;
        let task_names: std::collections::HashMap<String, String> = data
            .tasks
            .iter()
            .map(|task| (task.id.clone(), task.name.clone()))
            .collect();
        Some(AgentPageData {
            agent: view.agent.clone(),
            state: view.state,
            unread,
            task_names,
            project_labels: data
                .projects
                .iter()
                .map(|project| (project.project_id.clone(), project.display_name.clone()))
                .collect(),
            home_task: data.agent_homes.get(id).cloned(),
            pr_reviews: reviews_of(view.agent, &self.pr_reviews).cloned().collect(),
        })
    }

    /// The built-in reviewer, for the pull requests hub.
    pub fn reviewer(&self) -> Option<AgentRecord> {
        self.state
            .data
            .agents
            .iter()
            .find(|agent| agent.preset.as_deref() == Some(REVIEWER_PRESET))
            .cloned()
    }

    /// Each machine's own.
    pub fn machine_reviewers(&self) -> Vec<AgentRecord> {
        self.machine_teams()
            .iter()
            .filter_map(|team| {
                let mut agents = team.agents.iter().flatten();
                agents.find(|agent| agent.preset.as_deref() == Some(REVIEWER_PRESET))
            })
            .cloned()
            .collect()
    }

    /// The agent the team's screen opens on: of this computer's, the one that
    /// needs the person, else one with a result unread, else the first.
    pub fn lead_agent(&self) -> Option<String> {
        let mut views = self.agent_views();
        views.retain(|view| crate::data::agent_place::machine_of(&view.agent.id).is_none());
        lead(&views, |view| view.state)
            .or(views.first())
            .map(|view| view.agent.id.clone())
    }
}
