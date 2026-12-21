//! What "Preparar a máquina" lists (`docs/mockups/
//! provedores-preparar-maquina.html`, screen 2, local), from what is known
//! of the machine: its agents, what it is installing, this Mac's agents,
//! its `gh` and its git name. The sheet draws it; the pill counts it.

use super::machine_agents::{AgentState, MachineAgent, login_command};
use super::machine_audio::AudioStep;
use super::machine_browser::BrowserStep;
use super::machine_prepare::{GitStep, Snapshot, Step, installable};
use super::machine_sign_in::{GitHub, Kind, kind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Done,
    /// Waits on the person (`.ck.todo`).
    Todo,
    /// Nothing to do now (`.ck.skip`).
    Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// The login shown in the app (screen 3).
    SignIn,
    /// The login in a shell of the machine.
    Terminal,
    Install,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The agent, or "github".
    pub id: String,
    pub label: String,
    pub mark: Mark,
    pub detail: String,
    pub action: Option<Action>,
}

/// "A VPS fez sozinha".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Alone {
    /// Labels of the agents there.
    pub installed: Vec<String>,
    pub installing: Vec<(String, String)>,
    /// (id, label, why) of what did not install.
    pub failed: Vec<(String, String, String)>,
    /// Understanding an attached audio, where the machine can.
    pub audio: Option<AudioStep>,
    /// Agents this Mac does not use that the machine installs itself.
    pub others: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checklist {
    pub alone: Alone,
    /// "Só você pode fazer".
    pub yours: Vec<Row>,
    /// "Navegador das tarefas", last of "Só você pode fazer".
    pub browser: Option<BrowserStep>,
    pub git_done: bool,
    pub done: usize,
    pub total: usize,
}

impl Checklist {
    pub fn left(&self) -> usize {
        self.total - self.done
    }
}

fn label_of<'a>(agents: &'a [MachineAgent], id: &'a str) -> &'a str {
    agents
        .iter()
        .find(|agent| agent.id == id)
        .map_or(id, |agent| agent.label.as_str())
}

/// Each agent this Mac uses, GitHub and the git name: what the machine
/// still needs from the person, in this Mac's order.
pub fn checklist(
    machine: &str,
    agents: &[MachineAgent],
    snapshot: &Snapshot,
    mac_uses: &[String],
    github: Option<&GitHub>,
) -> Checklist {
    let step = |id: &str| snapshot.agents.get(id);
    let alone = Alone {
        installed: agents
            .iter()
            .filter(|agent| agent.state != AgentState::NotInstalled)
            .map(|agent| agent.label.clone())
            .collect(),
        installing: snapshot
            .agents
            .iter()
            .filter(|(_, step)| step.running())
            .map(|(id, _)| (id.clone(), label_of(agents, id).to_string()))
            .collect(),
        failed: snapshot
            .agents
            .iter()
            .filter_map(|(id, step)| match step {
                Step::Failed { message }
                    if agents
                        .iter()
                        .any(|a| &a.id == id && a.state == AgentState::NotInstalled) =>
                {
                    Some((
                        id.clone(),
                        label_of(agents, id).to_string(),
                        message.clone(),
                    ))
                }
                _ => None,
            })
            .collect(),
        audio: snapshot.audio.clone(),
        others: agents
            .iter()
            .filter(|agent| {
                agent.state == AgentState::NotInstalled
                    && installable(&agent.id)
                    && !mac_uses.contains(&agent.id)
                    && step(&agent.id).is_none_or(|step| !step.running())
            })
            .map(|agent| agent.id.clone())
            .collect(),
    };
    let mut yours: Vec<Row> = mac_uses
        .iter()
        .filter_map(|id| agents.iter().find(|agent| &agent.id == id))
        .map(|agent| agent_row(machine, agent, step(&agent.id)))
        .collect();
    if let Some(github) = github {
        yours.push(github_row(machine, github));
    }
    let git_done = matches!(
        snapshot.git,
        Some(GitStep::Copied { .. } | GitStep::Kept { .. })
    );
    let audio_done = snapshot.audio == Some(AudioStep::Installed);
    let browser = snapshot.browser.clone();
    let done = yours.iter().filter(|row| row.mark == Mark::Done).count()
        + usize::from(git_done)
        + usize::from(audio_done)
        + usize::from(browser == Some(BrowserStep::Ready));
    let alone_audio = alone.audio.is_some();
    Checklist {
        alone,
        total: yours.len() + 1 + usize::from(alone_audio) + usize::from(browser.is_some()),
        yours,
        browser,
        git_done,
        done,
    }
}

