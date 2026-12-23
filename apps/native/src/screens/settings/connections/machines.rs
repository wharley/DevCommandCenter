//! "Máquinas": the other DCCs this one runs tasks on. A link copied from a
//! machine's "Parear pelo relay" is pasted here; the machine asks its
//! person to approve this computer, and then it is listed with whether it
//! answers now (its page is `machine_page`).

use std::collections::HashMap;

use gpui::{AnyElement, Context, div, prelude::*, px};

use super::super::Settings;
use super::message;
use super::view::icon_label;
use crate::data::machines::{Machine, MachineCard};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, Icon, Toaster, spinner};

/// Why a pairing did not happen, in the screen's language (the server
/// answers in English).
pub(super) fn pairing_error(error: crate::data::desktop_api::ApiError) -> String {
    let text = message(error, "Não foi possível parear com a máquina");
    let known = [
        (
            "this computer's own",
            "Esse link é deste computador. Cole o link de outra máquina.",
        ),
        (
            "not a DCC pairing link",
            "Isso não é um link de pareamento do DCC.",
        ),
        (
            "refused on the machine",
            "O pareamento foi recusado na máquina.",
        ),
        (
            "is offline",
            "A máquina está offline. Abra o DCC nela e gere outro link.",
        ),
        (
            "timed out",
            "Ninguém aprovou na máquina a tempo. Gere outro link e tente de novo.",
        ),
        (
            "refused the connection",
            "A máquina recusou: o link expirou ou já foi usado. Gere outro.",
        ),
    ];
    known
        .iter()
        .find(|(needle, _)| text.contains(needle))
        .map_or(text.clone(), |(_, said)| said.to_string())
}

/// How a machine is added, in the order it happens.
const STEPS: [&str; 3] = [
    "Na outra máquina, com o DCC aberto: Ajustes › Conexões › Parear pelo relay › Copiar link para outro DCC.",
    "Neste computador: cole o link abaixo e clique em Adicionar máquina.",
    "Na outra máquina: confira se o código é o mesmo deste computador (abaixo) e aprove.",
];

/// What is known of a machine since the section opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::screens::settings) enum Reach {
    Asking,
    Online(MachineCard),
    Offline,
}

#[derive(Default)]
pub(in crate::screens::settings) struct Machines {
    pub(in crate::screens::settings) list: Vec<Machine>,
    /// This computer's code, shown so the machine's person can compare.
    pub(super) this_computer: String,
    pub(in crate::screens::settings) reach: HashMap<String, Reach>,
    /// Waiting for the person on the machine to approve this computer.
    pub(super) pairing: bool,
    pub(super) removing: Option<String>,
    /// The page beside the list; none chosen shows the first machine.
    pub(super) chosen: Option<super::machine_page::Choice>,
    pub(in crate::screens::settings) agents: HashMap<String, super::machine_page::Agents>,
    /// "Preparar a máquina": what each machine installs on its own.
    pub(in crate::screens::settings) prepare: super::machine_prepare::Prepares,
    /// "Preparar a máquina": the sheet, its pill and each machine's `gh`.
    pub(in crate::screens::settings) ready: super::machine_ready::Readiness,
    /// "Entrar" on a machine, shown here (screen 3).
    pub(in crate::screens::settings) sign_in: Option<super::machine_sign_in::Open>,
    /// "Instalar" / "Entrar" running in a shell of a machine.
    pub(in crate::screens::settings) setup: Option<super::machine_setup::Running>,
    /// Each machine's processor, memory, disk and tasks.
    pub(in crate::screens::settings) health: super::machine_health::Health,
    /// Each machine's SSH route ("Portas das tarefas").
    pub(in crate::screens::settings) routes: super::machine_route::Routes,
    /// "DCC nesta máquina": versions and what is being done to them.
    pub(in crate::screens::settings) upkeep: super::machine_upkeep::Upkeep,
    /// Who may use this Mac's simulator (`machine_simulator`).
    pub(in crate::screens::settings) simulators: super::machine_simulator::Simulators,
    /// "Sempre ligados": what each machine keeps up for its tasks.
    pub(in crate::screens::settings) always_on: super::always_on::AlwaysOn,
    /// "Memória dos projetos": how the memory shared with each is.
    pub(in crate::screens::settings) memory: super::memory::Memories,
    /// "Só como tela".
    pub(in crate::screens::settings) screen_only: crate::data::screen_only::ScreenOnly,
}

