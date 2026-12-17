//! Provedores › Atualização with a machine chosen
//! (`docs/mockups/provedores-preparar-maquina.html`, screens 1 and 5,
//! local): a machine whose DCC keeps its CLIs current itself says how far
//! it got ("Depois da tarefa atual", "Atualizando…"), and "Atualizar" asks
//! it for a pass now instead of typing in its shell. Read again every few
//! seconds only while something there still moves.

use std::time::Duration;

use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::super::Settings;
use super::detail_card::{ChipTone, chip};
use crate::data::desktop_api::DesktopApi;
use crate::data::machine_cli_upkeep::{Upkeep, UpkeepRow};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, spinner};

const FOLLOW_EVERY: Duration = Duration::from_secs(8);

impl Settings {
    /// What the machine's upkeep says, then again while it moves.
    pub(super) fn follow_machine_upkeep(
        &mut self,
        machine: String,
        api: DesktopApi,
        ask: bool,
        cx: &mut Context<Self>,
    ) {
        self.providers.machine._upkeep = Some(cx.spawn(async move |this, cx| {
            let mut first = true;
            loop {
                if !first {
                    cx.background_executor().timer(FOLLOW_EVERY).await;
                }
                let api = api.clone();
                let read = cx
                    .background_executor()
                    .spawn(async move {
                        if first && ask {
                            api.ask_machine_cli_upkeep(true)
                        } else {
                            api.machine_cli_upkeep()
                        }
                    })
                    .await;
                first = false;
                let moving = this
                    .update(cx, |settings, cx| {
                        let on = &mut settings.providers.machine;
                        if on.place.as_deref() != Some(machine.as_str()) {
                            return false;
                        }
                        let Ok(upkeep) = read else {
                            return false;
                        };
                        let moving = upkeep.as_ref().is_some_and(Upkeep::moving);
                        on.upkeep = upkeep;
                        cx.notify();
                        moving
                    })
                    .unwrap_or(false);
                if !moving {
                    return;
                }
            }
        }));
    }

    /// "Atualizar" on a machine that keeps its CLIs itself.
    pub(super) fn ask_machine_upkeep(&mut self, cx: &mut Context<Self>) {
        let (Some(machine), Some(api)) = (self.providers.machine.place.clone(), self.general.api())
        else {
            return;
        };
        let api = api.on_machine(&machine);
        self.follow_machine_upkeep(machine, api, true, cx);
    }

    /// The trailing part of Atualização where the machine updates by
    /// itself; `None` leaves the card as it was (an older DCC there, or a
    /// CLI only its terminal updates).
    pub(super) fn machine_upkeep_state(
        &self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let upkeep = self.providers.machine.upkeep.as_ref().filter(|upkeep| upkeep.auto)?;
        let theme = cx.theme().clone();
        let running = |text: &str| {
            chip(String::new(), ChipTone::Running, cx)
                .gap(px(5.0))
                .child(spinner(
                    SharedString::from(format!("machine-upkeep-spinner-{id}")),
                    10.0,
                ))
                .child(text.to_string())
                .into_any_element()
        };
        let ask = |label: &str| {
            Button::new(SharedString::from(format!("machine-cli-update-{id}")))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .text_size(12.0)
                .on_click(cx.listener(|settings, _, _, cx| settings.ask_machine_upkeep(cx)))
                .child(label.to_string())
                .into_any_element()
        };
        Some(match upkeep.entries.get(id).map(|entry| &entry.row) {
            Some(UpkeepRow::Manual) => return None,
            Some(UpkeepRow::Waiting) if upkeep.busy => running("Depois da tarefa atual"),
            Some(UpkeepRow::Waiting | UpkeepRow::Updating) => running("Atualizando…"),
            Some(UpkeepRow::Failed { message }) => div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .max_w(px(220.0))
                        .truncate()
                        .text_size(px(11.5))
                        .text_color(theme.colors.destructive)
                        .child(message.clone()),
                )
                .child(ask("Tentar de novo"))
                .into_any_element(),
            // Found here before the machine's own check: a pass now.
            Some(UpkeepRow::Updated { .. }) | None if upkeep.checking => running("Conferindo…"),
            Some(UpkeepRow::Updated { .. }) | None => ask("Atualizar"),
        })
    }

    /// Updated there since the page read its versions.
    pub(super) fn machine_upkeep_updated(&self, id: &str) -> Option<String> {
        let upkeep = self.providers.machine.upkeep.as_ref()?;
        match &upkeep.entries.get(id)?.row {
            UpkeepRow::Updated { version } => Some(version.clone()),
            _ => None,
        }
    }

    /// "A VPS confere e se atualiza sozinha entre tarefas, nunca com uma rodando."
    pub(super) fn machine_upkeep_hint(&self, place: &str) -> Option<String> {
        self.providers
            .machine
            .upkeep
            .as_ref()
            .filter(|upkeep| upkeep.auto)
            .map(|_| format!("A {place} confere e se atualiza sozinha entre tarefas, nunca com uma rodando."))
    }
}
