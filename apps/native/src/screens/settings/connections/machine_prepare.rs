//! "Preparar a máquina", first slice (`docs/mockups/
//! provedores-preparar-maquina.html`, local): once a machine is read online,
//! it is asked, once per opening of the app, to install on its own the
//! agents this Mac uses that it lacks and to take this Mac's git name and
//! e-mail. While it installs, the page follows it and the agents are read
//! again as each one ends; "Instalar" on a row asks the machine the same.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui::Context;

use super::super::Settings;
use crate::data::machine_agents::MachineAgent;
use crate::data::machine_audio::{AudioStep, comes_with};
use crate::data::machine_browser::BrowserStep;
use crate::data::machine_prepare::{
    Extras, ProgramsStep, Snapshot, Step, mac_git_identity, uses, wanted,
};

const POLL: Duration = Duration::from_secs(3);

/// What each machine said of its preparation since the app opened.
#[derive(Default)]
pub(in crate::screens::settings) struct Prepares {
    by_machine: HashMap<String, Prepared>,
    /// Machines already asked on their own this time.
    asked: HashSet<String>,
    /// Machines being followed.
    following: HashSet<String>,
    /// The agents this Mac uses and its git name and e-mail, read once.
    pub(in crate::screens::settings) mac_uses: Option<Vec<String>>,
    pub(super) mac_git: Option<(String, String)>,
}

#[derive(Clone, Default)]
struct Prepared {
    snapshot: Snapshot,
    /// `false` once the machine's DCC did not answer it (older than this).
    unsupported: bool,
}

impl Settings {
    /// The machine's step for this agent, when it was asked to install it.
    pub(in crate::screens::settings) fn prepare_step(
        &self,
        machine_id: &str,
        agent_id: &str,
    ) -> Option<&Step> {
        self.connections
            .machines
            .prepare
            .by_machine
            .get(machine_id)?
            .snapshot
            .agents
            .get(agent_id)
    }

    /// What the machine said of its preparation.
    pub(in crate::screens::settings) fn prepare_snapshot(&self, machine_id: &str) -> Snapshot {
        self.connections
            .machines
            .prepare
            .by_machine
            .get(machine_id)
            .map(|prepared| prepared.snapshot.clone())
            .unwrap_or_default()
    }

    /// "Mudar" saved the machine's git name.
    pub(super) fn set_prepare_git(
        &mut self,
        machine_id: &str,
        git: crate::data::machine_prepare::GitStep,
    ) {
        self.connections
            .machines
            .prepare
            .by_machine
            .entry(machine_id.to_string())
            .or_default()
            .snapshot
            .git = Some(git);
    }

    /// "Liberar" ended: the row turns done without waiting for a read.
    pub(super) fn set_prepare_browser(
        &mut self,
        machine_id: &str,
        step: crate::data::machine_browser::BrowserStep,
    ) {
        self.connections
            .machines
            .prepare
            .by_machine
            .entry(machine_id.to_string())
            .or_default()
            .snapshot
            .browser = Some(step);
    }

    /// Whether this machine's DCC installs agents itself (unknown counts as
    /// yes until it fails to answer).
    pub(in crate::screens::settings) fn machine_installs_itself(&self, machine_id: &str) -> bool {
        !self
            .connections
            .machines
            .prepare
            .by_machine
            .get(machine_id)
            .is_some_and(|prepared| prepared.unsupported)
    }

    /// Asked once per opening of the app, right after its agents are read.
    pub(super) fn auto_prepare(
        &mut self,
        machine_id: &str,
        agents: &[MachineAgent],
        cx: &mut Context<Self>,
    ) {
        if !self
            .connections
            .machines
            .prepare
            .asked
            .insert(machine_id.to_string())
        {
            return;
        }
        let Some(api) = self.general.api() else {
            return;
        };
        // "Lista de conectores" comes with it.
        self.bring_mac_connectors(machine_id, cx);
        // A machine that has just come in understands audio and gets its
        // browser too; one already in use downloads nothing without a click.
        let new = self
            .connections
            .machines
            .list
            .iter()
            .any(|machine| machine.id == machine_id && comes_with(machine, chrono::Utc::now()));
        let (id, agents) = (machine_id.to_string(), agents.to_vec());
        cx.spawn(async move |this, cx| {
            let ask = cx
                .background_executor()
                .spawn(async move {
                    // This Mac's own catalog says which agents it uses.
                    let this_mac = api.machine_catalog().ok()?.providers;
                    Some((
                        uses(&this_mac),
                        wanted(&this_mac, &agents),
                        mac_git_identity(),
                    ))
                })
                .await;
            let Some((mac_uses, agents, git)) = ask else {
                return;
            };
            let _ = this.update(cx, |settings, cx| {
                let prepare = &mut settings.connections.machines.prepare;
                prepare.mac_uses = Some(mac_uses);
                prepare.mac_git = git.clone();
                settings.ask_prepare(
                    &id,
                    agents,
                    git,
                    Extras {
                        audio: new,
                        browser: new,
                        programs: new,
                    },
                    cx,
                );
            });
        })
        .detach();
    }

