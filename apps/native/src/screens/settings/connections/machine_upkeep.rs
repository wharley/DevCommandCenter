//! "DCC nesta máquina" on a machine's page (E6), over its SSH route: the
//! version it runs, "Atualizar para X" (only while no task runs there: a
//! new version replaces the daemon that runs the agents), "Voltar para Y"
//! when the last update kept the old one, and "Desinstalar", which takes
//! DCC off the machine (its data, projects and logins stay) and the
//! machine off this Mac.

use std::collections::HashMap;

use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::super::Settings;
use super::machines::Reach;
use super::view::card;
use crate::data::machine_upkeep::{Slots, older};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Toaster};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::screens::settings) enum Doing {
    Updating,
    Rolling,
    Uninstalling,
}

#[derive(Default)]
pub(in crate::screens::settings) struct Upkeep {
    pub(in crate::screens::settings) slots: HashMap<String, Slots>,
    pub(in crate::screens::settings) doing: Option<(String, Doing)>,
    /// "Desinstalar" asked once: the next click does it.
    pub(in crate::screens::settings) confirm: Option<String>,
}

/// The version this app runs, which an update brings.
fn ours() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

impl Settings {
    pub(in crate::screens::settings) fn load_slots(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        if self.ssh_address(&id).is_none() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let asked = id.clone();
            let read = cx
                .background_executor()
                .spawn(async move { api.machine_slots(&asked) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                if let Ok(slots) = read {
                    settings.connections.machines.upkeep.slots.insert(id, slots);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn upkeep_run(&mut self, id: String, doing: Doing, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        let upkeep = &mut self.connections.machines.upkeep;
        if upkeep.doing.is_some() {
            return;
        }
        if doing == Doing::Uninstalling && upkeep.confirm.as_deref() != Some(id.as_str()) {
            upkeep.confirm = Some(id);
            cx.notify();
            return;
        }
        upkeep.confirm = None;
        upkeep.doing = Some((id.clone(), doing));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let asked = id.clone();
            let done = cx
                .background_executor()
                .spawn(async move {
                    match doing {
                        Doing::Updating => api.update_machine(&asked).map(Some),
                        Doing::Rolling => api.rollback_machine(&asked).map(Some),
                        Doing::Uninstalling => api.uninstall_machine(&asked).map(|_| None),
                    }
                })
                .await;
            let _ = this.update(cx, |settings, cx| {
                settings.connections.machines.upkeep.doing = None;
                match done {
                    Ok(Some(version)) => {
                        Toaster::success(format!("A máquina roda o DCC {version}"), cx);
                        settings.connections.machines.upkeep.slots.remove(&id);
                        settings.load_machines(cx);
                    }
                    Ok(None) => {
                        Toaster::success("O DCC saiu da máquina", cx);
                        settings.load_machines(cx);
                    }
                    Err(error) => Toaster::error(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Each machine with an SSH route gets its slots read once (again
    /// after an update).
    pub(in crate::screens::settings) fn load_missing_slots(&mut self, cx: &mut Context<Self>) {
        if self.connections.machines.upkeep.doing.is_some() {
            return;
        }
        let missing: Vec<String> = self
            .connections
            .machines
            .list
            .iter()
            .map(|machine| machine.id.clone())
            .filter(|id| {
                self.ssh_address(id).is_some()
                    && !self.connections.machines.upkeep.slots.contains_key(id)
            })
            .collect();
        for id in missing {
            self.connections
                .machines
                .upkeep
                .slots
                .insert(id.clone(), Slots::default());
            self.load_slots(id, cx);
        }
    }

    pub(super) fn upkeep_card(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let machines = &self.connections.machines;
        let version = match machines.reach.get(id) {
            Some(Reach::Online(card)) => Some(card.version.clone()),
            _ => None,
        };
        let running = match machines.health.read.get(id) {
            Some(super::machine_health::HealthRead::Read(health)) => health.running(),
            _ => 0,
        };
        let ssh = self.ssh_address(id).is_some();
        let upkeep = &machines.upkeep;
        let slots = upkeep.slots.get(id).cloned().unwrap_or_default();
        let doing = upkeep
            .doing
            .as_ref()
            .filter(|(machine, _)| machine == id)
            .map(|(_, doing)| *doing);
        let busy = upkeep.doing.is_some();
        let confirming = upkeep.confirm.as_deref() == Some(id);
        let behind = version
            .as_deref()
            .is_some_and(|version| older(version, ours()));
        let line = match (&version, doing) {
            (_, Some(Doing::Updating)) => {
                "Atualizando… os dados ficam guardados até a nova responder.".to_string()
            }
            (_, Some(Doing::Rolling)) => "Voltando para a versão anterior…".to_string(),
            (_, Some(Doing::Uninstalling)) => "Tirando o DCC da máquina…".to_string(),
            (None, None) => "A versão aparece quando a máquina estiver conectada.".to_string(),
            (Some(version), None) if !ssh => format!(
                "Roda o DCC {version}. Com o endereço SSH (em Portas das tarefas), ele se atualiza daqui."
            ),
            (Some(version), None) if behind && running > 0 => format!(
                "Roda o DCC {version}; este Mac tem o {}. Atualiza quando {} terminar: a versão nova troca o processo que roda os agentes.",
                ours(),
                if running == 1 {
                    "a tarefa rodando".to_string()
                } else {
                    format!("as {running} tarefas rodando")
                }
            ),
            (Some(version), None) if behind => {
                format!("Roda o DCC {version}; este Mac tem o {}.", ours())
            }
            (Some(version), None) => format!("Roda o DCC {version}, o mesmo deste Mac."),
        };
        let button = |key: &str, label: String, variant: ButtonVariant, on: bool| {
            Button::new(SharedString::from(format!("machine-{key}-{id}")))
                .variant(variant)
                .size(ButtonSize::Sm)
                .text_size(12.0)
                .disabled(!on)
                .child(label)
        };
        let actions = ssh.then(|| {
            let mut row = div().flex().flex_wrap().items_center().gap(px(8.0));
            if behind {
                let id = id.to_string();
                row = row.child(
                    button(
                        "update",
                        format!("Atualizar para {}", ours()),
                        ButtonVariant::Outline,
                        !busy && running == 0 && version.is_some(),
                    )
                    .on_click(cx.listener(move |settings, _, _, cx| {
                        settings.upkeep_run(id.clone(), Doing::Updating, cx)
                    })),
                );
            }
            if let Some(previous) = slots.previous.clone() {
                let id = id.to_string();
                row = row.child(
                    button(
                        "rollback",
                        format!("Voltar para {previous}"),
                        ButtonVariant::Ghost,
                        !busy && running == 0,
                    )
                    .on_click(cx.listener(move |settings, _, _, cx| {
                        settings.upkeep_run(id.clone(), Doing::Rolling, cx)
                    })),
                );
            }
            let id = id.to_string();
            row.child(div().flex_1()).child(
                button(
                    "uninstall",
                    if confirming {
                        "Confirmar: tirar o DCC da máquina".into()
                    } else {
                        "Desinstalar…".into()
                    },
                    if confirming {
                        ButtonVariant::Destructive
                    } else {
                        ButtonVariant::Ghost
                    },
                    !busy,
                )
                .on_click(cx.listener(move |settings, _, _, cx| {
                    settings.upkeep_run(id.clone(), Doing::Uninstalling, cx)
                })),
            )
        });
        card(cx)
            .debug_selector(|| "machine-upkeep".into())
            .px(px(16.0))
            .py(px(14.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.foreground)
                    .child("DCC nesta máquina"),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(colors.muted_foreground)
                    .child(line),
            )
            .when(confirming, |card| {
                card.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(colors.muted_foreground)
                        .child(
                            "Para o serviço e os agentes de lá e apaga as versões do DCC. Os dados, \
                             os projetos e os logins dos agentes ficam na máquina.",
                        ),
                )
            })
            .children(actions)
            .into_any_element()
    }
}
