//! Passing the turn without the person (Tucano's @mention chains), only
//! where the person allowed it: an agent may call some teammates itself
//! (`ResidentAgent::may_call`); when its answer ends with "@Dev …" for one
//! of them, DCC passes it at once with the same message the card would.
//! The Reviewer never joins a chain — it is offered at the end of a task's
//! turn or called by the person. A chain stops after `MAX_CHAIN_STEPS`
//! passes with nobody writing; a message from the person starts it over.
//!
//! When the chain ends — the last agent answers without passing on — what
//! it answered goes back once to the agent the chain started with, so that
//! one closes it with the person (Tucano's `pedir`, where the result returns
//! to who asked). An answer that opened a task waits for it
//! (`agent_chain_tasks`). A return starts nothing, except with the
//! Coordinator: a request for two teammates goes on to the second from
//! there, within the same `MAX_CHAIN_STEPS`.

use super::agent::REVIEWER_PRESET;
use super::agent_chain_work::{prior_work, work_lines, PriorWork};
use super::team_room::{handoff_prompt, HANDOFF_MARK};

pub const MAX_CHAIN_STEPS: u32 = 5;
const STEP_LINE: &str = "Passed on automatically by DCC, chain step ";
const ANSWER_LINE: &str = "Answer passed on: ";
/// The line that marks a chain's result going back to who started it.
const RETURN_LINE: &str = "Returned by DCC at the end of the chain.";
/// How much of the last answer goes back.
const RETURN_CHARS: usize = 12_000;

/// Which step of a chain the turn `prompt` started is; 0 for the person's.
pub fn chain_step(prompt: &str) -> u32 {
    if !prompt.starts_with(HANDOFF_MARK) {
        return 0;
    }
    // A result that came back ends the chain, unless it says how far it got:
    // then who started it may pass what is left.
    let unsaid = if is_return(prompt) {
        MAX_CHAIN_STEPS
    } else {
        0
    };
    prompt
        .lines()
        .find_map(|line| line.strip_prefix(STEP_LINE))
        .and_then(|rest| rest.split_once(" of "))
        .and_then(|(step, _)| step.trim().parse().ok())
        .unwrap_or(unsaid)
}

/// The step the next pass would be, when `to` may be called without the
/// person: `may_call` holds it, it is not the Reviewer, and the chain has
/// room left after the turn that `prompt` started.
pub fn next_step(
    prompt: &str,
    may_call: &[String],
    to_id: &str,
    to_preset: Option<&str>,
) -> Option<u32> {
    let allowed = may_call.iter().any(|id| id == to_id) && to_preset != Some(REVIEWER_PRESET);
    let next = chain_step(prompt) + 1;
    (allowed && next <= MAX_CHAIN_STEPS).then_some(next)
}

/// The message a pass without the person sends: the card's, with the step
/// and the answer it came from (the room shows it was passed).
pub fn auto_handoff_prompt(
    from: &str,
    to: &str,
    request: &str,
    answer: &str,
    answer_key: &str,
    step: u32,
) -> String {
    format!(
        "{}\n\n{STEP_LINE}{step} of {MAX_CHAIN_STEPS}.\n{ANSWER_LINE}{answer_key}",
        handoff_prompt(from, to, request, answer)
    )
}

/// Whether `prompt` is a chain's result going back to who started it.
pub fn is_return(prompt: &str) -> bool {
    prompt.starts_with(HANDOFF_MARK) && prompt.lines().any(|line| line == RETURN_LINE)
}

/// The message that takes the last answer of a chain back to the agent it
/// started with: the room shows its first line as a pass (`from → to`).
/// `step`: how far the chain got, when `to` may pass what is left of the
/// request to another teammate (the Coordinator); none closes it here.
pub fn return_prompt(
    from: &str,
    to: &str,
    answer: &str,
    answer_key: &str,
    step: Option<u32>,
) -> String {
    return_prompt_with_work(from, to, answer, answer_key, step, &[])
}

