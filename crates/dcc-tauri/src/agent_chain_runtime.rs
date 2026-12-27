//! A pass without the person (`dcc_core::domain::agent_chain`), run where
//! the desktop sees every turn end, so it happens with the team room
//! closed too: when an agent's own conversation finishes a turn whose
//! answer ends with "@Teammate …" and the agent may call that teammate
//! itself, DCC sends the teammate the same message the card would, in its
//! own conversation, marked with the chain's step. A teammate with no
//! conversation yet gets one first (`agent_conversation_start`), so the
//! pass opens it without the person's click.
//!
//! And the way back: when the turn that ended was itself a pass and passes
//! nothing on, the chain is over, and what its agent answered goes once to
//! the agent the chain started with, in that one's own conversation, to
//! close it with the person. When that agent opened a task for it, the
//! return waits for the task to end (`agent_chain_tasks`).

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use dcc_core::application::SendTurnInput;
use dcc_core::domain::agent::ReviewerPresetText;
use dcc_core::domain::agent_chain::{
    auto_handoff_prompt, carried_answer, chain_step, is_return, next_step, owes_return, passed_answer, passed_by,
    return_prompt_with_work, MAX_CHAIN_STEPS,
};
use dcc_core::domain::agent_chain_parallel::{handoffs, passed_together, together_answer, together_line, PartEnd};
use dcc_core::domain::agent_chain_tasks::owed_pass;
use dcc_core::domain::agent_guide::is_coordinator;
use dcc_core::domain::agent_routine::QUIET_ANSWER;
use dcc_core::domain::provider::ProviderApprovalPolicy;
use dcc_core::domain::session::{SessionEventKind, SessionId, SessionProjection};
use dcc_core::domain::team_room::Teammate;
use dcc_core::domain::team_room_lines::lines_of;
use dcc_core::domain::timeline::project_session;
use dcc_core::ports::SessionEventRepo;

use crate::state::SessionCommandState;

/// The answers already passed in this run, so a turn's end seen twice
/// passes once.
fn passed() -> &'static Mutex<HashSet<String>> {
    static PASSED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    PASSED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// After a turn of `session_id` ended: the pass, when one is due.
pub async fn after_agent_turn(state: &SessionCommandState, session_id: &SessionId) {
    if let Err(error) = pass_if_allowed(state, session_id).await {
        eprintln!("[DCC] agent chain: {error}");
    }
}

