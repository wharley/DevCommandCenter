//! A task that runs on another machine picks among that machine's agents:
//! its catalog as that machine's DCC reads it, with nothing of this
//! computer's laid over it (the executable paths set here, the models the
//! CLIs here list, this computer's accounts and plan usage). An agent there
//! runs as the machine's own sign-in, which the picker says under its
//! provider tabs instead of this computer's accounts.

use std::collections::HashMap;

use dcc_core::domain::provider::{HealthStatus, ProviderDescriptor};
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::Composer;
use crate::data::desktop_api::{ApiError, DesktopApi};
use crate::theme::ActiveTheme;

/// Who the machine's agents run as, read with its catalog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MachineAccounts {
    /// The machine's name on this computer.
    pub name: Option<String>,
    /// "email · plano" of the machine's sign-in, by provider, where it says.
    pub who: HashMap<String, String>,
    /// Where its catalog read is: a machine answers through the relay, so
    /// the picker says so instead of staying shut meanwhile.
    pub read: MachineRead,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum MachineRead {
    #[default]
    Reading,
    Read,
    /// The machine did not answer (opening the picker asks again).
    Failed(String),
}

/// The machine's catalog and who its ready agents are signed in as. Its
/// name comes from this computer's list of machines (`local`).
pub(crate) fn read_machine(
    machine: &DesktopApi,
    local: Option<&DesktopApi>,
) -> Result<(Vec<ProviderDescriptor>, MachineAccounts), ApiError> {
    let providers = machine.providers()?;
    let who = providers
        .iter()
        .filter(|provider| {
            provider.enabled
                && provider.capabilities.supports_accounts
                && matches!(provider.health, HealthStatus::Healthy)
        })
        .filter_map(|provider| {
            let status = machine.provider_account_status(&provider.id.0, None).ok()?;
            Some((provider.id.0.clone(), status.who()?))
        })
        .collect();
    let name = machine.machine().and_then(|id| {
        local?
            .machines()
            .ok()?
            .into_iter()
            .find(|known| known.id == id)
            .map(|known| known.name)
    });
    Ok((
        providers,
        MachineAccounts {
            name,
            who,
            read: MachineRead::Read,
        },
    ))
}

impl Composer {
    /// The machine the task runs on; none for a task of this computer.
    pub(crate) fn machine(&self) -> Option<&str> {
        self.endpoint.as_ref()?.machine()
    }

    /// Where the turns go. Another place drops what was read for the last
    /// one (its catalog and accounts) and reads its own.
    pub(crate) fn set_endpoint(&mut self, api: Option<DesktopApi>, cx: &mut Context<Self>) {
        let before = self.machine().map(str::to_owned);
        self.endpoint = api;
        if self.machine() == before.as_deref() {
            return;
        }
        self.machine_accounts = MachineAccounts::default();
        self.catalog_at = None;
        self.catalog_loading = false;
        if self.machine().is_some() {
            // Not this computer's list while the machine's is read; an empty
            // one keeps the picker opening, to say it is being read.
            self.catalog = Some(std::sync::Arc::new(Vec::new()));
        }
        self.refresh_catalog(cx);
    }
}

/// "6 agentes não estão prontos em VPS Hostinger · veja em Máquinas": they
/// are set up there, not in this computer's Provedores.
pub(super) fn hidden_line(composer: &Composer, count: usize) -> Option<SharedString> {
    composer.machine()?;
    let place = composer
        .machine_accounts
        .name
        .as_deref()
        .unwrap_or("na máquina");
    Some(if count == 1 {
        format!("1 agente não está pronto em {place} · veja em Máquinas").into()
    } else {
        format!("{count} agentes não estão prontos em {place} · veja em Máquinas").into()
    })
}

/// "Na VPS Hostinger: wharley@… · Max" under the picker's provider tabs: the
/// machine's sign-in, which the task runs as (there is no other to pick).
pub(super) fn machine_account_strip(
    composer: &Composer,
    cx: &mut Context<Composer>,
) -> Option<AnyElement> {
    composer.machine()?;
    let accounts = &composer.machine_accounts;
    let place = accounts.name.as_deref().unwrap_or("da máquina");
    let text: SharedString = match &accounts.read {
        MachineRead::Reading => "Lendo os agentes da máquina…".into(),
        MachineRead::Failed(error) => {
            format!("A máquina não respondeu ({error}). Abra de novo para tentar.").into()
        }
        MachineRead::Read => {
            let provider = composer
                .catalog
                .as_ref()?
                .iter()
                .find(|provider| provider.id.0 == composer.picker.tab)
                .filter(|provider| provider.capabilities.supports_accounts)?;
            match accounts.who.get(&provider.id.0) {
                Some(who) => format!("Conta de {place}: {who}").into(),
                None => format!("Roda com a conta de {place}").into(),
            }
        }
    };
    let colors = cx.theme().colors.clone();
    Some(
        div()
            .id("composer-machine-account")
            .debug_selector(|| "composer-machine-account".into())
            .flex()
            .items_center()
            .h(px(24.0))
            .px(px(8.0))
            .text_size(px(11.0))
            .text_color(colors.muted_foreground)
            .truncate()
            .child(text)
            .into_any_element(),
    )
}
