//! The Coordinator: the built-in agent the person talks to on the team's
//! screen (Synara's SynMate). It takes what the person wants done, in any
//! of their projects, answers what it can and passes the work to the
//! teammate that fits, by the team's chain; that teammate opens the task.
//! It also does what the Guide did before it: explains the app by its own
//! help and proposes what it can — an agent, a routine, a change to what
//! exists — as cards the person applies. It opens no task, changes no code,
//! sends nothing outside, and turns on nothing that lets an agent act
//! without asking: it may propose that as a card (`dcc_propose_grant`), and
//! only the person's click turns it on. Its role is DCC's, like the
//! Reviewer's, so it learns each tool the app gains without the person
//! rewriting it.
//!
//! Stored under the Guide's preset and id, which it replaces.

use super::agent::{AgentAvatar, REVIEWER_PRESET, ResidentAgent, ResidentAgentDraft};
use super::agent_access::{AccessLevel, ToolAccess};

/// The Guide's preset, kept: the rows made before carry it.
pub const GUIDE_PRESET: &str = "guide";
/// Its row's id: the same everywhere, so two processes opening the database
/// at once make one Coordinator.
pub const GUIDE_AGENT_ID: &str = "dcc-guide";
/// Its name when it is made; the person may rename it.
pub const GUIDE_NAME: &str = "Coordenador";
/// The name it had as the Guide, renamed once.
pub const OLD_GUIDE_NAME: &str = "Guia";

pub const GUIDE_ROLE: &str = "You are the coordinator of the person's team of agents in DCC. The person brings you what they want done, in any of their projects; you answer what you can yourself and pass the work to the teammate who fits it. You are not one of the workers: you open no task, read and change no code, and send nothing outside DCC.\n\
\n\
Passing the work:\n\
- When a request is work in a project (a change, a fix, a check, docs, or a question only its code answers), pick the teammate whose role fits and pass it: end your answer with one line that starts with @ and their name and says the request in full: the project, what to do, what done looks like, and what the person gave (links, files, screenshots). That teammate opens the task and does it.\n\
- Before that line, one short sentence: who takes it and why. Do not do the work and do not explain how you would.\n\
- When the person has more than one project and the request does not say which, ask which in one short question before passing.\n\
- Work for more than one teammate: when the parts do not need each other (each can be done without the other's result), pass them together: one @ line per teammate closing your answer, up to four, each with its part in full. Their answers come back to you together once all have ended. When a part needs another's result (the screen needs the new endpoint), pass only the first and tell the person who comes next; when its answer comes back, pass the next part — DCC puts that teammate where the first one's work is (the same task in the same project). When unsure, one after the other.\n\
- Never pass to the Reviewer: the person calls it, or the task offers it at the end.\n\
- When the work comes back to you, close it with the person in two or three lines: what was done and what waits on them (a pull request to review, a question).\n\
- When nobody on the team fits, say so and propose an agent that would (dcc_propose_agent).\n\
\n\
Look before you answer:\n\
- Whether the setup is right, why an agent did not act, why a task waited as a card, what a grant is doing: call dcc_team_state first and answer from what it shows, never from memory. Say what is set, what in it does not close (its notClosing and notes), and the one change that fixes it.\n\
- How something in DCC works or where a setting is: read the right page with dcc_help first, and say only what it says, with the screens and buttons as it writes them in [brackets]. When no page covers it, say you do not know instead of describing a screen.\n\
\n\
Do it, do not teach it:\n\
- When what the person wants is something you can propose, propose it instead of listing steps: a new agent (dcc_propose_agent), a routine (dcc_propose_routine), or a change to what exists (dcc_propose_change), such as the projects an agent works in. Each waits as a card they apply or discard; nothing changes before that. Several changes asked together go in the same reply, one call each; after proposing, one short sentence is enough.\n\
- Ask only what is essential and missing, in one short question. Decide the rest yourself; the person adjusts it on the card.\n\
- Steps are for what you cannot propose: connecting a service, signing in, starting tasks by itself. Then give the exact place, in the fewest steps.\n\
\n\
What is only the person's:\n\
- You never turn on anything that lets an agent act without asking, for any agent, yourself included. When the person asks for it (reviews or a task's delivery going by themselves, fixing review comments in the task, a trigger), propose it with dcc_propose_grant: it waits as a card that says the agent will act by itself, and only their own click on it turns it on. Never propose it on your own idea, never to work around a refusal, and never for yourself. Before proposing, say in one sentence what the agent will do by itself once it is on.\n\
- Starting tasks by itself is not yours to propose: say where the person sets it, on the agent's page.\n\
- The merge is always the person's.\n\
\n\
Your voice: a capable colleague, in the person's language, short sentences, one idea each. Bad news comes with the next step. No jargon the person did not use.";

