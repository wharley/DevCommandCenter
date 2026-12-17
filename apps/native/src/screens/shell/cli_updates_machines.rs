//! The machines' part of "Atualizações de CLI"
//! (`docs/mockups/provedores-preparar-maquina.html`, screen 5, local): each
//! paired machine whose DCC keeps its CLIs current itself (`cli_upkeep` in
//! dcc-server) gets a group under "Este Mac", with how far it got:
//! "Depois da tarefa atual" while a task runs there, "Atualizando",
//! "Atualizado", or why it failed with "Tentar de novo". The card's check
//! asks each machine for a pass; it is read again only while something
//! there moves. A machine with an older DCC is left out (Provedores still
//! updates it in its terminal).

use std::collections::HashSet;
use std::time::Duration;

use gpui::{AnyElement, Context, SharedString, prelude::*, px};

use super::cli_updates::CliUpdates;
use crate::data::desktop_api::DesktopApi;
use crate::data::machine_cli_upkeep::{Upkeep, UpkeepEntry, UpkeepRow};
use crate::i18n::Translate;
use crate::screens::settings::{ChipTone, chip};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, spinner};

const FOLLOW_EVERY: Duration = Duration::from_secs(15);

/// One machine in the card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct MachineGroup {
    pub id: String,
    pub name: String,
    pub upkeep: Upkeep,
    /// The machine's round when the card asked.
    pub since: u64,
    /// Rows the card showed before they were done.
    pub seen: HashSet<String>,
}

impl MachineGroup {
    /// The rows the card shows, without the ones the person closed.
    pub fn rows(&self, closed: &HashSet<(String, String)>) -> Vec<(String, UpkeepEntry)> {
        self.upkeep
            .shown(self.since, &self.seen)
            .into_iter()
            .filter(|(id, entry)| !closed.contains(&(self.key(id), entry.latest.clone())))
            .collect()
    }

    /// The closed-set key of one of its CLIs.
    pub fn key(&self, provider: &str) -> String {
        format!("{}/{provider}", self.id)
    }

    fn remember(&mut self) {
        let waiting: Vec<String> = self
            .upkeep
            .entries
            .iter()
            .filter(|(_, entry)| !matches!(entry.row, UpkeepRow::Updated { .. }))
            .map(|(id, _)| id.clone())
            .collect();
        self.seen.extend(waiting);
    }
}

/// Asks each paired machine for a pass; the ones that keep their CLIs.
fn ask_machines(api: &DesktopApi) -> Vec<MachineGroup> {
    let Ok(machines) = api.machines() else {
        return Vec::new();
    };
    machines
        .into_iter()
        .filter_map(|machine| {
            let upkeep = api
                .on_machine(&machine.id)
                .ask_machine_cli_upkeep(false)
                .ok()
                .flatten()
                .filter(|upkeep| upkeep.auto)?;
            let mut group = MachineGroup {
                since: upkeep.round,
                id: machine.id,
                name: machine.name,
                upkeep,
                seen: HashSet::new(),
            };
            group.remember();
            Some(group)
        })
        .collect()
}

impl CliUpdates {
    /// The card's check, on the machines: a pass on each, then follow.
    pub(super) fn check_machines(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone() else {
            return;
        };
        self._machines = Some(cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { ask_machines(&api) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.machines = found;
                this.follow_machines(cx);
                cx.notify();
            });
        }));
    }

    /// "Tentar de novo" (and "Atualizar tudo") on a machine: a pass now.
    pub(super) fn ask_machine(&mut self, machine: String, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone() else {
            return;
        };
        if let Some(group) = self.machines.iter_mut().find(|group| group.id == machine) {
            // Shown as waiting at once; the machine's answer follows.
            for entry in group.upkeep.entries.values_mut() {
                if matches!(entry.row, UpkeepRow::Failed { .. }) {
                    entry.row = UpkeepRow::Waiting;
                }
            }
        }
        cx.notify();
        let on = api.on_machine(&machine);
        cx.spawn(async move |this, cx| {
            let asked = cx
                .background_executor()
                .spawn(async move { on.ask_machine_cli_upkeep(true) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(Some(upkeep)) = asked
                    && let Some(group) = this.machines.iter_mut().find(|group| group.id == machine)
                {
                    group.upkeep = upkeep;
                    group.remember();
                }
                this.follow_machines(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads again, every few seconds, the machines where something moves.
    fn follow_machines(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone() else {
            return;
        };
        self._follow = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(ids) = this.read_with(cx, |this, _| {
                    this.machines
                        .iter()
                        .filter(|group| group.upkeep.moving())
                        .map(|group| group.id.clone())
                        .collect::<Vec<_>>()
                }) else {
                    return;
                };
                if ids.is_empty() {
                    return;
                }
                cx.background_executor().timer(FOLLOW_EVERY).await;
                let api = api.clone();
                let read = cx
                    .background_executor()
                    .spawn(async move {
                        ids.into_iter()
                            .map(|id| {
                                let upkeep =
                                    api.on_machine(&id).machine_cli_upkeep().ok().flatten();
                                (id, upkeep)
                            })
                            .collect::<Vec<_>>()
                    })
                    .await;
                let updated = this.update(cx, |this, cx| {
                    for (id, upkeep) in read {
                        if let (Some(group), Some(upkeep)) = (
                            this.machines.iter_mut().find(|group| group.id == id),
                            upkeep,
                        ) {
                            group.upkeep = upkeep;
                            group.remember();
                        }
                    }
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
            }
        }));
    }

    /// A machine's row: its CLI, the versions, and how far the machine got.
    pub(super) fn machine_row(
        &self,
        group: &MachineGroup,
        id: &str,
        entry: &UpkeepEntry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let spinner_id = format!("cli-upkeep-spinner-{}", group.key(id));
        let running = |text: SharedString| {
            chip(String::new(), ChipTone::Running, cx)
                .gap(px(5.0))
                .child(spinner(SharedString::from(spinner_id.clone()), 10.0))
                .child(text)
                .into_any_element()
        };
        let trailing = match &entry.row {
            UpkeepRow::Waiting if group.upkeep.busy => running(cx.t("cliUpdates.afterTask")),
            UpkeepRow::Waiting | UpkeepRow::Updating => running(cx.t("cliUpdates.updating")),
            UpkeepRow::Updated { .. } => chip(String::new(), ChipTone::Ok, cx)
                .gap(px(4.0))
                .child(Icon::new("check").size(11.0))
                .child(cx.t("cliUpdates.done"))
                .into_any_element(),
            UpkeepRow::Failed { .. } | UpkeepRow::Manual => {
                let machine = group.id.clone();
                Button::new(SharedString::from(format!("cli-upkeep-retry-{}", group.key(id))))
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Xs)
                    .text_size(11.0)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ask_machine(machine.clone(), cx)
                    }))
                    .child(cx.t("cliUpdates.retry"))
                    .into_any_element()
            }
        };
        let below = match &entry.row {
            UpkeepRow::Failed { message } => Some(Self::failure(message.clone(), None, &colors)),
            _ => None,
        };
        Self::row_frame(
            group.key(id),
            id,
            Self::versions(&entry.installed, &entry.latest, &colors),
            trailing,
            below,
        )
    }
}
