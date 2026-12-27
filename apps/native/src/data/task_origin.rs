//! A task's origin as the app reads it (`dcc_core::domain::task_origin`):
//! from the computer the task lives on, once when the task (or its pull request)
//! shows. A task the person made has none.

use dcc_core::domain::slack_thread::SlackThread;
use dcc_core::domain::task_origin::{Started, TaskOrigin};
use dcc_server::task_origin::TaskCameFrom;

use super::agent_place::on_machine;
use super::conversation_source::Source;
use super::desktop_api::encode;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OriginRead {
    /// No steps: no agent opened it.
    pub origin: TaskOrigin,
    /// The Slack thread it came from, pasted into its first message or the
    /// one its origin started with; read only for the task's own line.
    pub thread: Option<SlackThread>,
}

/// The origin of task `workspace_id`, when an agent opened it. An error is
/// not "none": its machine did not answer.
pub fn read(workspace_id: &str) -> anyhow::Result<Option<OriginRead>> {
    Ok(came_from(workspace_id)?.origin.map(|origin| OriginRead {
        origin,
        thread: None,
    }))
}

/// The origin and the Slack thread of task `workspace_id`; none when it
/// has neither. An error is not "none", as in `read`.
pub fn read_task(workspace_id: &str) -> anyhow::Result<Option<OriginRead>> {
    let TaskCameFrom { origin, thread } = came_from(workspace_id)?;
    if origin.is_none() && thread.is_none() {
        return Ok(None);
    }
    Ok(Some(OriginRead {
        origin: origin.unwrap_or_default(),
        thread,
    }))
}

/// Asked of the computer the task lives on.
fn came_from(task: &str) -> anyhow::Result<TaskCameFrom> {
    let db = super::loader::database_path();
    match Source::of(&db, task) {
        Source::Here(db) => dcc_server::task_origin::read(&db, task).map_err(anyhow::Error::msg),
        Source::Machine { machine, ask } => {
            let said = ask(&format!("/api/v1/tasks/{}/origin", encode(task)))?;
            Ok(from_machine(&machine, serde_json::from_value(said)?))
        }
    }
}

/// A machine names its agents by their ids there.
fn from_machine(machine: &str, mut read: TaskCameFrom) -> TaskCameFrom {
    for step in read.origin.iter_mut().flat_map(|origin| &mut origin.steps) {
        step.agent_id = on_machine(machine, &step.agent_id);
    }
    read
}

/// One row of the chain, as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainRow {
    pub icon: &'static str,
    /// The text key and what it takes.
    pub title: (&'static str, Vec<(&'static str, String)>),
    /// The words under it (an excerpt), if any.
    pub detail: String,
    pub at: String,
    /// The agent whose conversation it happened in, when a click can go
    /// there.
    pub place: Option<String>,
    pub link: Option<String>,
}

/// The chain as rows, oldest first, ending at the agent that opened the
/// task.
pub fn rows(origin: &TaskOrigin) -> Vec<ChainRow> {
    let mut rows = Vec::new();
    for step in &origin.steps {
        let place = Some(step.agent_id.clone());
        let agent = ("agent", step.agent.clone());
        match &step.started {
            Started::Person { excerpt } => rows.push(ChainRow {
                icon: "message-square",
                title: ("origin.row.person", vec![agent]),
                detail: excerpt.clone(),
                at: step.at.clone(),
                place,
                link: None,
            }),
            Started::Routine { request } => rows.push(ChainRow {
                icon: "history",
                title: ("origin.row.routine", vec![agent]),
                detail: request.clone(),
                at: step.at.clone(),
                place,
                link: None,
            }),
            Started::Event { line } => rows.push(ChainRow {
                icon: "zap",
                title: ("origin.row.event", vec![agent]),
                detail: line.clone(),
                at: step.at.clone(),
                place,
                link: None,
            }),
            Started::Passed { from, to, request } => rows.push(ChainRow {
                icon: "corner-up-right",
                title: (
                    "origin.row.passed",
                    vec![("from", from.clone()), ("to", to.clone())],
                ),
                detail: request.clone(),
                at: step.at.clone(),
                place,
                link: None,
            }),
        }
    }
    if let Some(last) = origin.steps.last() {
        rows.push(ChainRow {
            icon: "git-fork",
            title: ("origin.row.opened", vec![("agent", last.agent.clone())]),
            detail: String::new(),
            at: origin.opened_at.clone(),
            place: None,
            link: None,
        });
    }
    rows
}

/// The closed line's end: where it all started ("pedido seu", "rotina"),
/// as a text key and what it takes.
pub fn start_label(origin: &TaskOrigin) -> Option<(&'static str, Vec<(&'static str, String)>)> {
    Some(match &origin.steps.first()?.started {
        Started::Person { .. } => ("origin.from.person", Vec::new()),
        Started::Routine { .. } => ("origin.from.routine", Vec::new()),
        Started::Event { .. } => ("origin.from.event", Vec::new()),
        // Followed back as far as it goes: the teammate that passed it.
        Started::Passed { from, .. } => ("origin.from.passed", vec![("from", from.clone())]),
    })
}

/// The line on top of the task (Compozy): "Pedido pelo Coordenador, da sua
/// conversa às 14:02 · Abrir conversa".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// The agent that asked for the task: the teammate that passed it, or
    /// the one that opened it from its own conversation.
    pub by: String,
    /// Its id, when the chain says it (a click opens its conversation).
    pub by_id: Option<String>,
    /// Where it all started, as a text key; none when the chain goes no
    /// further back than a teammate.
    pub start: Option<&'static str>,
    /// When it started.
    pub at: String,
}

