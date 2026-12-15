//! The team as a task's field and its messages see it: `@` in the field
//! lists it above the files, and an `@Name` the person wrote becomes a link
//! to that agent's conversation. Only a link: nothing goes to the agent and
//! the task's agent reads the plain `@Name`.

use std::sync::Arc;

use dcc_core::domain::agent::AgentAvatar;
use gpui::{App, Global};

use super::agent_mentions::{MentionNames, same_name};
use super::agents::AgentRecord;
use super::prompt::code_ranges;

/// Where a link to an agent's conversation points.
pub const AGENT_LINK: &str = "dcc-agent://";

#[derive(Clone, Debug, PartialEq)]
pub struct TeamMember {
    pub id: String,
    pub name: String,
    pub avatar: AgentAvatar,
    pub preset: Option<String>,
    /// The first line of its role.
    pub role: String,
}

/// Kept by the sidebar each time the roster changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Team(pub Arc<Vec<TeamMember>>);

impl Global for Team {}

impl Team {
    /// Replaces the roster when a name, face or role changed.
    pub fn sync(agents: &[AgentRecord], cx: &mut App) {
        let members: Vec<TeamMember> = agents
            .iter()
            .map(|agent| TeamMember {
                id: agent.id.clone(),
                name: agent.name.clone(),
                avatar: agent.avatar.clone(),
                preset: agent.preset.clone(),
                role: agent.role.lines().next().unwrap_or_default().trim().into(),
            })
            .collect();
        if cx
            .try_global::<Team>()
            .is_some_and(|team| *team.0 == members)
        {
            return;
        }
        cx.set_global(Team(Arc::new(members)));
    }

    pub fn members(cx: &App) -> Arc<Vec<TeamMember>> {
        cx.try_global::<Team>()
            .map(|team| team.0.clone())
            .unwrap_or_default()
    }
}

/// How much of an agent's role a list shows.
const ROLE_CHARS: usize = 80;

/// What a list says an agent does: the Reviewer and the Coordinator in
/// the app's words, any other agent by the start of its role.
pub fn what_it_does(preset: Option<&str>, role: &str, cx: &App) -> gpui::SharedString {
    use crate::i18n::Translate;
    if preset == Some(super::agents::REVIEWER_PRESET) {
        return cx.t("agents.room.mention.reviewer");
    }
    // Its role is the instructions DCC gives it, not a line for people.
    if preset == Some(dcc_core::domain::agent_guide::GUIDE_PRESET) {
        return cx.t("agents.room.mention.guide");
    }
    let role = role.lines().next().unwrap_or_default().trim();
    let mut short: String = role.chars().take(ROLE_CHARS).collect();
    if role.chars().count() > ROLE_CHARS {
        short.push('…');
    }
    short.into()
}

/// The names the field tints, each in its agent's color.
pub fn names(members: &[TeamMember]) -> MentionNames {
    MentionNames::new(
        members
            .iter()
            .map(|member| (member.name.as_str(), member.avatar.color.as_str())),
        crate::agent::avatar_rgb,
    )
}

/// The members whose name starts with `query` (any case), then those that
/// contain it.
pub fn matching(members: &[TeamMember], query: &str) -> Vec<String> {
    let query = query.to_lowercase();
    let (mut starts, mut contains) = (Vec::new(), Vec::new());
    for member in members {
        let name = member.name.to_lowercase();
        if name.starts_with(&query) {
            starts.push(member.id.clone());
        } else if name.contains(&query) {
            contains.push(member.id.clone());
        }
    }
    starts.extend(contains);
    starts
}

/// Markdown where each `@Name` of the team, outside code, is a link to
/// its conversation; the rest stays as written.
pub fn link_agents(text: &str, members: &[TeamMember]) -> String {
    if members.is_empty() || !text.contains('@') {
        return text.to_string();
    }
    let code = code_ranges(text);
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for (range, _) in names(members).find(text) {
        if code
            .iter()
            .any(|(from, to)| range.start >= *from && range.start < *to)
        {
            continue;
        }
        let written = &text[range.start + 1..range.end];
        let Some(member) = members
            .iter()
            .find(|member| same_name(&member.name, written))
        else {
            continue;
        };
        out.push_str(&text[cursor..range.start]);
        let label: String = written
            .chars()
            .flat_map(|c| match c {
                '\\' | '[' | ']' | '*' | '_' | '`' => vec!['\\', c],
                _ => vec![c],
            })
            .collect();
        out.push_str(&format!("[@{label}](<{AGENT_LINK}{}>)", member.id));
        cursor = range.end;
    }
    out.push_str(&text[cursor..]);
    out
}

/// The agent a link points to.
pub fn agent_of_link(target: &str) -> Option<&str> {
    target
        .strip_prefix(AGENT_LINK)
        .map(|id| id.trim_end_matches('/'))
        .filter(|id| !id.is_empty())
}

#[cfg(test)]
pub(crate) fn member_for_tests(id: &str, name: &str, color: &str, role: &str) -> TeamMember {
    TeamMember {
        id: id.into(),
        name: name.into(),
        avatar: AgentAvatar {
            color: color.into(),
            arms: 8,
            eyes: "round".into(),
            shape: "octopus".into(),
            accessory: "none".into(),
        },
        preset: None,
        role: role.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn team() -> Vec<TeamMember> {
        vec![
            member_for_tests("a1", "Backend Checkout", "blue", "APIs"),
            member_for_tests("a2", "Frontend Checkout", "pink", "Telas"),
            member_for_tests("a3", "Revisor", "violet", "Revisa"),
        ]
    }

    #[test]
    fn a_written_name_links_to_its_conversation_by_id() {
        assert_eq!(
            link_agents("confere com o @backend checkout, ok", &team()),
            "confere com o [@backend checkout](<dcc-agent://a1>), ok"
        );
        // Code, an e-mail and a name not on the team stay as written.
        let left = "`@Revisor` e x@Revisor e @Ninguem";
        assert_eq!(link_agents(left, &team()), left);
        assert_eq!(agent_of_link("dcc-agent://a3"), Some("a3"));
        assert_eq!(agent_of_link("https://x"), None);
    }

    #[test]
    fn the_field_lists_who_starts_with_the_query_first() {
        assert_eq!(matching(&team(), "check"), vec!["a1", "a2"]);
        assert_eq!(matching(&team(), "f"), vec!["a2"]);
        assert_eq!(matching(&team(), "r"), vec!["a3", "a2"]);
        assert_eq!(matching(&team(), "").len(), 3);
    }
}
