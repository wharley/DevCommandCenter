//! The team room's inbox: what the agents did on their own or finished
//! elsewhere, as cards among the room's lines — an agent's conversation in a
//! task that finished or waits on the person (marked "Gatilho · CI falhou"
//! when a trigger woke it), and the Reviewer's pull request reviews. Built
//! from what DCC already keeps (the agents' sessions, the trigger runs, the
//! review jobs and the reading markers); nothing new is stored.

use std::collections::HashMap;

use dcc_core::domain::room_inbox::{TaskCard, TaskCardKind, TaskSession, task_card};

use super::agent_triggers::{Run, Trigger};
use super::agents::{AgentRecord, AgentState, REVIEWER_PRESET};
use super::pr_review_jobs::{JobStatus, PrReviewJob};
use super::time::parse_ms;

/// Cards older than this leave the room.
const KEEP_DAYS: i64 = dcc_core::domain::room_inbox::KEEP_DAYS;

#[derive(Clone, Debug, PartialEq)]
pub enum CardKind {
    /// The agent's conversation in a task finished a turn.
    TaskResult {
        workspace_id: String,
        session_id: String,
        completed_at: String,
    },
    /// The agent waits on the person in a task's conversation.
    TaskWaiting {
        workspace_id: String,
        session_id: String,
    },
    /// A pull request review of the Reviewer's (or of the agent that asked
    /// for it), working until it finishes.
    PrReview {
        pr_id: String,
        failed: bool,
        running: bool,
        /// Why it failed, as the provider said it.
        reason: Option<String>,
        /// The reviewer's verdict, once done.
        verdict: Option<super::pr_review_verdict::Verdict>,
        /// DCC sent it for the agent.
        sent: Option<super::agent_auto_send::SentReview>,
        /// It was to be sent and was not, and why.
        not_sent: Option<super::agent_auto_send::NotSent>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct InboxCard {
    pub key: String,
    pub agent_id: String,
    pub kind: CardKind,
    /// The task's name or the pull request (`acme/app#1014`).
    pub title: String,
    /// The trigger that woke the agent, if one did.
    pub trigger: Option<Trigger>,
    /// When it happened (RFC 3339); a waiting one, when it last moved.
    pub at: String,
    pub unread: bool,
}

/// What the cards are made from.
pub struct InboxSources<'a> {
    pub agents: &'a [AgentRecord],
    pub task_names: &'a HashMap<String, String>,
    pub runs: &'a [Run],
    pub jobs: &'a [PrReviewJob],
    /// Whether a session's result at that time is still unread.
    pub unread: &'a dyn Fn(&str, &str) -> bool,
    pub now_ms: i64,
}

/// The trigger that woke `agent` on `target` shortly before `at_ms`.
pub(crate) fn woken_by(runs: &[Run], agent: &str, target: &str, at_ms: i64) -> Option<Trigger> {
    dcc_core::domain::room_inbox::woken_by(runs, agent, target, at_ms)
}

/// A card of the shared rule (`dcc_core::domain::room_inbox`) as the room's.
pub(crate) fn from_task_card(card: TaskCard) -> InboxCard {
    InboxCard {
        key: card.key,
        agent_id: card.agent_id,
        kind: match card.kind {
            TaskCardKind::Result { completed_at } => CardKind::TaskResult {
                workspace_id: card.workspace_id,
                session_id: card.session_id,
                completed_at,
            },
            TaskCardKind::Waiting => CardKind::TaskWaiting {
                workspace_id: card.workspace_id,
                session_id: card.session_id,
            },
        },
        title: card.title,
        trigger: card.trigger,
        at: card.at,
        unread: card.unread,
    }
}

/// The cards, oldest first.
pub fn cards(sources: &InboxSources<'_>) -> Vec<InboxCard> {
    let cutoff = sources.now_ms - KEEP_DAYS * 24 * 60 * 60 * 1000;
    let recent = |at: &str| parse_ms(at).is_some_and(|at| at >= cutoff);
    let mut cards = Vec::new();
    for agent in sources.agents {
        for session in &agent.sessions {
            let found = task_card(
                &TaskSession {
                    agent_id: &agent.id,
                    session_id: &session.session_id,
                    workspace_id: &session.workspace_id,
                    project_id: &session.project_id,
                    title: session.title.as_deref(),
                    waiting: session.state == AgentState::NeedsYou,
                    working: session.state == AgentState::Working,
                    completed_at: session.completed_at.as_deref(),
                    updated_at: &session.updated_at,
                },
                sources
                    .task_names
                    .get(&session.workspace_id)
                    .map(String::as_str),
                sources.runs,
                sources.unread,
                sources.now_ms,
            );
            cards.extend(found.map(from_task_card));
        }
    }
    let reviewer = sources
        .agents
        .iter()
        .find(|agent| agent.preset.as_deref() == Some(REVIEWER_PRESET));
    for job in sources.jobs {
        let asked = job
            .agent_id
            .as_deref()
            .and_then(|id| sources.agents.iter().find(|agent| agent.id == id));
        let Some(agent) = asked.or(reviewer) else {
            continue;
        };
        let running = job.status == JobStatus::Running;
        let at = if running {
            job.started_at.as_deref()
        } else {
            job.finished_at.as_deref()
        };
        let Some(at) = at.filter(|at| recent(at)) else {
            continue;
        };
        let title = if job.title.is_empty() {
            job.label.clone()
        } else {
            format!("{} · {}", job.label, job.title)
        };
        cards.push(InboxCard {
            key: format!("pr:{}:{at}", job.pr_id),
            agent_id: agent.id.clone(),
            kind: CardKind::PrReview {
                pr_id: job.pr_id.clone(),
                failed: job.status == JobStatus::Failed,
                running,
                reason: (job.status == JobStatus::Failed)
                    .then(|| job.error.clone())
                    .flatten(),
                verdict: (job.status == JobStatus::Done)
                    .then(|| job.response.as_deref())
                    .flatten()
                    .and_then(super::pr_review_verdict::verdict_of),
                sent: job.sent.clone(),
                not_sent: job.not_sent.clone(),
            },
            title,
            trigger: job.trigger,
            at: at.to_string(),
            unread: !running && !job.seen,
        });
    }
    cards.sort_by(|left, right| left.at.cmp(&right.at));
    cards
}

/// Beside "Agentes": the unread cards, and whether one waits on the person.
pub fn unread_count(cards: &[InboxCard]) -> (usize, bool) {
    let unread = cards.iter().filter(|card| card.unread).count();
    let waiting = cards
        .iter()
        .any(|card| matches!(card.kind, CardKind::TaskWaiting { .. }));
    (unread, waiting)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::agents::AgentSession;

    fn session(
        id: &str,
        task: &str,
        project: &str,
        state: AgentState,
        done: Option<&str>,
    ) -> AgentSession {
        AgentSession {
            session_id: id.into(),
            workspace_id: task.into(),
            state,
            completed_at: done.map(str::to_string),
            project_id: project.into(),
            title: Some(format!("Conversa {id}")),
            updated_at: "2026-11-07T11:00:00Z".into(),
        }
    }

    fn reviewer(sessions: Vec<AgentSession>) -> AgentRecord {
        AgentRecord {
            id: "rev".into(),
            name: "Revisor".into(),
            preset: Some(REVIEWER_PRESET.into()),
            avatar: dcc_core::domain::agent::AgentAvatar {
                color: "blue".into(),
                arms: 3,
                eyes: "round".into(),
                shape: "octopus".into(),
                accessory: "glasses".into(),
            },
            provider_id: None,
            model: None,
            effort: None,
            kickoff_prompt: String::new(),
            role: String::new(),
            offer_prompt: String::new(),
            extra_instructions: String::new(),
            projects: Vec::new(),
            monthly_token_limit: None,
            tool_access: Default::default(),
            auto_start_tasks: false,
            may_call: Vec::new(),
            account_id: None,
            paths: Vec::new(),
            skills: Vec::new(),
            sessions,
        }
    }

    #[test]
    fn results_waits_and_reviews_become_cards_with_what_woke_them() {
        let agents = vec![reviewer(vec![
            session(
                "s-ci",
                "w-1",
                "p-1",
                AgentState::Done,
                Some("2026-11-07T10:30:00Z"),
            ),
            session("s-ask", "w-2", "p-1", AgentState::NeedsYou, None),
            session(
                "s-run",
                "w-3",
                "p-1",
                AgentState::Working,
                Some("2026-11-07T09:00:00Z"),
            ),
            session(
                "s-home",
                "w-h",
                "dcc-agent-rev",
                AgentState::Done,
                Some("2026-11-07T10:40:00Z"),
            ),
            session(
                "s-old",
                "w-4",
                "p-1",
                AgentState::Done,
                Some("2026-10-01T10:00:00Z"),
            ),
        ])];
        let names = HashMap::from([("w-1".to_string(), "Checkout".to_string())]);
        let runs = vec![Run {
            agent_id: "rev".into(),
            trigger: Trigger::CiFailed,
            target: "w-1".into(),
            at: "2026-11-07T10:20:00Z".into(),
        }];
        let jobs = vec![PrReviewJob {
            pr_id: "pr-1".into(),
            label: "app#1014".into(),
            title: "Pagamentos".into(),
            status: JobStatus::Done,
            response: None,
            error: None,
            finished: Some(1),
            seen: false,
            finished_at: Some("2026-11-07T10:50:00Z".into()),
            machine: None,
            trigger: Some(Trigger::PrUpdated),
            started_at: Some("2026-11-07T10:45:00Z".into()),
            agent_id: None,
            sent: None,
            not_sent: None,
        }];
        let unread = |session: &str, _: &str| session == "s-ci";
        let now = parse_ms("2026-11-07T11:00:00Z").unwrap();
        let cards = cards(&InboxSources {
            agents: &agents,
            task_names: &names,
            runs: &runs,
            jobs: &jobs,
            unread: &unread,
            now_ms: now,
        });
        let keys: Vec<&str> = cards.iter().map(|card| card.title.as_str()).collect();
        assert_eq!(
            keys,
            ["Checkout", "app#1014 · Pagamentos", "Conversa s-ask"]
        );
        assert_eq!(cards[0].trigger, Some(Trigger::CiFailed));
        assert!(cards[0].unread);
        assert_eq!(cards[1].trigger, Some(Trigger::PrUpdated));
        assert!(matches!(cards[2].kind, CardKind::TaskWaiting { .. }));
        assert_eq!(unread_count(&cards), (3, true));

        // One the agent asked for shows working, unread only once done.
        let mut asked = jobs[0].clone();
        asked.pr_id = "pr-2".into();
        asked.status = JobStatus::Running;
        asked.finished_at = None;
        asked.title = String::new();
        asked.agent_id = Some(agents[0].id.clone());
        let jobs = [asked];
        let asked_cards = super::cards(&InboxSources {
            agents: &agents,
            task_names: &names,
            runs: &runs,
            jobs: &jobs,
            unread: &unread,
            now_ms: now,
        });
        let working = asked_cards
            .iter()
            .find(|card| matches!(card.kind, CardKind::PrReview { running: true, .. }))
            .unwrap();
        assert_eq!(
            (working.title.as_str(), working.unread, working.at.as_str()),
            ("app#1014", false, "2026-11-07T10:45:00Z")
        );
    }
}
