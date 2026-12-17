//! Provedores "em [máquina ▾]" (the rail mockup's screen 3,
//! `docs/mockups/trilho-lateral.html`, local): the same page, for the agents
//! of another machine. Its catalog, who each agent is signed in as there and
//! how much of its plan is left are read through the machine's channel;
//! turning one on or off goes there too. Installing and signing in run in a
//! shell of the machine (`connections::machine_setup`).

use std::collections::{HashMap, HashSet};

use dcc_core::domain::provider::{ProviderAccountUsage, ProviderDescriptor};
use gpui::{Context, Task};

use super::super::Settings;
use crate::data::desktop_api::DesktopApi;
use crate::data::machine_accounts::MachineAccounts;
use crate::data::machine_agents::{CliVersion, MachineCatalog, MachineCliUpdate};
use crate::data::machine_cli_upkeep::Upkeep;

/// Where a machine's read is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::screens::settings) enum ReadState {
    #[default]
    Reading,
    Done,
    Failed(String),
}

/// Which CLIs of the machine have a newer release.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::screens::settings) enum Updates {
    #[default]
    Checking,
    Found(HashMap<String, MachineCliUpdate>),
    Failed(String),
}

#[derive(Default)]
pub(in crate::screens::settings) struct OnMachine {
    /// The machine the page shows; none is this computer.
    pub place: Option<String>,
    pub read: ReadState,
    pub catalog: Vec<ProviderDescriptor>,
    pub who: HashMap<String, String>,
    pub usage: HashMap<String, ProviderAccountUsage>,
    /// Its accounts and who each one is signed in as.
    pub accounts: MachineAccounts,
    /// Each CLI's version there and the folder it runs from.
    pub versions: HashMap<String, CliVersion>,
    /// "Adicionar conta" asked the machine for a new account.
    pub adding_account: bool,
    /// The agent clicked in the list (else the first).
    pub chosen: Option<String>,
    pub pending: HashSet<String>,
    pub errors: HashMap<String, String>,
    pub updates: Updates,
    /// How far the machine got keeping its CLIs current; none from an
    /// older DCC there, which updates in its terminal.
    pub upkeep: Option<Upkeep>,
    _read: Option<Task<()>>,
    _updates: Option<Task<()>>,
    pub(super) _upkeep: Option<Task<()>>,
}

impl OnMachine {
    pub(in crate::screens::settings) fn current(&self) -> Option<&ProviderDescriptor> {
        self.chosen
            .as_deref()
            .and_then(|id| self.catalog.iter().find(|provider| provider.id.0 == id))
            .or_else(|| self.catalog.first())
    }
}

/// The catalog, and each ready agent's plan usage where its DCC tells it.
type Read = (
    MachineCatalog,
    HashMap<String, ProviderAccountUsage>,
    MachineAccounts,
);

fn read_machine(api: &DesktopApi) -> Result<Read, String> {
    let catalog = api.machine_catalog().map_err(|error| error.to_string())?;
    let usage = catalog
        .providers
        .iter()
        .filter(|provider| {
            provider.capabilities.supports_account_usage
                && crate::data::machine_agents::agent_state(provider)
                    == crate::data::machine_agents::AgentState::Ready
        })
        .filter_map(|provider| {
            let usage = api.provider_usage(&provider.id.0, None).ok().flatten()?;
            Some((provider.id.0.clone(), usage))
        })
        .collect();
    let accounts = api.machine_accounts(&catalog.providers);
    Ok((catalog, usage, accounts))
}

impl Settings {
    /// "em [máquina ▾]": this computer (`None`) or a machine.
    pub fn set_providers_place(&mut self, place: Option<String>, cx: &mut Context<Self>) {
        let on = &mut self.providers.machine;
        if on.place == place {
            cx.notify();
            return;
        }
        *on = OnMachine {
            place,
            ..OnMachine::default()
        };
        // Its home (to install there) comes with its card.
        if self.providers.machine.place.is_some() && self.connections.machines.list.is_empty() {
            self.load_machines(cx);
        }
        // What "pronta: X de Y" counts: the machine's agents as its page
        // reads them.
        if let Some(machine) = self.providers.machine.place.clone()
            && !self.connections.machines.agents.contains_key(&machine)
        {
            self.load_machine_agents(machine, cx);
        }
        self.load_machine_providers(cx);
    }

    /// Reads the machine's agents again (after installing or signing in).
    pub(in crate::screens::settings) fn load_machine_providers(&mut self, cx: &mut Context<Self>) {
        let (Some(machine), Some(api)) = (self.providers.machine.place.clone(), self.general.api())
        else {
            return;
        };
        if self.providers.machine.catalog.is_empty() {
            self.providers.machine.read = ReadState::Reading;
        }
        let api = api.on_machine(&machine);
        self.check_machine_updates(machine.clone(), api.clone(), cx);
        self.follow_machine_upkeep(machine.clone(), api.clone(), false, cx);
        self.providers.machine._read = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { read_machine(&api) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let on = &mut settings.providers.machine;
                // Another place was chosen while this one was read.
                if on.place.as_deref() != Some(machine.as_str()) {
                    return;
                }
                match read {
                    Ok((catalog, usage, accounts)) => {
                        on.catalog = catalog.providers;
                        on.who = catalog.who;
                        on.usage = usage;
                        on.accounts = accounts;
                        on.read = ReadState::Done;
                    }
                    Err(error) => on.read = ReadState::Failed(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Asks the machine which of its CLIs have a newer release.
    fn check_machine_updates(&mut self, machine: String, api: DesktopApi, cx: &mut Context<Self>) {
        self.providers.machine.updates = Updates::Checking;
        self.providers.machine._updates = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.machine_cli_updates() })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let on = &mut settings.providers.machine;
                if on.place.as_deref() != Some(machine.as_str()) {
                    return;
                }
                on.updates = match read {
                    Ok(found) => {
                        on.versions = found.installed;
                        Updates::Found(
                        found
                            .updates
                            .into_iter()
                            .map(|update| (update.provider_id.clone(), update))
                            .collect(),
                        )
                    }
                    Err(error) => Updates::Failed(older_machine(error.to_string())),
                };
                cx.notify();
            });
        }));
    }

    /// The machine's "Ligado".
    pub(in crate::screens::settings) fn set_machine_availability(
        &mut self,
        provider_id: String,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let (Some(machine), Some(api)) = (self.providers.machine.place.clone(), self.general.api())
        else {
            return;
        };
        let api = api.on_machine(&machine);
        let on = &mut self.providers.machine;
        on.pending.insert(provider_id.clone());
        on.errors.remove(&provider_id);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let id = provider_id.clone();
            let result = cx
                .background_executor()
                .spawn(async move { api.set_provider_availability(&id, enabled) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let on = &mut settings.providers.machine;
                on.pending.remove(&provider_id);
                match result {
                    Ok(()) => {
                        if let Some(provider) =
                            on.catalog.iter_mut().find(|p| p.id.0 == provider_id)
                        {
                            provider.enabled = enabled;
                        }
                    }
                    Err(error) => {
                        on.errors
                            .insert(provider_id, older_machine(error.to_string()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// What a machine whose DCC predates this says, in the person's words.
pub(in crate::screens::settings) fn older_machine(error: String) -> String {
    if error.contains("not available remotely") || error == "HTTP 404" {
        "O DCC da máquina ainda não deixa fazer isso daqui. Atualize o DCC lá.".into()
    } else {
        error
    }
}
