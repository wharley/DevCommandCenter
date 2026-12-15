//! The parts passed together, read where they live
//! (`dcc_core::domain::agent_chain_parallel`): when one ends, how the others
//! stand, so the return waits for the last and brings them all at once.

use std::collections::HashMap;

use dcc_core::domain::agent::ResidentAgent;
use dcc_core::domain::agent_chain::{owes_return, passed_answer};
use dcc_core::domain::agent_chain_parallel::PartEnd;
use dcc_core::domain::agent_chain_tasks::owed_pass;
use dcc_core::domain::session::{SessionEventKind, SessionId, SessionProjection};
use dcc_core::domain::team_room::HANDOFF_MARK;
use dcc_core::domain::team_room_lines::lines_of;
use dcc_core::domain::timeline::project_session;
use dcc_core::ports::SessionEventRepo;

use crate::state::SessionCommandState;

/// A part passed with the one that ended.
pub struct Part {
    pub name: String,
    pub session_id: SessionId,
    /// The pass it got.
    pub prompt: String,
    pub end: PartEnd,
}

/// How the parts named `together` stand, passed from the same answer as
/// `prompt`: None while one of them still works. A name with no such pass
/// (it was not passed after all) is left out.
pub async fn others_done(
    state: &SessionCommandState,
    team: &[ResidentAgent],
    prompt: &str,
    together: &[String],
) -> Result<Option<Vec<Part>>, String> {
    let Some(group) = passed_answer(prompt) else {
        return Ok(Some(Vec::new()));
    };
    let mut parts = Vec::new();
    for name in together {
        let Some(mate) = team
            .iter()
            .find(|mate| mate.name.trim().eq_ignore_ascii_case(name.trim()))
        else {
            continue;
        };
        let Some(session) = state
            .agent_home_session(&mate.id)
            .map_err(|error| error.to_string())?
        else {
            continue;
        };
        let session_id = SessionId(session);
        match part_end(state, &mate.id, &session_id, group).await? {
            Some(Some((prompt, end))) => parts.push(Part {
                name: mate.name.clone(),
                session_id,
                prompt,
                end,
            }),
            Some(None) => continue,
            None => return Ok(None),
        }
    }
    Ok(Some(parts))
}

/// The pass from `group` in `session_id`, and how it ended: Some(None) when
/// there is no such pass, None while it still works.
async fn part_end(
    state: &SessionCommandState,
    agent_id: &str,
    session_id: &SessionId,
    group: &str,
) -> Result<Option<Option<(String, PartEnd)>>, String> {
    let text = |error: dcc_core::CoreError| error.to_string();
    let events = SessionEventRepo::list_events_by_session(state, session_id)
        .await
        .map_err(text)?;
    let turns: Vec<(&str, &str)> = events
        .iter()
        .filter_map(|event| match &event.kind {
            SessionEventKind::TurnStarted {
                turn_id, prompt, ..
            } => Some((turn_id.0.as_str(), prompt.as_str())),
            _ => None,
        })
        .collect();
    let Some(pass) = turns
        .iter()
        .rposition(|(_, prompt)| owes_return(prompt) && passed_answer(prompt) == Some(group))
    else {
        return Ok(Some(None));
    };
    let pass_prompt = turns[pass].1.to_string();
    if SessionProjection::fold(&events)
        .and_then(|projection| projection.active_turn_id)
        .is_some()
    {
        return Ok(None);
    }
    let person_wrote = turns[pass + 1..]
        .iter()
        .any(|(_, prompt)| !prompt.starts_with(HANDOFF_MARK) && !prompt.starts_with("[DCC] "));
    if person_wrote {
        return Ok(Some(Some((pass_prompt, PartEnd::TakenOver))));
    }
    let last = events.iter().rev().find_map(|event| match &event.kind {
        SessionEventKind::TurnCompleted { turn_id } => Some(Some(turn_id.0.clone())),
        SessionEventKind::TurnAborted { .. } => Some(None),
        _ => None,
    });
    let Some(last) = last else {
        return Ok(None);
    };
    let Some(last) = last else {
        return Ok(Some(Some((pass_prompt, PartEnd::Stopped))));
    };
    let tasks = crate::agent_chain_tasks::chain_tasks(state, session_id).await?;
    if owed_pass(&turns, &last, &tasks) != Some(pass_prompt.as_str()) {
        // Its task still works (or this turn is not the pass's).
        return Ok(None);
    }
    let key = format!("{}:{last}", session_id.0);
    let messages = project_session(&events, &session_id.0);
    let answer = lines_of(agent_id, &session_id.0, &messages, &HashMap::new())
        .into_iter()
        .find(|line| line.key == key)
        .map(|line| line.text)
        .unwrap_or_default();
    Ok(Some(Some((pass_prompt, PartEnd::Answered(answer)))))
}
