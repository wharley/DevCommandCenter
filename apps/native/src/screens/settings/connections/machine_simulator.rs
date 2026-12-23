//! "Simulador deste Mac" on a machine's page: whether its agents may use
//! this Mac's iOS Simulator without asking. Off, they ask the first time
//! (the card's "Permitir" turns it on); without Xcode there is none to
//! lend. Only on a Mac.

use std::collections::HashMap;

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use super::super::Settings;
use super::view::card;
use crate::data::machine_simulator::MachineSimulator;
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Switch, Toaster};

const XCODE: &str = "https://apps.apple.com/app/xcode/id497799835";

#[derive(Default)]
pub(in crate::screens::settings) struct Simulators {
    read: HashMap<String, MachineSimulator>,
    reading: bool,
}

impl Settings {
    /// Reads the machines' switches: again on each look, for a card may
    /// have turned one on.
    pub(in crate::screens::settings) fn load_machine_simulators(&mut self, cx: &mut Context<Self>) {
        let machines = &mut self.connections.machines;
        if !cfg!(target_os = "macos") || machines.simulators.reading || machines.list.is_empty() {
            return;
        }
        let Some(api) = self.general.api() else {
            return;
        };
        let machines = &mut self.connections.machines;
        let ids: Vec<String> = machines.list.iter().map(|m| m.id.clone()).collect();
        machines.simulators.reading = true;
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    ids.into_iter()
                        .filter_map(|id| Some((id.clone(), api.machine_simulator(&id).ok()?)))
                        .collect::<HashMap<_, _>>()
                })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let simulators = &mut settings.connections.machines.simulators;
                // A switch flipped meanwhile already has its own answer.
                if std::mem::take(&mut simulators.reading) && simulators.read != read {
                    simulators.read = read;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn set_machine_simulator(&mut self, id: String, allowed: bool, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        let simulators = &mut self.connections.machines.simulators;
        simulators.reading = false;
        let Some(before) = simulators.read.get(&id).copied() else {
            return;
        };
        simulators
            .read
            .insert(id.clone(), MachineSimulator { allowed, ..before });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let asked = id.clone();
            let saved = cx
                .background_executor()
                .spawn(async move { api.set_machine_simulator(&asked, allowed) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let now = saved.unwrap_or_else(|error| {
                    Toaster::error(error.to_string(), cx);
                    before
                });
                let simulators = &mut settings.connections.machines.simulators;
                simulators.reading = false;
                simulators.read.insert(id, now);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn simulator_card(&self, id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = *self.connections.machines.simulators.read.get(id)?;
        let colors = cx.theme().colors.clone();
        let (body, color) = if !state.simulators {
            ("Falta o Xcode neste Mac.", colors.warning_foreground)
        } else if state.allowed {
            (
                "Os agentes desta máquina veem e tocam no simulador, com este Mac ligado.",
                colors.muted_foreground,
            )
        } else {
            (
                "Os agentes desta máquina pedem antes de usar.",
                colors.muted_foreground,
            )
        };
        let action = if state.simulators {
            let (entity, id) = (cx.entity().downgrade(), id.to_string());
            Switch::new("machine-simulator-switch", state.allowed)
                .on_toggle(move |on, _, cx| {
                    let _ = entity.update(cx, |settings, cx| {
                        settings.set_machine_simulator(id.clone(), on, cx)
                    });
                })
                .into_any_element()
        } else {
            Button::new("machine-simulator-xcode")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .on_click(|_, _, cx| cx.open_url(XCODE))
                .child("Como instalar")
                .into_any_element()
        };
        Some(
            card(cx)
                .debug_selector(|| "machine-simulator".into())
                .flex()
                .items_center()
                .gap(px(12.0))
                .px(px(14.0))
                .py(px(12.0))
                .child(Icon::new("smartphone").size(16.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .child("Simulador deste Mac"),
                        )
                        .child(div().text_size(px(12.0)).text_color(color).child(body)),
                )
                .child(action)
                .into_any_element(),
        )
    }
}
