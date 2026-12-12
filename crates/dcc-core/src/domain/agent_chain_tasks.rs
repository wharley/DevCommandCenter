//! When a chain's answer is the work of a task: the agent passed to opens
//! one and says so, but the chain is not over until the task ends. The
//! return (`agent_chain::return_prompt`) waits for it, and goes from the
//! turn where that agent tells what the task did.

use super::agent_chain::owes_return;
use super::team_room::HANDOFF_MARK;
use super::team_room_lines::reported_tasks;

const DCC_TURN_PREFIX: &str = "[DCC] ";

/// A task opened from the conversation, as the chain sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainTask {
    pub id: String,
    /// The turn of the conversation that opened it.
    pub opened_in: Option<String>,
    /// Started, and its answer has not come back yet.
    pub unfinished: bool,
}

/// The pass that the end of turn `turn` answers, when it owes a return: the
/// turn's own, or the one that opened the task whose status started it.
/// None while a task of that pass still works, and once the person wrote to
/// the agent since: from there on it is theirs.
///
/// `turns`: the conversation's turns, oldest first, as (id, prompt).
pub fn owed_pass<'a>(
    turns: &[(&str, &'a str)],
    turn: &str,
    tasks: &[ChainTask],
) -> Option<&'a str> {
    let now = turns.iter().position(|(id, _)| *id == turn)?;
    let opened = |task: &ChainTask| {
        let from = task.opened_in.as_deref()?;
        turns.iter().position(|(id, _)| *id == from)
    };
    let prompt = turns[now].1;
    let pass = if owes_return(prompt) {
        now
    } else {
        let reported = reported_tasks(prompt);
        tasks
            .iter()
            .filter(|task| reported.contains(&task.id))
            .find_map(opened)?
    };
    let working = tasks
        .iter()
        .any(|task| task.unfinished && opened(task) == Some(pass));
    let person_wrote = turns
        .get(pass + 1..=now)
        .unwrap_or_default()
        .iter()
        .any(|(_, prompt)| {
            !prompt.starts_with(HANDOFF_MARK) && !prompt.starts_with(DCC_TURN_PREFIX)
        });
    (owes_return(turns[pass].1) && !working && !person_wrote).then_some(turns[pass].1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::agent_chain::{auto_handoff_prompt, return_prompt};

    const STATUS: &str = "[DCC] Task \"Telas\" ended a turn — Codex (task t-1).\n\nSão 11.";

    fn task(unfinished: bool) -> ChainTask {
        ChainTask {
            id: "t-1".into(),
            opened_in: Some("m-1".into()),
            unfinished,
        }
    }

    fn pass() -> String {
        auto_handoff_prompt("Coordenador", "Mobile", "@Mobile telas", "x", "c:c-1", 1)
    }

    #[test]
    fn the_return_waits_for_the_task_and_goes_when_it_ends() {
        let pass = pass();
        let opening = [("m-1", pass.as_str())];
        assert_eq!(owed_pass(&opening, "m-1", &[task(true)]), None);
        let ended = [("m-1", pass.as_str()), ("m-2", STATUS)];
        assert_eq!(
            owed_pass(&ended, "m-2", &[task(false)]),
            Some(pass.as_str())
        );
        // Sent back to work from that same turn: still not over.
        assert_eq!(owed_pass(&ended, "m-2", &[task(true)]), None);
    }

    #[test]
    fn an_answer_without_a_task_goes_back_at_once() {
        let pass = pass();
        let turns = [("m-1", pass.as_str())];
        assert_eq!(owed_pass(&turns, "m-1", &[]), Some(pass.as_str()));
    }

    #[test]
    fn nothing_goes_back_for_what_the_person_asked() {
        // Asked straight to the agent.
        let asked = [("m-1", "liste as telas"), ("m-2", STATUS)];
        assert_eq!(owed_pass(&asked, "m-1", &[task(true)]), None);
        assert_eq!(owed_pass(&asked, "m-2", &[task(false)]), None);
        // Taken over by the person after the pass.
        let pass = pass();
        let taken = [
            ("m-1", pass.as_str()),
            ("m-2", "e os modais?"),
            ("m-3", STATUS),
        ];
        assert_eq!(owed_pass(&taken, "m-3", &[task(false)]), None);
        // A return owes none, whoever it reached.
        let back = return_prompt("Mobile", "Coordenador", "São 11.", "m:m-2", Some(1));
        assert_eq!(owed_pass(&[("c-2", back.as_str())], "c-2", &[]), None);
    }
}
