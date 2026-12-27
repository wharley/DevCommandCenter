//! Changes to what wakes agents that only hold together, one after the
//! other: a computer stops answering for a repository, and only then
//! another starts (`Sidebar::take_turn`). One that a computer refuses stops
//! the rest, and what had gone is undone, so nothing is left half passed.

use dcc_tauri::agent_triggers::TriggerChange;
use gpui::{App, BorrowAppContext};

use super::agent_place::machine_of;
use super::agent_triggers::AgentTriggers;
use super::desktop_api::{ApiError, DesktopApi};
use super::machine_care;

type Changes = Vec<(String, TriggerChange)>;

/// What puts a repository back with who had it.
fn undo(change: &TriggerChange) -> Option<TriggerChange> {
    match change {
        TriggerChange::HandOver {
            trigger,
            repositories,
            over,
        } => Some(TriggerChange::HandOver {
            trigger: *trigger,
            repositories: repositories.clone(),
            over: !over,
        }),
        _ => None,
    }
}

/// Sends each to its machine in order. Off the UI thread.
fn send(api: &DesktopApi, changes: &Changes) -> Result<(), ApiError> {
    for (done, (agent, change)) in changes.iter().enumerate() {
        let Err(error) = api.of_agent(agent).change_triggers(agent, change) else {
            continue;
        };
        for (agent, change) in changes[..done].iter().rev() {
            if let Some(back) = undo(change)
                && let Err(error) = api.of_agent(agent).change_triggers(agent, &back)
            {
                eprintln!("[dcc-native] a turn was not given back: {error}");
            }
        }
        return Err(error);
    }
    Ok(())
}

/// Makes `changes` in order, the machines' before this computer's, and
/// tells `then` how it went.
pub fn in_order(
    changes: Changes,
    api: Option<DesktopApi>,
    cx: &mut App,
    then: impl FnOnce(Result<(), ApiError>, &mut App) + 'static,
) {
    let (there, here): (Changes, Changes) = changes
        .into_iter()
        .partition(|(agent, _)| machine_of(agent).is_some());
    let apply_here = move |cx: &mut App| {
        if cx.has_global::<AgentTriggers>() {
            cx.update_global::<AgentTriggers, _>(|triggers, _| {
                for (agent, change) in here {
                    triggers.apply(&agent, change);
                }
            });
        }
    };
    if there.is_empty() {
        apply_here(cx);
        return then(Ok(()), cx);
    }
    let Some(api) = api else {
        return then(Err(ApiError::DesktopClosed), cx);
    };
    let mut machines: Vec<String> = there
        .iter()
        .filter_map(|(agent, _)| machine_of(agent).map(str::to_string))
        .collect();
    machines.sort();
    machines.dedup();
    for (agent, change) in &there {
        machine_care::show_change(agent, change, cx);
    }
    cx.spawn(async move |cx| {
        let (sent, read) = cx
            .background_executor()
            .spawn(async move {
                let sent = send(&api, &there);
                let read: Vec<_> = machines
                    .into_iter()
                    .map(|machine| (machine_care::read_there(&machine), machine))
                    .collect();
                (sent, read)
            })
            .await;
        cx.update(|cx| {
            for (care, machine) in read {
                match care {
                    Some(care) => machine_care::take(&machine, care, cx),
                    None if sent.is_err() => machine_care::put_back(Some(&machine), cx),
                    // Its next reading brings it.
                    None => {}
                }
            }
            if sent.is_ok() {
                apply_here(cx);
            }
            then(sent, cx);
        });
    })
    .detach();
}