fn agent_row(machine: &str, agent: &MachineAgent, step: Option<&Step>) -> Row {
    let row = |mark, detail: String, action| Row {
        id: agent.id.clone(),
        label: agent.label.clone(),
        mark,
        detail,
        action,
    };
    if step.is_some_and(Step::running) {
        return row(Mark::Skip, "Entra quando terminar de instalar".into(), None);
    }
    match &agent.state {
        AgentState::Ready => row(
            Mark::Done,
            agent
                .signed_in_as
                .clone()
                .unwrap_or_else(|| "Pronto".into()),
            None,
        ),
        AgentState::SignedOut => match kind(&agent.id) {
            Some(Kind::OneTimeCode) => row(
                Mark::Todo,
                "Código de aparelho".into(),
                Some(Action::SignIn),
            ),
            Some(Kind::PastedCode) => row(
                Mark::Todo,
                "Link e código colado".into(),
                Some(Action::SignIn),
            ),
            Some(Kind::Link) => row(
                Mark::Todo,
                "Link no navegador deste Mac".into(),
                Some(Action::SignIn),
            ),
            None if login_command(&agent.id).is_some() => row(
                Mark::Todo,
                format!("Pelo terminal da {machine}"),
                Some(Action::Terminal),
            ),
            None => row(
                Mark::Todo,
                format!("Entre pelo terminal da {machine}"),
                None,
            ),
        },
        AgentState::NotInstalled => {
            let detail = match step {
                Some(Step::Failed { message }) => format!("Não instalou: {message}"),
                _ => format!("Não instalado na {machine}"),
            };
            let action = installable(&agent.id).then_some(Action::Install);
            row(Mark::Todo, detail, action)
        }
        AgentState::Off => row(Mark::Skip, format!("Desligado na {machine}"), None),
        AgentState::Problem(reason) => row(
            Mark::Todo,
            reason.clone(),
            installable(&agent.id).then_some(Action::Install),
        ),
    }
}

fn github_row(machine: &str, github: &GitHub) -> Row {
    let (mark, detail, action) = if github.signed_in {
        let who = github
            .user
            .as_ref()
            .map_or("Conta do GitHub".to_string(), |user| {
                format!("Conta {user}")
            });
        (Mark::Done, who, None)
    } else if github.installed {
        (
            Mark::Todo,
            "Para clonar, fazer push e abrir PR lá".to_string(),
            Some(Action::SignIn),
        )
    } else {
        (
            Mark::Todo,
            format!("Falta o gh na {machine} (instalar pede sudo)"),
            None,
        )
    };
    Row {
        id: "github".into(),
        label: "GitHub".into(),
        mark,
        detail,
        action,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(id: &str, state: AgentState) -> MachineAgent {
        MachineAgent {
            id: id.into(),
            label: id.into(),
            state,
            signed_in_as: None,
        }
    }

    #[test]
    fn counts_what_the_person_still_does_as_the_mockup_does() {
        let agents = vec![
            agent("claude_code", AgentState::Ready),
            agent("codex", AgentState::SignedOut),
            agent("grok", AgentState::SignedOut),
            agent("gemini", AgentState::NotInstalled),
            agent("droid", AgentState::NotInstalled),
        ];
        let mut snapshot = Snapshot::default();
        snapshot.agents.insert("gemini".into(), Step::Installing);
        snapshot.git = Some(GitStep::Copied {
            name: "W".into(),
            email: "w@x".into(),
        });
        let uses = ["claude_code", "codex", "grok", "gemini"].map(String::from);
        let github = GitHub {
            installed: true,
            signed_in: false,
            user: None,
        };
        let list = checklist("VPS", &agents, &snapshot, &uses, Some(&github));
        let marks: Vec<(&str, Mark, Option<Action>)> = list
            .yours
            .iter()
            .map(|row| (row.id.as_str(), row.mark, row.action))
            .collect();
        assert_eq!(
            marks,
            vec![
                ("claude_code", Mark::Done, None),
                ("codex", Mark::Todo, Some(Action::SignIn)),
                ("grok", Mark::Todo, Some(Action::SignIn)),
                ("gemini", Mark::Skip, None),
                ("github", Mark::Todo, Some(Action::SignIn)),
            ]
        );
        // Claude and the git name are done; four rows plus the git name.
        assert_eq!((list.done, list.total, list.left()), (2, 6, 4));
        assert_eq!(
            list.alone.installing,
            vec![("gemini".into(), "gemini".into())]
        );
        // Droid is not used here: "Instalar também".
        assert_eq!(list.alone.others, vec!["droid".to_string()]);
    }

    #[test]
    fn an_older_machine_counts_without_github() {
        let agents = vec![agent("codex", AgentState::Ready)];
        let list = checklist(
            "VPS",
            &agents,
            &Snapshot::default(),
            &["codex".to_string()],
            None,
        );
        assert_eq!((list.done, list.total), (1, 2));
        assert!(!list.git_done);
    }

    #[test]
    fn the_audio_is_one_more_step_where_the_machine_can() {
        let agents = vec![agent("codex", AgentState::Ready)];
        let count = |audio| {
            let snapshot = Snapshot {
                audio,
                ..Snapshot::default()
            };
            let list = checklist("VPS", &agents, &snapshot, &["codex".to_string()], None);
            (list.done, list.total)
        };
        assert_eq!(count(None), (1, 2));
        assert_eq!(count(Some(AudioStep::Missing)), (1, 3));
        assert_eq!(count(Some(AudioStep::Installing { percent: 9 })), (1, 3));
        assert_eq!(count(Some(AudioStep::Installed)), (2, 3));
    }

    #[test]
    fn the_browser_is_one_more_step_where_the_machine_says() {
        let agents = vec![agent("codex", AgentState::Ready)];
        let count = |browser| {
            let snapshot = Snapshot {
                browser,
                ..Snapshot::default()
            };
            let list = checklist("VPS", &agents, &snapshot, &["codex".to_string()], None);
            (list.done, list.total)
        };
        assert_eq!(count(None), (1, 2));
        assert_eq!(count(Some(BrowserStep::NeedsAdmin)), (1, 3));
        assert_eq!(count(Some(BrowserStep::Ready)), (2, 3));
    }
}
