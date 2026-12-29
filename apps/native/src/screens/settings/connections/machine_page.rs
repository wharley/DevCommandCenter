//! The Máquinas page as the rail mockup draws it
//! (`docs/mockups/trilho-lateral.html`, screen 2, local): the machines in a
//! list beside the page ("Este Mac" first, "+ Adicionar servidor…" last)
//! and the chosen one's page: whether it answers, its system and version,
//! and its agents as its own catalog reports them.

use crate::i18n::{say, say_with};
use gpui::{AnyElement, Context, FontWeight, Hsla, SharedString, div, prelude::*, px};

use super::super::Settings;
use super::machines::Reach;
use super::view::card;
use crate::data::machine_agents::{AgentState, MachineAgent};
use crate::data::machines::Machine;
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Icon, card_shadow, spinner,
};

/// The page beside the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::screens::settings) enum Choice {
    ThisMac,
    Machine(String),
    /// "Colar link de outro DCC".
    Link,
}

/// A machine's agents since the page asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::screens::settings) enum Agents {
    Reading,
    Read(Vec<MachineAgent>),
    Failed(String),
}

/// The name the person gave wins; a machine paired without one
/// ("DCC AB12-…") shows its own once it answered.
pub(super) fn machine_name(machine: &Machine, reach: Option<&Reach>) -> String {
    match reach {
        Some(Reach::Online(card)) if machine.name.starts_with("DCC ") && !card.name.is_empty() => {
            card.name.clone()
        }
        _ => machine.name.clone(),
    }
}

/// "1 agente", "3 prontos".
fn counted(key: &str, count: usize) -> String {
    match count {
        1 => say(&format!("{key}One")),
        _ => say_with(&format!("{key}Many"), &[("count", &count)]),
    }
}

impl Settings {
    #[cfg(test)]
    pub(in crate::screens::settings) fn health_line_for_test(&self, key: &str) -> Option<String> {
        self.health_line(key)
    }

    /// "3 tarefas rodando · 41%" once the machine's health was read.
    fn health_line(&self, key: &str) -> Option<String> {
        match self.connections.machines.health.read.get(key)? {
            super::machine_health::HealthRead::Read(health) => {
                super::machine_health_view::list_line(health)
            }
            super::machine_health::HealthRead::Failed(_) => None,
        }
    }

    /// The machine whose page shows, if a machine's does: the one chosen,
    /// or the first when none was.
    pub(super) fn shown_machine(&self) -> Option<&Machine> {
        let machines = &self.connections.machines;
        match &machines.chosen {
            None => machines.list.first(),
            Some(Choice::Machine(id)) => machines
                .list
                .iter()
                .find(|machine| &machine.id == id)
                .or(machines.list.first()),
            Some(Choice::ThisMac | Choice::Link) => None,
        }
    }

    fn showing(&self) -> Choice {
        match (&self.connections.machines.chosen, self.shown_machine()) {
            (Some(Choice::Link), _) => Choice::Link,
            (_, Some(machine)) => Choice::Machine(machine.id.clone()),
            _ => Choice::ThisMac,
        }
    }

    /// A row of the list: leaves "Adicionar servidor" when its form is
    /// open (not while it runs).
    fn choose_machine(&mut self, choice: Choice, cx: &mut Context<Self>) {
        if self.connections.servers.adding.is_some() {
            self.close_server(cx);
            if self.connections.servers.adding.is_some() {
                return;
            }
        }
        if let Choice::Machine(id) = &choice
            && matches!(
                self.connections.machines.reach.get(id),
                Some(Reach::Online(_))
            )
            && !self.connections.machines.agents.contains_key(id)
        {
            self.load_machine_agents(id.clone(), cx);
        }
        self.connections.machines.chosen = Some(choice);
        cx.notify();
    }

