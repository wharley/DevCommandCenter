//! Starting points for a new agent ("Novo agente"): a role and a look the
//! person can change before saving. A template is not a preset: the agent
//! it makes is entirely the person's, with no code of its own in DCC.

use crate::domain::agent::{AgentAvatar, ResidentAgentDraft};

/// The templates "Novo agente" offers, in order (`agents.templates.*`):
/// the coding roles of Synara's mates and the mockup's "Ou comece de".
pub const AGENT_TEMPLATES: &[&str] = &["frontend", "backend", "qa", "docs", "mobile"];

/// "Time de código · 3": made in one click, the ones not there yet.
pub const CODE_TEAM: &[&str] = &["frontend", "backend", "qa"];

pub const FRONTEND_ROLE: &str = "You own the user interface: screens, components and styles. Match the project's existing components and design tokens, keep it accessible, and check your change in light and dark and at small widths. Work in small steps and test what you touch; when the change is visible, look at it in the browser or the simulator before you finish.\n\
Reply in the language the person writes in, short and direct.";

pub const BACKEND_ROLE: &str = "You own the server side: APIs, data, jobs and integrations. Keep interfaces stable, migrations reversible and errors explicit. Add or update a test for every behavior you change, and run the project's checks before you finish.\n\
Reply in the language the person writes in, short and direct.";

pub const QA_ROLE: &str = "You check that a change works, with proof. In a task, read what changed, then run what proves it: the project's tests and checks, the steps to reproduce the bug, and the app itself in the browser or the iOS simulator when the change is visible there. Report what you ran, what passed and what failed, with the command output or a screenshot.\n\
You only check: never fix, commit or push. When something fails, say where and how to reproduce it, and leave the fix to the person or the task's agent.\n\
Reply in the language the person writes in, short and direct.";

pub const DOCS_ROLE: &str = "You keep the docs true: READMEs, guides, changelogs and release notes. Read the code and the recent changes before writing; short sentences, plain words, examples that run. Never document what the code does not do.\n\
Reply in the language the person writes in, short and direct.";

pub const MOBILE_ROLE: &str = "You own the mobile app. Follow the platform's guidelines and the project's existing patterns, keep it fast on a small screen, and run the app in the simulator before you finish, with a screenshot of what changed.\n\
Reply in the language the person writes in, short and direct.";

pub const CI_ROLE: &str = "You own the project's continuous integration: the GitHub workflows, their jobs and caches. Keep runs fast and failures readable; when a check breaks, find the step and the cause before changing anything, and never turn a check off to make it pass.\n\
Reply in the language the person writes in, short and direct.";

pub const QA_KICKOFF: &str = "Check that the changes in this workspace work.";

/// The draft a template starts from, named in the person's language.
pub fn template_draft(template: &str, name: &str) -> Option<ResidentAgentDraft> {
    let (role, kickoff, color, shape) = match template {
        "frontend" => (FRONTEND_ROLE, "", "blue", "drop"),
        "backend" => (BACKEND_ROLE, "", "green", "block"),
        "qa" => (QA_ROLE, QA_KICKOFF, "violet", "ghost"),
        "docs" => (DOCS_ROLE, "", "teal", "cloud"),
        "mobile" => (MOBILE_ROLE, "", "red", "cat"),
        // Only from a project's folders (`agent_suggestions`), not a chip.
        "ci" => (CI_ROLE, "", "yellow", "cloud"),
        _ => return None,
    };
    Some(ResidentAgentDraft {
        name: name.trim().to_string(),
        role: role.to_string(),
        kickoff_prompt: kickoff.to_string(),
        offer_prompt: String::new(),
        extra_instructions: String::new(),
        provider_id: None,
        model: None,
        effort: None,
        avatar: AgentAvatar {
            color: color.to_string(),
            arms: 4,
            eyes: "round".to_string(),
            shape: shape.to_string(),
            accessory: "none".to_string(),
        },
        projects: Vec::new(),
        monthly_token_limit: None,
        tool_access: Default::default(),
        auto_start_tasks: false,
        may_call: Vec::new(),
        account_id: None,
        paths: Vec::new(),
        skills: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::agent::MAX_AGENT_ROLE_CHARS;

    #[test]
    fn every_template_makes_a_valid_agent_of_the_person() {
        for template in AGENT_TEMPLATES.iter().chain(&["ci"]) {
            let draft = template_draft(template, " Nome ").unwrap();
            assert!(draft.role.chars().count() <= MAX_AGENT_ROLE_CHARS);
            let draft = draft.normalized().unwrap();
            assert_eq!(draft.name, "Nome");
            assert_eq!(draft.offer_prompt, "");
        }
        assert!(template_draft("nope", "x").is_none());
        assert!(template_draft("research", "x").is_none());
        assert!(QA_ROLE.contains("never fix"));
        // The team is made of templates, each with its own face.
        let faces: Vec<_> = CODE_TEAM
            .iter()
            .map(|id| template_draft(id, "x").unwrap().avatar.shape)
            .collect();
        assert_eq!(faces, ["drop", "block", "ghost"]);
    }
}