    /// "Instalar" on a row: the machine installs it itself.
    pub(super) fn install_on_machine(
        &mut self,
        machine_id: &str,
        agent_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.ask_prepare(
            machine_id,
            vec![agent_id.to_string()],
            None,
            Extras::default(),
            cx,
        );
    }

    pub(super) fn ask_prepare(
        &mut self,
        machine_id: &str,
        agents: Vec<String>,
        git: Option<(String, String)>,
        extras: Extras,
        cx: &mut Context<Self>,
    ) {
        if agents.is_empty() && git.is_none() && extras == Extras::default() {
            return;
        }
        let Some(api) = self.general.api() else {
            return;
        };
        let api = api.on_machine(machine_id);
        // Shown as waiting at once; the machine's answer replaces it.
        let prepared = self
            .connections
            .machines
            .prepare
            .by_machine
            .entry(machine_id.to_string())
            .or_default();
        for agent in &agents {
            prepared
                .snapshot
                .agents
                .insert(agent.clone(), Step::Waiting);
        }
        // Known to be able to, so it does not flash a row on one that is not.
        if extras.audio && prepared.snapshot.audio.is_some() {
            prepared.snapshot.audio = Some(AudioStep::Waiting);
        }
        // Only one it can download: the machine still asks for "Liberar".
        if extras.browser
            && matches!(
                prepared.snapshot.browser,
                Some(BrowserStep::Missing | BrowserStep::Failed { .. })
            )
        {
            prepared.snapshot.browser = Some(BrowserStep::Waiting);
        }
        if extras.programs && prepared.snapshot.programs.is_some() {
            prepared.snapshot.programs = Some(ProgramsStep::Waiting);
        }
        cx.notify();
        let id = machine_id.to_string();
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_executor()
                .spawn(async move { api.machine_prepare(&agents, git, extras) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let prepared = settings
                    .connections
                    .machines
                    .prepare
                    .by_machine
                    .entry(id.clone())
                    .or_default();
                match answer {
                    Ok(snapshot) => {
                        prepared.snapshot = snapshot;
                        settings.follow_prepare(id, cx);
                    }
                    // An older DCC there: its rows keep the terminal.
                    Err(_) => {
                        prepared.unsupported = true;
                        prepared.snapshot = Snapshot::default();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads the machine's steps until none runs; the agents are read again
    /// whenever one ends.
    fn follow_prepare(&mut self, machine_id: String, cx: &mut Context<Self>) {
        if !self
            .connections
            .machines
            .prepare
            .following
            .insert(machine_id.clone())
        {
            return;
        }
        let Some(api) = self.general.api() else {
            return;
        };
        let api = api.on_machine(&machine_id);
        cx.spawn(async move |this, cx| {
            loop {
                let ended = this
                    .update(cx, |settings, _| {
                        settings
                            .connections
                            .machines
                            .prepare
                            .by_machine
                            .get(&machine_id)
                            .is_none_or(|prepared| !prepared.snapshot.running())
                    })
                    .unwrap_or(true);
                if ended {
                    let _ = this.update(cx, |settings, _| {
                        settings
                            .connections
                            .machines
                            .prepare
                            .following
                            .remove(&machine_id);
                    });
                    return;
                }
                cx.background_executor().timer(POLL).await;
                let api = api.clone();
                let read = cx
                    .background_executor()
                    .spawn(async move { api.machine_prepare_status() })
                    .await;
                let Ok(snapshot) = read else {
                    continue;
                };
                let alive = this.update(cx, |settings, cx| {
                    let prepared = settings
                        .connections
                        .machines
                        .prepare
                        .by_machine
                        .entry(machine_id.clone())
                        .or_default();
                    let finished = prepared.snapshot.agents.iter().any(|(id, step)| {
                        step.running() && snapshot.agents.get(id).is_some_and(|now| !now.running())
                    });
                    // "Abre sozinho quando a máquina termina de instalar": the
                    // agents, for the audio goes on downloading after them.
                    let agents_ended =
                        prepared.snapshot.agents_running() && !snapshot.agents_running();
                    prepared.snapshot = snapshot;
                    if agents_ended {
                        settings.installs_ended(&machine_id, cx);
                    }
                    if finished || agents_ended {
                        settings.load_machine_agents(machine_id.clone(), cx);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
            }
        })
        .detach();
    }
}
