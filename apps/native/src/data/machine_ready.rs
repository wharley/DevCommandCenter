//! What "Preparar a máquina" lists (`docs/mockups/
//! provedores-preparar-maquina.html`, screen 2, local), from what is known
//! of the machine: its agents, what it is installing, this Mac's agents,
//! its code accounts and its git name. The sheet draws it; the pill counts it.

use super::code_accounts::{HostCard, LoginState, Reaches};
use super::forge_cli::Forge;
use super::machine_agents::{AgentState, MachineAgent, login_command};
use super::machine_audio::AudioStep;
use super::machine_browser::BrowserStep;
use super::machine_prepare::{GitStep, ProgramsStep, Snapshot, Step, installable};
use super::machine_sign_in::{Kind, kind};
use crate::i18n::{say, say_with};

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
    /// The agent.
    pub id: String,
    pub label: String,
    pub mark: Mark,
    pub detail: String,
    pub action: Option<Action>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeAction {
    /// "Levar deste Mac".
    Carry,
    SignIn,
    /// The machine does not reach it: "Contas de código" says more.
    See,
}

/// A host of "Contas de código dos seus projetos".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeRow {
    pub forge: Forge,
    pub host: String,
    pub mark: Mark,
    pub detail: String,
    pub action: Option<CodeAction>,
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
    /// `gh` and `glab`, where the machine installs them.
    pub programs: Option<ProgramsStep>,
    /// Agents this Mac does not use that the machine installs itself.
    pub others: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checklist {
    pub alone: Alone,
    /// "Só você pode fazer".
    pub yours: Vec<Row>,
    /// "Contas de código dos seus projetos".
    pub code: Vec<CodeRow>,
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

/// Each agent this Mac uses, each code host of its projects and the git name: what the machine
/// still needs from the person, in this Mac's order.
pub fn checklist(
    machine: &str,
    agents: &[MachineAgent],
    snapshot: &Snapshot,
    mac_uses: &[String],
    hosts: &[HostCard],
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
        programs: snapshot.programs.clone(),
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
    let yours: Vec<Row> = mac_uses
        .iter()
        .filter_map(|id| agents.iter().find(|agent| &agent.id == id))
        .map(|agent| agent_row(machine, agent, step(&agent.id)))
        .collect();
    let code: Vec<CodeRow> = hosts
        .iter()
        .filter(|card| card.projects > 0)
        .map(|card| code_row(machine, card))
        .collect();
    let git_done = matches!(
        snapshot.git,
        Some(GitStep::Copied { .. } | GitStep::Kept { .. })
    );
    let audio_done = snapshot.audio == Some(AudioStep::Installed);
    let browser = snapshot.browser.clone();
    let programs_done = snapshot.programs == Some(ProgramsStep::Installed);
    let done = yours.iter().filter(|row| row.mark == Mark::Done).count()
        + code.iter().filter(|row| row.mark == Mark::Done).count()
        + usize::from(programs_done)
        + usize::from(git_done)
        + usize::from(audio_done)
        + usize::from(browser == Some(BrowserStep::Ready));
    Checklist {
        total: yours.len()
            + code.len()
            + 1
            + usize::from(alone.audio.is_some())
            + usize::from(alone.programs.is_some())
            + usize::from(browser.is_some()),
        alone,
        yours,
        code,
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
        return row(Mark::Skip, say("machines.ready.afterInstall"), None);
    }
    match &agent.state {
        AgentState::Ready => row(
            Mark::Done,
            agent
                .signed_in_as
                .clone()
                .unwrap_or_else(|| say("machines.providers.ready")),
            None,
        ),
        AgentState::SignedOut => match kind(&agent.id) {
            Some(Kind::OneTimeCode) => row(
                Mark::Todo,
                say("machines.ready.deviceCode"),
                Some(Action::SignIn),
            ),
            Some(Kind::PastedCode) => row(
                Mark::Todo,
                say("machines.ready.linkAndCode"),
                Some(Action::SignIn),
            ),
            Some(Kind::Link) => row(
                Mark::Todo,
                say("machines.ready.linkHere"),
                Some(Action::SignIn),
            ),
            None if login_command(&agent.id).is_some() => row(
                Mark::Todo,
                say_with("machines.ready.byTerminal", &[("machine", &machine)]),
                Some(Action::Terminal),
            ),
            None => row(
                Mark::Todo,
                say_with("machines.ready.useTerminal", &[("machine", &machine)]),
                None,
            ),
        },
        AgentState::NotInstalled => {
            let detail = match step {
                Some(Step::Failed { message }) => {
                    say_with("machines.ready.installFailed", &[("message", &message)])
                }
                _ => say_with("machines.ready.notOnMachine", &[("machine", &machine)]),
            };
            let action = installable(&agent.id).then_some(Action::Install);
            row(Mark::Todo, detail, action)
        }
        AgentState::Off => row(
            Mark::Skip,
            say_with("machines.ready.offThere", &[("machine", &machine)]),
            None,
        ),
        AgentState::Problem(reason) => row(
            Mark::Todo,
            reason.clone(),
            installable(&agent.id).then_some(Action::Install),
        ),
    }
}

fn code_row(machine: &str, card: &HostCard) -> CodeRow {
    let (mark, detail, action) = if card.connected() {
        let who: Vec<String> = card
            .accounts
            .iter()
            .filter(|account| account.state == LoginState::Connected)
            .map(|account| account.name())
            .collect();
        (Mark::Done, who.join(", "), None)
    } else if card.unreachable() {
        (
            Mark::Todo,
            say_with("machines.ready.unreachable", &[("machine", &machine)]),
            Some(CodeAction::See),
        )
    } else {
        let detail = match (card.to_carry, card.projects) {
            (1, _) => say("machines.ready.accountOne"),
            (0, 1) => say("machines.ready.projectOne"),
            (0, n) => say_with("machines.ready.projectMany", &[("n", &n)]),
            (n, _) => say_with("machines.ready.accountMany", &[("n", &n)]),
        };
        // Its reach is still being asked: nothing to click yet.
        let action = (card.reaches != Reaches::Asking).then_some(if card.to_carry > 0 {
            CodeAction::Carry
        } else {
            CodeAction::SignIn
        });
        (Mark::Todo, detail, action)
    };
    CodeRow {
        forge: card.provider,
        host: card.host.clone(),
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

    fn card(host: &str, projects: usize, to_carry: usize, reaches: Reaches) -> HostCard {
        HostCard {
            provider: if host.starts_with("gitlab") {
                Forge::Gitlab
            } else {
                Forge::Github
            },
            host: host.into(),
            accounts: Vec::new(),
            projects,
            reaches,
            to_carry,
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
        let hosts = [
            card("github.com", 2, 2, Reaches::Yes),
            card("gitlab.com", 1, 0, Reaches::Yes),
            card("gitlab.acme.com", 3, 0, Reaches::No { mac: true }),
            // Nobody's project is on it.
            card("git.acme.com", 0, 1, Reaches::Yes),
        ];
        let list = checklist("VPS", &agents, &snapshot, &uses, &hosts);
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
            ]
        );
        let code: Vec<_> = list
            .code
            .iter()
            .map(|row| (row.host.as_str(), row.detail.as_str(), row.action))
            .collect();
        assert_eq!(
            code,
            [
                ("github.com", "2 contas neste Mac", Some(CodeAction::Carry)),
                (
                    "gitlab.com",
                    "1 projeto deste Mac",
                    Some(CodeAction::SignIn)
                ),
                (
                    "gitlab.acme.com",
                    "A VPS não alcança",
                    Some(CodeAction::See)
                ),
            ]
        );
        // Claude and the git name are done; seven rows plus the git name.
        assert_eq!((list.done, list.total, list.left()), (2, 8, 6));
        assert_eq!(
            list.alone.installing,
            vec![("gemini".into(), "gemini".into())]
        );
        // Droid is not used here: "Instalar também".
        assert_eq!(list.alone.others, vec!["droid".to_string()]);
    }

    #[test]
    fn a_connected_host_is_done_and_one_being_asked_waits() {
        let account = |login: &str, state: &str| {
            serde_json::from_value(serde_json::json!({ "provider": "github",
                "host": "github.com", "login": login, "state": state }))
            .unwrap()
        };
        let mut signed_in = card("github.com", 2, 0, Reaches::Yes);
        signed_in.accounts = vec![account("ana", "connected"), account("bia", "expired")];
        let row = code_row("VPS", &signed_in);
        assert_eq!((row.mark, row.detail.as_str()), (Mark::Done, "ana"));
        let asking = code_row("VPS", &card("gitlab.com", 1, 0, Reaches::Asking));
        assert_eq!((asking.mark, asking.action), (Mark::Todo, None));
    }

    #[test]
    fn an_older_machine_counts_without_code_accounts() {
        let agents = vec![agent("codex", AgentState::Ready)];
        let list = checklist(
            "VPS",
            &agents,
            &Snapshot::default(),
            &["codex".to_string()],
            &[],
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
            let list = checklist("VPS", &agents, &snapshot, &["codex".to_string()], &[]);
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
            let list = checklist("VPS", &agents, &snapshot, &["codex".to_string()], &[]);
            (list.done, list.total)
        };
        assert_eq!(count(None), (1, 2));
        assert_eq!(count(Some(BrowserStep::NeedsAdmin)), (1, 3));
        assert_eq!(count(Some(BrowserStep::Ready)), (2, 3));
    }
}
