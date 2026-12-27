//! Which agent each task belongs to, for its mascot on the sidebar's row
//! (Monocode shows whose session it is): the agent that opened it from its
//! own conversation (`dcc_open_task`, a delegation whose new task was
//! started), or the agent working in one of the task's conversations now.
//! Built from what the sidebar already reads; nothing new is stored.

use std::collections::HashMap;

use dcc_core::domain::agent_conversation::home_agent_id;
use dcc_core::domain::delegation::Delegation;
pub use dcc_core::domain::task_delivery::OpenedTask;
use dcc_core::domain::task_delivery::{self, oldest_first};

use super::agents::{AgentRecord, AgentState};

/// Task id → who opened it (or continued it last) and from which
/// conversation.
pub fn opened_tasks(
    agents: &[AgentRecord],
    delegations: &[Delegation],
) -> HashMap<String, OpenedTask> {
    let owner: HashMap<&str, &str> = agents
        .iter()
        .flat_map(|agent| {
            agent
                .sessions
                .iter()
                .map(move |session| (session.session_id.as_str(), agent.id.as_str()))
        })
        .collect();
    task_delivery::opened_tasks(&owner, delegations)
}

/// Task id → agent id.
pub fn by_task(agents: &[AgentRecord], delegations: &[Delegation]) -> HashMap<String, String> {
    let owner: HashMap<&str, &str> = agents
        .iter()
        .flat_map(|agent| {
            agent
                .sessions
                .iter()
                .map(move |session| (session.session_id.as_str(), agent.id.as_str()))
        })
        .collect();
    let mut tasks = HashMap::new();
    for delegation in oldest_first(delegations) {
        let started = delegation
            .budget
            .new_task
            .as_ref()
            .and_then(|target| target.workspace_id.as_deref());
        let opener = owner.get(delegation.parent_session_id.0.as_str());
        if let (Some(task), Some(agent)) = (started, opener) {
            tasks.insert(task.to_string(), agent.to_string());
        }
    }
    // An agent called into a task's conversation: the one at work shows,
    // else it shows where no one opened the task.
    for agent in agents {
        for session in &agent.sessions {
            if home_agent_id(&session.project_id).is_some() {
                continue;
            }
            if session.state == AgentState::Working || !tasks.contains_key(&session.workspace_id) {
                tasks.insert(session.workspace_id.clone(), agent.id.clone());
            }
        }
    }
    tasks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::agents::AgentSession;

    fn session(id: &str, task: &str, project: &str, state: AgentState) -> AgentSession {
        AgentSession {
            session_id: id.into(),
            workspace_id: task.into(),
            state,
            completed_at: None,
            project_id: project.into(),
            title: None,
            updated_at: "2026-11-09T10:00:00Z".into(),
        }
    }

    fn agent(id: &str, sessions: Vec<AgentSession>) -> AgentRecord {
        AgentRecord {
            id: id.into(),
            name: id.into(),
            preset: None,
            avatar: dcc_core::domain::agent_proposal::mascot_for(id),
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

    fn opened(parent: &str, task: Option<&str>) -> Delegation {
        opened_at(parent, task, "2026-11-09T10:00:00Z")
    }

    fn opened_at(parent: &str, task: Option<&str>, at: &str) -> Delegation {
        serde_json::from_value(serde_json::json!({
            "id": format!("d-{parent}"),
            "parentSessionId": parent,
            "parentTurnId": null,
            "childSessionId": "child",
            "workspaceId": "w-home",
            "targetProviderId": "claude_code",
            "mode": "implement",
            "status": "running",
            "prompt": "",
            "contextPolicy": { "type": "minimal" },
            "budget": {
                "turnLimit": null, "timeoutSeconds": null, "allowFileEdits": true,
                "newTask": {
                    "projectId": "p", "project": "Checkout", "rootPath": "/w", "baseBranch": "main",
                    "worktree": true, "workspaceId": task
                }
            },
            "resultSummary": null,
            "diffSummary": null,
            "validationSummary": null,
            "createdAt": at,
            "updatedAt": at,
            "kind": "task"
        }))
        .expect("delegation")
    }

    #[test]
    fn a_task_shows_the_agent_that_opened_it_or_works_in_it() {
        let agents = vec![
            agent(
                "suporte",
                vec![session(
                    "s-home",
                    "w-home",
                    "dcc-agent-suporte",
                    AgentState::Idle,
                )],
            ),
            agent(
                "rev",
                vec![session("s-rev", "w-shopify", "p", AgentState::Working)],
            ),
        ];
        let tasks = by_task(
            &agents,
            &[opened("s-home", Some("w-campo")), opened("s-home", None)],
        );
        assert_eq!(tasks.get("w-campo").map(String::as_str), Some("suporte"));
        // At work in a task right now.
        assert_eq!(tasks.get("w-shopify").map(String::as_str), Some("rev"));
        // A proposal not started yet has no task, and a home is no task.
        assert_eq!(tasks.len(), 2);
        // A task a second teammate continued is theirs, however the
        // repository lists them (newest first).
        let pair = vec![
            agent("backend", vec![session("s-back", "w-back-home", "dcc-agent-backend", AgentState::Idle)]),
            agent("front", vec![session("s-front", "w-front-home", "dcc-agent-front", AgentState::Idle)]),
        ];
        let both = [
            opened_at("s-front", Some("w-cupom"), "2026-12-15T11:00:00Z"),
            opened_at("s-back", Some("w-cupom"), "2026-12-15T10:00:00Z"),
        ];
        assert_eq!(by_task(&pair, &both).get("w-cupom").map(String::as_str), Some("front"));
        assert_eq!(opened_tasks(&pair, &both)["w-cupom"].session_id, "s-front");
        assert!(opened_tasks(&pair, &both)["w-cupom"].continued);
        // Who opened which, and from which conversation.
        let by_opener = opened_tasks(&agents, &[opened("s-home", Some("w-campo"))]);
        assert_eq!(
            by_opener.get("w-campo"),
            Some(&OpenedTask {
                agent_id: "suporte".into(),
                session_id: "s-home".into(),
                // The task's own conversation, where its turns run.
                task_session_id: Some("child".into()),
                continued: false,
            })
        );
    }
}