async fn pass_if_allowed(
    state: &SessionCommandState,
    session_id: &SessionId,
) -> Result<(), String> {
    let text = |error: dcc_core::CoreError| error.to_string();
    let Some(agent) = state.session_agent(session_id).map_err(text)? else {
        return Ok(());
    };
    if !state.is_agent_conversation(session_id).map_err(text)? {
        return Ok(());
    }
    let events = SessionEventRepo::list_events_by_session(state, session_id)
        .await
        .map_err(text)?;
    if SessionProjection::fold(&events)
        .and_then(|projection| projection.active_turn_id)
        .is_some()
    {
        return Ok(());
    }
    // Only a turn that finished: a stopped one passes nothing.
    let Some(turn_id) = events
        .iter()
        .rev()
        .find_map(|event| match &event.kind {
            SessionEventKind::TurnCompleted { turn_id } => Some(Some(turn_id.0.clone())),
            SessionEventKind::TurnAborted { .. } => Some(None),
            _ => None,
        })
        .flatten()
    else {
        return Ok(());
    };
    let key = format!("{}:{turn_id}", session_id.0);
    let prompt = events
        .iter()
        .find_map(|event| match &event.kind {
            SessionEventKind::TurnStarted {
                turn_id: id,
                prompt,
                ..
            } if id.0 == turn_id => Some(prompt.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let messages = project_session(&events, &session_id.0);
    let Some(answer) = lines_of(&agent.id, &session_id.0, &messages, &HashMap::new())
        .into_iter()
        .find(|line| line.key == key)
        .map(|line| line.text)
    else {
        return Ok(());
    };
    let team = state
        .list_stored_agents(&ReviewerPresetText::default())
        .map_err(text)?;
    let mates: Vec<Teammate<'_>> = team
        .iter()
        .map(|mate| Teammate {
            id: &mate.id,
            name: &mate.name,
            preset: mate.preset.as_deref(),
        })
        .collect();
    // A pass the agent may make itself; none: the chain ends here, and
    // its result goes back to who started it.
    let may_call = dcc_core::domain::agent_guide::may_call(&agent, &team);
    // Several closing @ lines are parts passed together
    // (`agent_chain_parallel`); each goes where it may.
    let handed: Vec<_> = handoffs(&answer, &mates, &agent.id)
        .into_iter()
        .filter_map(|(mate, request)| {
            next_step(&prompt, &may_call, mate.id, mate.preset).map(|step| (mate, request, step))
        })
        .collect();
    if handed.is_empty() {
        let turns: Vec<(&str, &str)> = events
            .iter()
            .filter_map(|event| match &event.kind {
                SessionEventKind::TurnStarted {
                    turn_id, prompt, ..
                } => Some((turn_id.0.as_str(), prompt.as_str())),
                _ => None,
            })
            .collect();
        let tasks = crate::agent_chain_tasks::chain_tasks(state, session_id).await?;
        // A task opened for the pass still works: its end brings the return.
        let Some(pass) = owed_pass(&turns, &turn_id, &tasks) else {
            return Ok(());
        };
        return return_if_owed(state, session_id, &agent, pass, &answer, &key, &team).await;
    }
    if !passed()
        .lock()
        .map_err(|error| error.to_string())?
        .insert(key.clone())
    {
        return Ok(());
    }
    let names: Vec<&str> = handed.iter().map(|(mate, _, _)| mate.name).collect();
    for (mate, request, step) in &handed {
        let others: Vec<&str> = names.iter().copied().filter(|name| name != &mate.name).collect();
        // One that cannot be passed does not keep the others from going.
        if let Err(error) = pass_one(state, session_id, &team, mate, request, *step, &agent.name, &answer, &key, &prompt, &others).await {
            eprintln!("[DCC] agent chain: pass to {}: {error}", mate.name);
        }
    }
    Ok(())
}

/// One pass: the teammate's own conversation (started the first time) gets
/// the request, with what is carried and who went with it.
#[allow(clippy::too_many_arguments)]
async fn pass_one(
    state: &SessionCommandState,
    session_id: &SessionId,
    team: &[dcc_core::domain::agent::ResidentAgent],
    mate: &Teammate<'_>,
    request: &str,
    step: u32,
    from: &str,
    answer: &str,
    key: &str,
    prompt: &str,
    others: &[&str],
) -> Result<(), String> {
    let to_session = match state
        .agent_home_session(mate.id)
        .map_err(|error| error.to_string())?
    {
        Some(session) => session,
        None => {
            let Some(colleague) = team.iter().find(|candidate| candidate.id == mate.id) else {
                return Ok(());
            };
            crate::agent_conversation_start::start_for_pass(state, session_id, colleague).await?
        }
    };
    crate::reopen_stopped::reopen_stopped(state, &to_session).await?;
    let input = SendTurnInput {
        approval_policy: Some(ProviderApprovalPolicy::Ask),
        ..serde_json::from_value(serde_json::json!({
            "sessionId": to_session,
            "prompt": auto_handoff_prompt(from, mate.name, request, answer, key, step)
                + &together_line(others)
                + &carried_answer(prompt),
        }))
        .map_err(|error| error.to_string())?
    };
    crate::commands::session_commands::send_turn_with_state(state, input)
        .await
        .map(|_| ())
}

/// The turn `key` of `agent` ended the chain `prompt` passed on: its answer
/// goes back, once, to the agent the chain started with.
async fn return_if_owed(
    state: &SessionCommandState,
    session_id: &SessionId,
    agent: &dcc_core::domain::agent::ResidentAgent,
    prompt: &str,
    answer: &str,
    key: &str,
    team: &[dcc_core::domain::agent::ResidentAgent],
) -> Result<(), String> {
    let text = |error: dcc_core::CoreError| error.to_string();
    if !owes_return(prompt) || answer.trim() == QUIET_ANSWER {
        return Ok(());
    }
    // Back through the passes DCC made itself, each naming the answer it
    // came from, to the conversation the first one left.
    let mut root: Option<SessionId> = None;
    let mut current = prompt.to_string();
    for _ in 0..MAX_CHAIN_STEPS {
        let Some((from_session, from_turn)) =
            passed_answer(&current).and_then(|from| from.split_once(':'))
        else {
            break;
        };
        let from_session = SessionId(from_session.to_string());
        let events = SessionEventRepo::list_events_by_session(state, &from_session)
            .await
            .map_err(text)?;
        let started = events.iter().find_map(|event| match &event.kind {
            SessionEventKind::TurnStarted {
                turn_id, prompt, ..
            } if turn_id.0 == from_turn => Some(prompt.clone()),
            _ => None,
        });
        root = Some(from_session);
        // Passed on from a return (the Coordinator's second teammate): it
        // is the one who closes.
        if started.as_deref().is_some_and(is_return) {
            break;
        }
        match started {
            Some(started) => current = started,
            None => break,
        }
    }
    // A pass the person clicked names no answer: who passed it, by name,
    // in the same room.
    let root = match root {
        Some(root) => root,
        None => {
            let Some(from) = passed_by(prompt).and_then(|name| {
                team.iter()
                    .find(|mate| mate.name.trim().eq_ignore_ascii_case(name))
            }) else {
                return Ok(());
            };
            match state.agent_home_session(&from.id).map_err(text)? {
                Some(session) => SessionId(session),
                None => return Ok(()),
            }
        }
    };
    let Some(first) = state.session_agent(&root).map_err(text)? else {
        return Ok(());
    };
    if first.id == agent.id || root == *session_id {
        return Ok(());
    }
    // Parts passed together go back together, when the last of them ends.
    let together = passed_together(prompt);
    let others = if together.is_empty() {
        Vec::new()
    } else {
        match crate::agent_chain_parallel::others_done(state, team, prompt, &together).await? {
            Some(others) => others,
            None => return Ok(()),
        }
    };
    let once = match passed_answer(prompt).filter(|_| !together.is_empty()) {
        Some(group) => format!("return:together:{group}"),
        None => format!("return:{key}"),
    };
    if !passed()
        .lock()
        .map_err(|error| error.to_string())?
        .insert(once)
    {
        return Ok(());
    }
    let (from, answer) = if others.is_empty() {
        (agent.name.clone(), answer.to_string())
    } else {
        let mut parts = vec![(agent.name.clone(), PartEnd::Answered(answer.to_string()))];
        parts.extend(others.iter().map(|part| (part.name.clone(), part.end.clone())));
        let names: Vec<&str> = parts.iter().map(|(name, _)| name.as_str()).collect();
        (names.join(", "), together_answer(&parts))
    };
    // Only the Coordinator goes on to the next teammate from here, and
    // with it the tasks this request has, so the next part goes there.
    let step = is_coordinator(&first).then(|| chain_step(prompt));
    let mut work = Vec::new();
    if step.is_some() {
        let mine = std::iter::once((session_id.clone(), prompt.to_string(), agent.name.clone()));
        let theirs = others
            .iter()
            .filter(|part| matches!(part.end, PartEnd::Answered(_)))
            .map(|part| (part.session_id.clone(), part.prompt.clone(), part.name.clone()));
        for (session, pass, by) in mine.chain(theirs) {
            match crate::agent_chain_work::work_of_pass(state, &session, &pass, &by).await {
                Ok(found) => {
                    for task in found {
                        if work.iter().all(|known: &dcc_core::domain::agent_chain_work::PriorWork| known.task_id != task.task_id) {
                            work.push(task);
                        }
                    }
                }
                Err(error) => eprintln!("[DCC] agent chain: the request's tasks: {error}"),
            }
        }
    }
    let input = SendTurnInput {
        approval_policy: Some(ProviderApprovalPolicy::Ask),
        ..serde_json::from_value(serde_json::json!({
            "sessionId": root.0,
            "prompt": return_prompt_with_work(&from, &first.name, &answer, key, step, &work),
        }))
        .map_err(|error| error.to_string())?
    };
    crate::commands::session_commands::send_turn_with_state(state, input)
        .await
        .map(|_| ())
}
