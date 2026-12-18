//! Where a task an agent opened came from, read back from what DCC already
//! records — no id of its own: the task is the identifier. A task opened
//! with `dcc_open_task` has a delegation record naming the agent's
//! conversation and the turn that asked; that turn's prompt says what
//! started it: the person's message, a teammate that passed it on
//! (`↪ Suporte → Dev: …`, followed back to the teammate's own turn), a
//! routine, or another event DCC woke the agent with. The
//! steps come out oldest first, ending at the agent that opened the task.

use serde::{Deserialize, Serialize};

use super::agent_routine::routine_request;
use super::team_room::{handoff_heading, HANDOFF_MARK};

/// How far a pass is followed back.
pub const MAX_PASSES: usize = 5;
const EXCERPT_CHARS: usize = 160;

/// What started a turn, as its prompt reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Started {
    Routine {
        request: String,
    },
    /// A teammate passed it on.
    Passed {
        from: String,
        to: String,
        request: String,
    },
    /// Something else DCC woke the agent with (a trigger, a status).
    Event {
        line: String,
    },
    /// The person wrote it.
    Person {
        excerpt: String,
    },
}

/// One step of a task's origin, oldest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OriginStep {
    pub started: Started,
    /// The agent whose turn it was, and where.
    pub agent_id: String,
    pub agent: String,
    pub session_id: String,
    pub at: String,
}

/// A task's origin: the turns that led to it, and the agent that opened it
/// (the last step's).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskOrigin {
    pub steps: Vec<OriginStep>,
    /// When the task was opened.
    pub opened_at: String,
}

/// `text` with the credentials of any address in it left out
/// (`scheme://user:secret@host` reads `scheme://…@host`): an excerpt is
/// shown on the task's head and told to an agent, where a database address
/// pasted in a request has no business.
pub fn without_credentials(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        // The authority ends at the first `/`, space or quote.
        let end = after
            .find(|c: char| c == '/' || c.is_whitespace() || c == '"' || c == '\'')
            .unwrap_or(after.len());
        match after[..end].rfind('@') {
            Some(user_end) => {
                out.push('…');
                rest = &after[user_end..];
            }
            None => rest = after,
        }
    }
    out.push_str(rest);
    out
}

fn excerpt(text: &str) -> String {
    let text = without_credentials(text);
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= EXCERPT_CHARS {
        return flat;
    }
    let cut: String = flat.chars().take(EXCERPT_CHARS).collect();
    format!("{}…", cut.trim_end())
}

/// What started the turn `prompt` opened.
pub fn started(prompt: &str) -> Started {
    if let Some(request) = routine_request(prompt) {
        return Started::Routine {
            request: excerpt(request),
        };
    }
    if let Some(heading) = handoff_heading(prompt) {
        let rest = heading.trim_start_matches(HANDOFF_MARK);
        if let Some((from, rest)) = rest.split_once(" → ") {
            let (to, request) = rest.split_once(": ").unwrap_or((rest, ""));
            return Started::Passed {
                from: from.trim().to_string(),
                to: to.trim().to_string(),
                request: excerpt(request),
            };
        }
    }
    if prompt.starts_with("[DCC]") {
        return Started::Event {
            line: excerpt(prompt.lines().next().unwrap_or_default()),
        };
    }
    Started::Person {
        excerpt: excerpt(prompt),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::team_room::handoff_prompt;

    #[test]
    fn a_pass_a_routine_an_event_and_the_person_are_told_apart() {
        let passed = handoff_prompt("Suporte", "Dev", "corrige o CEP", "O campo não valida.");
        assert_eq!(
            started(&passed),
            Started::Passed {
                from: "Suporte".into(),
                to: "Dev".into(),
                request: "corrige o CEP".into(),
            }
        );
        assert_eq!(
            started("[DCC] Routine (09:00): resumo dos PRs\n\nThis is a routine…"),
            Started::Routine {
                request: "resumo dos PRs".into()
            }
        );
        assert_eq!(
            started("[DCC] Task \"x\" ended a turn\nmore"),
            Started::Event {
                line: "[DCC] Task \"x\" ended a turn".into()
            }
        );
        assert_eq!(
            started("corrige o   login\npor favor"),
            Started::Person {
                excerpt: "corrige o login por favor".into()
            }
        );
        // An address pasted with its password is shown without it.
        match started(
            "olha o banco postgresql://ana:s3gr3do@127.0.0.1:5544/production?x=1 por favor",
        ) {
            Started::Person { excerpt } => {
                assert_eq!(
                    excerpt,
                    "olha o banco postgresql://…@127.0.0.1:5544/production?x=1 por favor"
                );
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            without_credentials("https://acme.slack.com/p1"),
            "https://acme.slack.com/p1"
        );
        assert_eq!(
            without_credentials("a://u@h b://x:y@z/p"),
            "a://…@h b://…@z/p"
        );
        // A long message is cut.
        match started(&"a".repeat(400)) {
            Started::Person { excerpt } => assert_eq!(excerpt.chars().count(), EXCERPT_CHARS + 1),
            other => panic!("{other:?}"),
        }
    }
}