/// `return_prompt`, carrying the tasks the chain opened (`agent_chain_work`):
/// the Coordinator passes them on with the next part, so it goes where that
/// work is.
pub fn return_prompt_with_work(
    from: &str,
    to: &str,
    answer: &str,
    answer_key: &str,
    step: Option<u32>,
    work: &[PriorWork],
) -> String {
    let said: String = answer.chars().take(RETURN_CHARS).collect();
    let (reached, next) = match step {
        Some(step) => (
            format!("{STEP_LINE}{step} of {MAX_CHAIN_STEPS}.\n"),
            "When the person's request still has a part for another teammate, pass it now: one sentence on what came out, then the @ line saying what to do. DCC sends them this answer whole along with your line, so do not copy it. A part passed now builds on this one: in the same project DCC puts that teammate in this same task, on its branch, so the request ends in one pull request; in another project their task gets this task's branch to work against. Do not wait for a merge. Otherwise close it",
        ),
        None => (String::new(), "Do not pass it on again. Close it"),
    };
    let work = if step.is_some() { work_lines(work) } else { String::new() };
    format!(
        "{HANDOFF_MARK}{from} → {to}: returned\n\n{RETURN_LINE}\n{reached}{work}What you passed on reached {from}, who answered:\n{said}\n\n{next} with the person, in their language, in one to three sentences: what came out of it and what waits on them, if anything. They already see {from}'s answer whole in this conversation, so do not repeat it or promise it. If it adds nothing they need to know, answer exactly {} and nothing else.\n{ANSWER_LINE}{answer_key}",
        super::agent_routine::QUIET_ANSWER
    )
}

/// What goes along when the Coordinator passes the next part from a return:
/// the answer it got, whole, so the second teammate works from it and not
/// from a summary. Empty for any other prompt.
pub fn carried_answer(prompt: &str) -> String {
    let answer = is_return(prompt)
        .then(|| prompt.split_once(" who answered:\n"))
        .flatten()
        .and_then(|(_, rest)| rest.rsplit_once("\n\nWhen the person's request"));
    match (answer, passed_by(prompt)) {
        (Some((answer, _)), Some(from)) => {
            let work = work_lines(&prior_work(prompt));
            let work = if work.is_empty() { work } else { format!("\n\n{work}") };
            format!("\n\nWhat {from} answered before you, whole:\n{answer}{}", work.trim_end())
        }
        _ => String::new(),
    }
}

/// Whether a turn that `prompt` started and that passed nothing on owes a
/// return: it was itself a pass, and not a return.
pub fn owes_return(prompt: &str) -> bool {
    prompt.starts_with(HANDOFF_MARK) && !is_return(prompt)
}

/// The agent that passed `prompt`, by its name in the first line
/// (`↪ Suporte → Dev: …`).
pub fn passed_by(prompt: &str) -> Option<&str> {
    let heading = prompt.strip_prefix(HANDOFF_MARK)?.lines().next()?;
    heading.split_once(" → ").map(|(from, _)| from.trim())
}