/// Who asked for the task, and where it started.
pub fn asked(origin: &TaskOrigin) -> Option<Asked> {
    let last = origin.steps.last()?;
    let (by, by_id) = match &last.started {
        Started::Passed { from, .. } => {
            let before = origin
                .steps
                .len()
                .checked_sub(2)
                .map(|at| &origin.steps[at]);
            let id = before
                .filter(|step| &step.agent == from)
                .map(|step| step.agent_id.clone());
            (from.clone(), id)
        }
        _ => (last.agent.clone(), Some(last.agent_id.clone())),
    };
    let first = origin.steps.first()?;
    let start = match &first.started {
        Started::Person { .. } => Some("origin.asked.person"),
        Started::Routine { .. } => Some("origin.asked.routine"),
        Started::Event { .. } => Some("origin.asked.event"),
        Started::Passed { .. } => None,
    };
    Some(Asked {
        by,
        by_id,
        start,
        at: first.at.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::task_origin::OriginStep;

    fn step(agent: &str, started: Started) -> OriginStep {
        OriginStep {
            started,
            agent_id: agent.to_lowercase(),
            agent: agent.into(),
            session_id: format!("s-{agent}"),
            at: "2026-11-14T09:15:00Z".into(),
        }
    }

    #[test]
    fn the_chain_reads_from_the_message_to_the_task() {
        let origin = TaskOrigin {
            steps: vec![
                step(
                    "Suporte",
                    Started::Person {
                        excerpt: "o CEP não calcula frete".into(),
                    },
                ),
                step(
                    "Dev",
                    Started::Passed {
                        from: "Suporte".into(),
                        to: "Dev".into(),
                        request: "corrige o CEP".into(),
                    },
                ),
            ],
            opened_at: "2026-11-14T09:17:00Z".into(),
        };
        let rows = rows(&origin);
        let keys: Vec<&str> = rows.iter().map(|row| row.title.0).collect();
        assert_eq!(
            keys,
            [
                "origin.row.person",
                "origin.row.passed",
                "origin.row.opened"
            ]
        );
        assert_eq!(rows[0].place.as_deref(), Some("suporte"));
        assert_eq!(rows[1].place.as_deref(), Some("dev"));
        assert_eq!(rows[2].at, "2026-11-14T09:17:00Z");
        assert_eq!(start_label(&origin).unwrap().0, "origin.from.person");
        // What the person asked is one row and the task.
        let asked = TaskOrigin {
            steps: vec![step(
                "Dev",
                Started::Person {
                    excerpt: "corrige".into(),
                },
            )],
            opened_at: String::new(),
        };
        assert_eq!(super::rows(&asked).len(), 2);
        assert_eq!(start_label(&asked).unwrap().0, "origin.from.person");
        assert_eq!(start_label(&TaskOrigin::default()), None);
    }

    #[test]
    fn an_origin_read_from_a_machine_names_the_agents_that_live_there() {
        let excerpt = String::new();
        let read = from_machine(
            "vps",
            TaskCameFrom {
                origin: Some(TaskOrigin {
                    steps: vec![step("Coordenador", Started::Person { excerpt })],
                    opened_at: String::new(),
                }),
                thread: None,
            },
        );
        let asked = asked(&read.origin.unwrap()).unwrap();
        assert_eq!(asked.by_id.as_deref(), Some("coordenador@vps"));
    }

    #[test]
    fn the_task_says_who_asked_for_it() {
        // The person asked Suporte, Suporte passed it to Dev: Suporte asked.
        let passed = TaskOrigin {
            steps: vec![
                step(
                    "Suporte",
                    Started::Person {
                        excerpt: "o CEP não calcula frete".into(),
                    },
                ),
                step(
                    "Dev",
                    Started::Passed {
                        from: "Suporte".into(),
                        to: "Dev".into(),
                        request: "corrige o CEP".into(),
                    },
                ),
            ],
            opened_at: String::new(),
        };
        let line = asked(&passed).unwrap();
        assert_eq!(line.by, "Suporte");
        assert_eq!(line.by_id.as_deref(), Some("suporte"));
        assert_eq!(line.start, Some("origin.asked.person"));
        assert_eq!(line.at, "2026-11-14T09:15:00Z");
        // Dev opened it from a routine of its own.
        let routine = TaskOrigin {
            steps: vec![step(
                "Dev",
                Started::Routine {
                    request: "olha os PRs".into(),
                },
            )],
            opened_at: String::new(),
        };
        let line = asked(&routine).unwrap();
        assert_eq!(
            (line.by.as_str(), line.start),
            ("Dev", Some("origin.asked.routine"))
        );
        // The chain stops at a teammate whose turn is not there: no start,
        // and no conversation to open.
        let cut = TaskOrigin {
            steps: vec![step(
                "Dev",
                Started::Passed {
                    from: "Suporte".into(),
                    to: "Dev".into(),
                    request: String::new(),
                },
            )],
            opened_at: String::new(),
        };
        let line = asked(&cut).unwrap();
        assert_eq!((line.by_id, line.start), (None, None));
        assert_eq!(asked(&TaskOrigin::default()), None);
    }
}