impl Settings {
    /// The machines, then each one asked whether it answers.
    pub(in crate::screens::settings) fn load_machines(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.machine_list() })
                .await;
            let _ = this.update(cx, |settings, cx| {
                if let Ok(list) = read {
                    settings.connections.machines.list = list.machines;
                    settings.connections.machines.this_computer = list.this_computer;
                    settings.ask_machines(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ask_machines(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        let ids: Vec<String> = self
            .connections
            .machines
            .list
            .iter()
            .map(|machine| machine.id.clone())
            .collect();
        for id in ids {
            self.connections
                .machines
                .reach
                .insert(id.clone(), Reach::Asking);
            let api = api.clone();
            cx.spawn(async move |this, cx| {
                let asked = id.clone();
                let card = cx
                    .background_executor()
                    .spawn(async move { api.machine_card(&asked) })
                    .await;
                let _ = this.update(cx, |settings, cx| {
                    let reach = match card {
                        Ok(card) => Reach::Online(card),
                        Err(_) => Reach::Offline,
                    };
                    let online = matches!(reach, Reach::Online(_));
                    settings
                        .connections
                        .machines
                        .reach
                        .insert(id.clone(), reach);
                    if online && settings.page {
                        settings.load_machine_agents(id, cx);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// "Adicionar máquina": pairs from the pasted link.
    pub(super) fn add_machine(&mut self, cx: &mut Context<Self>) {
        let link = self
            .connections
            .machine_link
            .read(cx)
            .text()
            .trim()
            .to_string();
        let Some(api) = self.general.api() else {
            return;
        };
        if link.is_empty() || self.connections.machines.pairing {
            return;
        }
        self.connections.machines.pairing = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let paired = cx
                .background_executor()
                .spawn(async move { api.pair_machine(&link) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                settings.connections.machines.pairing = false;
                match paired {
                    Ok(machine) => {
                        let field = settings.connections.machine_link.clone();
                        field.update(cx, |input, cx| input.set_text(String::new(), cx));
                        Toaster::success(format!("{} pareada", machine.name), cx);
                        settings.load_machines(cx);
                    }
                    Err(error) => Toaster::error(pairing_error(error), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn remove_machine(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        self.connections.machines.removing = Some(id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let asked = id.clone();
            let removed = cx
                .background_executor()
                .spawn(async move { api.remove_machine(&asked) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                settings.connections.machines.removing = None;
                match removed {
                    Ok(_) => {
                        settings.connections.machines.list.retain(|m| m.id != id);
                        settings.connections.machines.reach.remove(&id);
                        settings.connections.machines.agents.remove(&id);
                    }
                    Err(error) => Toaster::error(message(error, "Falha ao remover a máquina"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// "Colar link de outro DCC": pairing with a DCC that is already
    /// installed, from the link it shows.
    pub(super) fn link_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let machines = &self.connections.machines;
        let empty = self
            .connections
            .machine_link
            .read(cx)
            .text()
            .trim()
            .is_empty();
        div()
            .debug_selector(|| "settings-machine-link-section".into())
            .px(px(16.0))
            .pb(px(14.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .children(STEPS.iter().enumerate().map(|(index, step)| {
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(14.0))
                                    .text_color(colors.muted_foreground)
                                    .child(format!("{}.", index + 1)),
                            )
                            .child(div().flex_1().min_w_0().child(*step))
                    })),
            )
            .child(
                div()
                    .mt(px(10.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .debug_selector(|| "settings-machine-link".into())
                            .flex_1()
                            .min_w_0()
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(colors.border)
                            .bg(colors.background)
                            .p(px(8.0))
                            .font_family(cx.theme().fonts.mono.clone())
                            .text_size(px(12.0))
                            .child(self.connections.machine_link.clone()),
                    )
                    .child(
                        Button::new("settings-machine-add")
                            .size(ButtonSize::Sm)
                            .text_size(12.0)
                            .disabled(empty || machines.pairing)
                            .on_click(cx.listener(|settings, _, _, cx| settings.add_machine(cx)))
                            .child(if machines.pairing {
                                icon_label(
                                    spinner("settings-machine-pairing", 14.0).into_any_element(),
                                    "Aguardando aprovação na máquina…",
                                )
                            } else {
                                icon_label(
                                    Icon::new("plus").size(14.0).into_any_element(),
                                    "Adicionar máquina",
                                )
                            }),
                    ),
            )
            .into_any_element()
    }
}