    /// Asked when the machine answers, and by "Conferir de novo".
    pub(in crate::screens::settings) fn load_machine_agents(
        &mut self,
        id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(api) = self.general.api() else {
            return;
        };
        let agents = &mut self.connections.machines.agents;
        if agents.get(&id) == Some(&Agents::Reading) {
            return;
        }
        agents.insert(id.clone(), Agents::Reading);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let asked = id.clone();
            let read = cx
                .background_executor()
                .spawn(async move { api.machine_agents(&asked) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let agents = match read {
                    Ok(agents) => {
                        settings.auto_prepare(&id, &agents, cx);
                        settings.load_code_accounts(Some(id.clone()), cx);
                        Agents::Read(agents)
                    }
                    Err(error) => {
                        Agents::Failed(super::message(error, &say("machines.page.agentsFailed")))
                    }
                };
                settings
                    .connections
                    .machines
                    .agents
                    .insert(id.clone(), agents);
                settings.agents_read(&id, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn machines_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let edge = crate::ui::surface_edge(cx.theme());
        let detail = match &self.connections.servers.adding {
            Some(super::servers::Adding::Form) => self.server_form(cx),
            Some(_) => self.server_steps(cx),
            None => match self.showing() {
                Choice::Link => card(cx)
                    .child(
                        div()
                            .px(px(16.0))
                            .pt(px(14.0))
                            .pb(px(10.0))
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(say("machines.page.pasteLink")),
                    )
                    .child(self.link_section(cx))
                    .into_any_element(),
                Choice::Machine(id) => self.machine_page(&id, cx),
                Choice::ThisMac => self.this_mac_page(cx),
            },
        };
        div()
            .debug_selector(|| "settings-machines".into())
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                div()
                    .id("machines-page-list")
                    .flex_none()
                    .w(px(248.0))
                    .h_full()
                    .overflow_y_scroll()
                    .border_r_1()
                    .border_color(edge)
                    .bg(colors.muted.opacity(0.25))
                    .p(px(8.0))
                    .child(self.machines_list(cx)),
            )
            .child(
                div()
                    .id("machines-page-detail")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(px(28.0))
                    .pt(px(22.0))
                    .pb(px(30.0))
                    .child(div().max_w(px(860.0)).child(detail)),
            )
            .into_any_element()
    }

    fn machines_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let colors = &theme.colors;
        let machines = &self.connections.machines;
        let adding = self.connections.servers.adding.is_some();
        let showing = self.showing();
        let head = div()
            .flex()
            .items_center()
            .px(px(10.0))
            .pt(px(4.0))
            .pb(px(6.0))
            .child(
                div()
                    .flex_1()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.muted_foreground)
                    .child(say("machines.page.list")),
            )
            .child(
                div()
                    .id("settings-machines-plus")
                    .debug_selector(|| "settings-machines-plus".into())
                    .cursor_pointer()
                    .rounded(px(6.0))
                    .p(px(2.0))
                    .hover(|plus| plus.bg(colors.background.opacity(0.6)))
                    .on_click(cx.listener(|settings, _, _, cx| settings.open_add_server(true, cx)))
                    .child(Icon::new("plus").size(14.0).color(colors.foreground)),
            );
        let this_mac = self.list_row(
            "settings-machine-this-mac".into(),
            Icon::new("laptop")
                .size(16.0)
                .color(colors.muted_foreground)
                .into_any_element(),
            None,
            say("machines.common.thisMac").into(),
            {
                let line = self.health_line(super::machine_health::THIS_MAC);
                match (line, self.connections.machines.screen_only.on) {
                    (Some(line), true) => {
                        say_with("machines.page.lineScreenOnly", &[("line", &line)])
                    }
                    (None, true) => say("machines.page.screenOnly"),
                    (Some(line), false) => line,
                    (None, false) => say("machines.page.appHere"),
                }
            }
            .into(),
            !adding && showing == Choice::ThisMac,
            Choice::ThisMac,
            cx,
        );
        let rows: Vec<AnyElement> = machines
            .list
            .iter()
            .map(|machine| {
                let reach = machines.reach.get(&machine.id);
                let (dot, line): (Hsla, String) = match reach {
                    Some(Reach::Online(card)) => (
                        StateTone::Done.text(&theme),
                        self.health_line(&machine.id)
                            .unwrap_or_else(|| format!("online · {}", card.label())),
                    ),
                    Some(Reach::Offline) => (
                        colors.muted_foreground.opacity(0.5),
                        say("machines.common.offline"),
                    ),
                    _ => (
                        colors.muted_foreground.opacity(0.5),
                        say("machines.page.checking"),
                    ),
                };
                self.list_row(
                    format!("settings-machine-{}", machine.id).into(),
                    Icon::new("server")
                        .size(16.0)
                        .color(colors.muted_foreground)
                        .into_any_element(),
                    Some(dot),
                    machine_name(machine, reach).into(),
                    line.into(),
                    !adding && showing == Choice::Machine(machine.id.clone()),
                    Choice::Machine(machine.id.clone()),
                    cx,
                )
            })
            .collect();
        let action = |id: &'static str, label: String, active: bool| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex()
                .items_center()
                .gap(px(10.0))
                .rounded(px(10.0))
                .px(px(10.0))
                .py(px(7.0))
                .cursor_pointer()
                .text_size(px(12.5))
                .text_color(if active {
                    colors.foreground
                } else {
                    colors.muted_foreground
                })
                .when(active, |row| {
                    row.bg(colors.background).shadow(card_shadow())
                })
                .when(!active, |row| {
                    row.hover(|row| row.bg(colors.background.opacity(0.6)))
                })
                .child(div().w(px(16.0)).flex().justify_center().child("+"))
                .child(label)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(head)
            .child(this_mac)
            .children(rows)
            .child(
                div().mt(px(6.0)).child(
                    action(
                        "settings-server-add",
                        say("machines.page.addServerMore"),
                        adding,
                    )
                    .on_click(cx.listener(|settings, _, _, cx| settings.open_add_server(true, cx))),
                ),
            )
            .child(
                action(
                    "settings-machine-paste-link",
                    say("machines.page.pasteLinkMore"),
                    !adding && showing == Choice::Link,
                )
                .on_click(
                    cx.listener(|settings, _, _, cx| settings.choose_machine(Choice::Link, cx)),
                ),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn list_row(
        &self,
        selector: SharedString,
        icon: AnyElement,
        dot: Option<Hsla>,
        title: SharedString,
        line: SharedString,
        active: bool,
        choice: Choice,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        div()
            .id(selector.clone())
            .debug_selector(move || selector.to_string())
            .flex()
            .items_center()
            .gap(px(10.0))
            .rounded(px(10.0))
            .px(px(10.0))
            .py(px(8.0))
            .cursor_pointer()
            .map(|row| {
                if active {
                    row.bg(colors.background)
                        .shadow(card_shadow())
                        .border_1()
                        .border_color(colors.border.opacity(0.6))
                } else {
                    row.border_1()
                        .border_color(gpui::transparent_black())
                        .hover(|row| row.bg(colors.background.opacity(0.6)))
                }
            })
            .on_click(
                cx.listener(move |settings, _, _, cx| settings.choose_machine(choice.clone(), cx)),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .child(icon)
                    .children(dot.map(|dot| {
                        div()
                            .absolute()
                            .right(px(-2.0))
                            .bottom(px(-2.0))
                            .size(px(7.0))
                            .rounded_full()
                            .border_1()
                            .border_color(colors.background)
                            .bg(dot)
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.0))
                            .when(active, |title| title.font_weight(FontWeight::MEDIUM))
                            .child(title),
                    )
                    .child(
                        div()
                            .mt(px(2.0))
                            .truncate()
                            .text_size(px(11.0))
                            .text_color(colors.muted_foreground)
                            .child(line),
                    ),
            )
            .into_any_element()
    }

    fn page_title(
        &self,
        title: String,
        badges: Vec<Badge>,
        line: String,
        trailing: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        div()
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(10.0))
                    .child(
                        div()
                            .debug_selector(|| "machine-page-title".into())
                            .text_size(px(18.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .children(badges.into_iter().map(|badge| {
                        badge
                            .height(22.0)
                            .padding_x(8.0)
                            .text_size(11.0)
                            .weight(FontWeight::NORMAL)
                    }))
                    .children(trailing),
            )
            .child(
                div()
                    .mt(px(4.0))
                    .text_size(px(12.0))
                    .text_color(colors.muted_foreground)
                    .child(line),
            )
            .into_any_element()
    }

    fn this_mac_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let code = &self.connections.machines.this_computer;
        let line = if code.is_empty() {
            say("machines.page.appHere")
        } else {
            say_with("machines.page.appHereCode", &[("code", &code)])
        };
        div()
            .debug_selector(|| "machine-page-this-mac".into())
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(self.page_title(say("machines.common.thisMac"), Vec::new(), line, None, cx))
            .child(self.screen_only_card(cx))
            .child(self.health_section(super::machine_health::THIS_MAC, cx))
            .child(
                div()
                    .text_size(px(12.5))
                    .line_height(px(19.0))
                    .text_color(colors.muted_foreground)
                    .child(say("machines.page.thisMacHint")),
            )
            .into_any_element()
    }

    fn machine_page(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let machines = &self.connections.machines;
        let Some(machine) = machines.list.iter().find(|machine| machine.id == id) else {
            return div().into_any_element();
        };
        let reach = machines.reach.get(id);
        let (state, variant) = match reach {
            Some(Reach::Online(_)) => (say("machines.page.connected"), BadgeVariant::Success),
            Some(Reach::Offline) => (say("machines.page.offlineBadge"), BadgeVariant::Outline),
            _ => (say("machines.common.checking"), BadgeVariant::Outline),
        };
        let up = match machines.health.read.get(id) {
            Some(super::machine_health::HealthRead::Read(health)) => {
                super::machine_health_view::uptime(health.uptime_secs)
                    .map(|up| format!(" · {up}"))
                    .unwrap_or_default()
            }
            _ => String::new(),
        };
        let line = match reach {
            Some(Reach::Online(card)) => say_with(
                "machines.page.labelCode",
                &[
                    ("label", &card.label()),
                    ("code", &machine.fingerprint),
                    ("up", &up),
                ],
            ),
            _ => say_with("machines.page.code", &[("code", &machine.fingerprint)]),
        };
        let health = matches!(reach, Some(Reach::Online(_))).then(|| self.health_section(id, cx));
        let mut badges = vec![
            Badge::new(state, variant),
            Badge::new(say("machines.page.relayBadge"), BadgeVariant::Outline),
        ];
        if self.ssh_address(id).is_some() {
            badges.push(Badge::new("SSH", BadgeVariant::Outline));
        }
        let removing = machines.removing.as_deref() == Some(id);
        let colors = cx.theme().colors.clone();
        let remove = {
            let id = id.to_string();
            Button::new(SharedString::from(format!("settings-machine-remove-{id}")))
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .text_size(12.0)
                .disabled(removing)
                .on_click(
                    cx.listener(move |settings, _, _, cx| settings.remove_machine(id.clone(), cx)),
                )
                .child(say("machines.page.removeHere"))
        };
        div()
            .debug_selector({
                let id = id.to_string();
                move || format!("machine-page-{id}")
            })
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(self.page_title(
                machine_name(machine, reach),
                badges,
                line,
                self.ready_pill(id, cx),
                cx,
            ))
            .children(health)
            .child(self.agents_card(id, cx))
            .children(self.always_on_card(id, cx))
            .children(self.memory_card(id, cx))
            .children(self.simulator_card(id, cx))
            .child(self.ssh_route_card(id, cx))
            .child(self.upkeep_card(id, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .pt(px(10.0))
                    .border_t_1()
                    .border_color(colors.border.opacity(0.6))
                    .child(div().flex_1())
                    .child(remove),
            )
            .into_any_element()
    }

    /// "Agentes": how many the machine has and how many are ready; each
    /// one's accounts, install and login live in Provedores and in
    /// "Preparar a máquina".
    fn agents_card(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let machines = &self.connections.machines;
        let reach = machines.reach.get(id);
        let online = matches!(reach, Some(Reach::Online(_)));
        let read = machines.agents.get(id);
        let snapshot = self.prepare_snapshot(id);
        let (marks, line): (Vec<AnyElement>, String) = match read {
            Some(Agents::Read(agents)) => {
                let installed: Vec<&MachineAgent> = agents
                    .iter()
                    .filter(|agent| agent.state != AgentState::NotInstalled)
                    .collect();
                let ready = installed
                    .iter()
                    .filter(|agent| agent.state == AgentState::Ready)
                    .count();
                let installing = snapshot
                    .agents
                    .values()
                    .filter(|step| step.running())
                    .count();
                let mut line = format!(
                    "{} · {}",
                    counted("machines.page.agent", installed.len()),
                    counted("machines.page.ready", ready)
                );
                if installing > 0 {
                    line.push_str(&say_with(
                        "machines.page.installing",
                        &[("installing", &installing)],
                    ));
                }
                let marks = installed
                    .iter()
                    .map(|agent| {
                        div()
                            .opacity(if agent.state == AgentState::Ready {
                                1.0
                            } else {
                                0.55
                            })
                            .child(super::machine_sign_in::mark_box(&agent.id, 24.0, cx))
                            .into_any_element()
                    })
                    .collect();
                (marks, line)
            }
            Some(Agents::Failed(error)) => (
                Vec::new(),
                say_with("machines.page.agentsFailedWhy", &[("error", &error)]),
            ),
            Some(Agents::Reading) => (
                vec![spinner("machine-agents-reading", 14.0).into_any_element()],
                say("machines.page.agentsReading"),
            ),
            None if online => (Vec::new(), say("machines.page.agentsUnread")),
            None if !matches!(reach, Some(Reach::Offline)) => {
                (Vec::new(), say("machines.page.asking"))
            }
            None => (Vec::new(), say("machines.page.notAnswering")),
        };
        let reading = read == Some(&Agents::Reading);
        let again = {
            let id = id.to_string();
            Button::new("machine-agents-again")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .text_size(12.0)
                .disabled(reading || !online)
                .on_click(cx.listener(move |settings, _, _, cx| {
                    settings.load_machine_agents(id.clone(), cx)
                }))
                .child(say("machines.page.checkAgain"))
        };
        let in_providers = {
            let id = id.to_string();
            Button::new("machine-agents-providers")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .text_size(12.0)
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(crate::screens::settings::SettingsEvent::ProvidersOnMachine(
                        id.clone(),
                    ))
                }))
                .child(say("machines.page.openProviders"))
        };
        card(cx)
            .debug_selector(|| "machine-agents".into())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(16.0))
                    .py(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(say("machines.page.agents")),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "machine-agents-summary".into())
                                    .mt(px(2.0))
                                    .truncate()
                                    .text_size(px(12.0))
                                    .text_color(colors.muted_foreground)
                                    .child(line),
                            ),
                    )
                    .child(div().flex().items_center().gap(px(4.0)).children(marks))
                    .child(again)
                    .child(in_providers),
            )
            .into_any_element()
    }
}