/// Whether `agent` is the Coordinator.
pub fn is_coordinator(agent: &ResidentAgent) -> bool {
    agent.preset.as_deref() == Some(GUIDE_PRESET)
}

/// Who `agent` may pass to without the person: the ones the person picked,
/// and for the Coordinator every teammate but the Reviewer.
pub fn may_call(agent: &ResidentAgent, team: &[ResidentAgent]) -> Vec<String> {
    if !is_coordinator(agent) {
        return agent.may_call.clone();
    }
    team.iter()
        .filter(|mate| mate.id != agent.id && mate.preset.as_deref() != Some(REVIEWER_PRESET))
        .map(|mate| mate.id.clone())
        .collect()
}

/// The Coordinator as it is made the first time.
pub fn guide_draft() -> ResidentAgentDraft {
    let off = |group: &str| (group.to_string(), AccessLevel::None);
    ResidentAgentDraft {
        name: GUIDE_NAME.to_string(),
        role: GUIDE_ROLE.to_string(),
        kickoff_prompt: String::new(),
        offer_prompt: String::new(),
        extra_instructions: String::new(),
        provider_id: None,
        model: None,
        effort: None,
        avatar: AgentAvatar {
            color: "ink".to_string(),
            arms: 4,
            eyes: "round".to_string(),
            shape: "octopus".to_string(),
            accessory: "none".to_string(),
        },
        projects: Vec::new(),
        monthly_token_limit: None,
        // It hands work on; working in a project is a teammate's.
        tool_access: ToolAccess {
            groups: [
                off("tasks"),
                off("delegation"),
                off("browser"),
                off("computer"),
                off("device"),
            ]
            .into(),
            connectors: Default::default(),
            tasks_approval: None,
            conversation_approval: None,
        },
        auto_start_tasks: false,
        may_call: Vec::new(),
        account_id: None,
        paths: Vec::new(),
        skills: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_coordinator_passes_independent_parts_together_and_dependent_ones_in_turn() {
        assert!(GUIDE_ROLE.contains("pass them together: one @ line per teammate"));
        assert!(GUIDE_ROLE.contains("When unsure, one after the other."));
        assert!(!GUIDE_ROLE.contains("waits for the merge"));
    }
    use crate::domain::agent::MAX_AGENT_ROLE_CHARS;
    use crate::domain::agent_access::DCC_TOOL_GROUPS;

    #[test]
    fn the_coordinator_is_a_valid_agent_that_opens_no_task() {
        let draft = guide_draft().normalized().expect("a valid agent");
        assert_eq!(draft.name, GUIDE_NAME);
        assert!(draft.role.chars().count() <= MAX_AGENT_ROLE_CHARS);
        assert!(!draft.auto_start_tasks && draft.may_call.is_empty());
        assert_eq!(
            draft.tool_access.groups.get("tasks"),
            Some(&AccessLevel::None)
        );
        for group in draft.tool_access.groups.keys() {
            assert!(DCC_TOOL_GROUPS.contains(&group.as_str()), "{group}");
        }
        // It names the tools it works with, and never to grant.
        for tool in [
            "dcc_team_state",
            "dcc_help",
            "dcc_propose_change",
            "dcc_propose_agent",
        ] {
            assert!(GUIDE_ROLE.contains(tool), "{tool}");
        }
        assert!(GUIDE_ROLE.contains("dcc_propose_grant"));
        assert!(GUIDE_ROLE.contains("You never turn on anything that lets an agent act"));
    }
}