/// The answer a pass without the person came from, when `prompt` is one.
pub fn passed_answer(prompt: &str) -> Option<&str> {
    prompt
        .starts_with(HANDOFF_MARK)
        .then(|| {
            prompt
                .lines()
                .rev()
                .find_map(|line| line.strip_prefix(ANSWER_LINE))
        })
        .flatten()
        .map(str::trim)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chain_passes_only_where_allowed_and_stops_after_five() {
        let may = vec!["dev".to_string()];
        assert_eq!(next_step("corrige isso", &may, "dev", None), Some(1));
        assert_eq!(next_step("corrige isso", &may, "qa", None), None);
        assert_eq!(
            next_step("x", &["rev".to_string()], "rev", Some(REVIEWER_PRESET)),
            None,
            "the Reviewer never joins a chain"
        );
        let passed = auto_handoff_prompt("Suporte", "Dev", "@Dev corrigir", "análise", "s:t", 2);
        assert_eq!(chain_step(&passed), 2);
        assert_eq!(passed_answer(&passed), Some("s:t"));
        assert_eq!(next_step(&passed, &may, "dev", None), Some(3));
        let last = auto_handoff_prompt("A", "B", "@B x", "y", "s:t", MAX_CHAIN_STEPS);
        assert_eq!(next_step(&last, &may, "dev", None), None);
        assert_eq!(chain_step("corrige"), 0);
        assert_eq!(passed_answer("corrige"), None);
    }

    #[test]
    fn the_last_answer_goes_back_once_and_starts_nothing() {
        let may = vec!["dev".to_string()];
        let passed = auto_handoff_prompt("Suporte", "Dev", "@Dev corrigir", "análise", "s:t", 1);
        assert!(owes_return(&passed));
        assert_eq!(passed_by(&passed), Some("Suporte"));
        // The person's own message owes nothing: there was no pass.
        assert!(!owes_return("corrige isso"));
        assert_eq!(passed_by("corrige isso"), None);

        let back = return_prompt("Dev", "Suporte", "Abri a tarefa e o PR.", "s-dev:t-9", None);
        // It names the answer it brings, as a pass does (the room groups
        // them by it).
        assert_eq!(passed_answer(&back), Some("s-dev:t-9"));
        assert!(is_return(&back));
        assert!(back.starts_with("↪ Dev → Suporte: returned"));
        assert!(back.contains("Abri a tarefa e o PR."));
        // A return is not a pass to return again, and nothing is passed from it.
        assert!(!owes_return(&back));
        assert_eq!(next_step(&back, &may, "dev", None), None);
        assert!(!is_return(&passed));
        // With the Coordinator the chain goes on from where it was, and
        // still ends.
        let on = return_prompt("Backend", "Coordenador", "Fiz.", "s:t", Some(1));
        assert!(is_return(&on) && !owes_return(&on));
        assert_eq!(next_step(&on, &may, "dev", None), Some(2));
        let end = return_prompt("B", "C", "Fiz.", "s:t", Some(MAX_CHAIN_STEPS));
        assert_eq!(next_step(&end, &may, "dev", None), None);
        // The next teammate gets the answer whole; a chain that closes, or
        // a first pass, carries nothing.
        assert!(carried_answer(&on).ends_with("What Backend answered before you, whole:\nFiz."));
        let passed = format!(
            "{}{}",
            auto_handoff_prompt("Coordenador", "Mobile", "@Mobile tela", "x", "c:c", 2),
            carried_answer(&on)
        );
        assert!(owes_return(&passed) && chain_step(&passed) == 2);
        assert_eq!(passed_answer(&passed), Some("c:c"));
        assert_eq!(
            carried_answer(&return_prompt("B", "C", "Fiz.", "s:t", None)),
            ""
        );
        assert_eq!(carried_answer(&passed), "");
        // The tasks the chain opened go back with the Coordinator's return
        // and on with its next pass, for DCC to read there.
        let task = PriorWork {
            task_id: "w-1".into(),
            project_id: "p-loja".into(),
            branch: "cupom".into(),
            by: "Backend".into(),
            folder: "/wt/w-1".into(),
        };
        let on = return_prompt_with_work("Backend", "Coordenador", "Fiz.", "s:t", Some(1), &[task.clone()]);
        assert_eq!(prior_work(&on), vec![task.clone()]);
        assert!(carried_answer(&on).contains("Fiz."));
        assert_eq!(prior_work(&carried_answer(&on)), vec![task.clone()]);
        assert!(!on.contains("waits for the merge"));
        // Closing with no next step carries none.
        let closed = return_prompt_with_work("B", "C", "Fiz.", "s:t", None, &[task]);
        assert!(prior_work(&closed).is_empty());
        // A long answer goes back cut.
        let long = return_prompt("Dev", "Suporte", &"a".repeat(20_000), "s:t", None);
        assert!(long.chars().count() < 13_000);
    }
}
