//! What Provedores shows "em [máquina ▾]": the picker of where, then the
//! machine's agents down the left and the chosen one beside them (its state
//! there, "Ligado", who it runs as, its plan usage and models).

use dcc_core::domain::provider::ProviderDescriptor;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::super::Settings;
use super::on_machine::{ReadState, Updates};
use super::view::detail_section;
use crate::data::machine_agents::{AgentState, MachineAgent, agent_state};
use crate::i18n::Translate;
use crate::project::ProviderIcon;
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use crate::ui::popover::{Popover, PopoverAlign};
use crate::ui::{Icon, Switch, card_shadow};

/// How an agent's state reads in the list, and its dot.
fn state_line(state: &AgentState, who: Option<&str>) -> (String, gpui::Hsla) {
    let amber = tw::AMBER_500.hsla();
    match state {
        AgentState::Ready => (
            who.map_or_else(|| "Pronto".to_string(), |who| format!("Pronto · {who}")),
            tw::EMERALD_500.hsla(),
        ),
        AgentState::NotInstalled => ("Não instalado".into(), amber.opacity(0.5)),
        AgentState::SignedOut => ("Precisa entrar".into(), amber),
        AgentState::Off => ("Desligado".into(), amber.opacity(0.3)),
        AgentState::Problem(_) => ("Com problema".into(), amber),
    }
}

impl Settings {
    /// The machine's name, or none for this computer.
    fn place_name(&self) -> Option<String> {
        let id = self.providers.machine.place.as_deref()?;
        Some(
            self.connections
                .machines
                .list
                .iter()
                .find(|machine| machine.id == id)
                .map_or_else(
                    || "outra máquina".to_string(),
                    |machine| machine.name.clone(),
                ),
        )
    }

    /// "PROVEDORES em [Este Mac ▾]" over the list.
    pub(in crate::screens::settings) fn providers_place_header(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let shown = self.place_name().unwrap_or_else(|| "Este Mac".into());
        let trigger = div()
            .id("providers-place")
            .debug_selector(|| "providers-place".into())
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(6.0))
            .cursor_pointer()
            .hover(|trigger| trigger.bg(colors.background.opacity(0.6)))
            .text_size(px(12.0))
            .text_color(colors.foreground)
            .child(div().truncate().child(shown))
            .child(
                Icon::new("chevron-down")
                    .size(12.0)
                    .color(colors.muted_foreground),
            );
        let mut places: Vec<(Option<String>, String, bool)> = vec![(None, "Este Mac".into(), true)];
        places.extend(self.connections.machines.list.iter().map(|machine| {
            (
                Some(machine.id.clone()),
                machine.name.clone(),
                machine.connected,
            )
        }));
        let chosen = self.providers.machine.place.clone();
        let entity = cx.entity().downgrade();
        let rows: Vec<AnyElement> = places
            .into_iter()
            .map(|(id, name, connected)| {
                let selector = format!("providers-place-{}", id.as_deref().unwrap_or("this-mac"));
                let checked = id == chosen;
                let entity = entity.clone();
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .hover(|row| row.bg(colors.accent.opacity(0.6)))
                    .text_size(px(12.5))
                    .child(
                        div()
                            .flex_none()
                            .size(px(6.0))
                            .rounded_full()
                            .bg(if connected {
                                tw::EMERALD_500.hsla()
                            } else {
                                colors.muted_foreground.opacity(0.4)
                            }),
                    )
                    .child(div().flex_1().truncate().child(name))
                    .when(checked, |row| {
                        row.child(Icon::new("check").size(12.0).color(colors.foreground))
                    })
                    .on_click(move |_, _, cx| {
                        let id = id.clone();
                        let _ =
                            entity.update(cx, |settings, cx| settings.set_providers_place(id, cx));
                    })
                    .into_any_element()
            })
            .collect();
        let entity = cx.entity().downgrade();
        let menu = Popover::new(
            "providers-place-menu",
            self.providers.machine.menu_open,
            trigger,
            move |_, _| {
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(200.0))
                    .children(rows)
                    .into_any_element()
            },
            move |open, _, cx| {
                let _ = entity.update(cx, |settings, cx| {
                    settings.providers.machine.menu_open = open;
                    if open && settings.connections.machines.list.is_empty() {
                        settings.load_machines(cx);
                    }
                    cx.notify();
                });
            },
        )
        .align(PopoverAlign::Start);
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .px(px(6.0))
            .pt(px(4.0))
            .pb(px(8.0))
            .child(
                div()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.muted_foreground)
                    .child("PROVEDORES"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .text_size(px(12.0))
                    .text_color(colors.muted_foreground)
                    .child("em")
                    .child(menu),
            )
            .into_any_element()
    }

    /// The page for a machine: its agents and the chosen one.
    pub(in crate::screens::settings) fn machine_providers_page(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let edge = crate::ui::surface_edge(cx.theme());
        let on = &self.providers.machine;
        let place = self.place_name().unwrap_or_default();
        let current = on.current().cloned();
        let list: Vec<AnyElement> = on
            .catalog
            .iter()
            .map(|provider| {
                let active = current.as_ref().is_some_and(|c| c.id == provider.id);
                self.machine_rail_item(provider, active, cx)
            })
            .collect();
        let note = match &on.read {
            ReadState::Reading if on.catalog.is_empty() => {
                Some(format!("Lendo os agentes de {place}…"))
            }
            ReadState::Failed(error) => Some(format!("{place} não respondeu: {error}")),
            _ => None,
        };
        let detail = match current {
            Some(provider) => self.machine_provider_detail(&provider, &place, cx),
            None => div().into_any_element(),
        };
        div()
            .debug_selector(|| "settings-providers-machine".into())
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                div()
                    .id("providers-page-list")
                    .flex_none()
                    .w(px(248.0))
                    .h_full()
                    .overflow_y_scroll()
                    .border_r_1()
                    .border_color(edge)
                    .bg(colors.muted.opacity(0.25))
                    .p(px(8.0))
                    .child(self.providers_place_header(cx))
                    .children(note.map(|note| {
                        div()
                            .debug_selector(|| "providers-machine-note".into())
                            .px(px(10.0))
                            .py(px(8.0))
                            .text_size(px(12.0))
                            .text_color(colors.muted_foreground)
                            .child(note)
                    }))
                    .child(div().flex().flex_col().gap(px(4.0)).children(list)),
            )
            .child(
                div()
                    .id("providers-page-detail")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(div().max_w(px(860.0)).child(detail)),
            )
            .into_any_element()
    }

    fn machine_rail_item(
        &self,
        provider: &ProviderDescriptor,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let state = agent_state(provider);
        let who = self.providers.machine.who.get(&provider.id.0);
        let (line, dot) = state_line(&state, who.map(String::as_str));
        let id = provider.id.0.clone();
        let selector = format!("settings-machine-provider-{id}");
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .flex()
            .items_center()
            .gap(px(10.0))
            .rounded(px(10.0))
            .px(px(10.0))
            .py(px(8.0))
            .cursor_pointer()
            .map(|item| {
                if active {
                    item.bg(colors.background)
                        .shadow(card_shadow())
                        .border_1()
                        .border_color(colors.border.opacity(0.6))
                } else {
                    item.border_1()
                        .border_color(gpui::transparent_black())
                        .hover(|item| item.bg(colors.background.opacity(0.6)))
                }
            })
            .on_click(cx.listener(move |settings, _, _, cx| {
                settings.providers.machine.chosen = Some(id.clone());
                cx.notify();
            }))
            .child(ProviderIcon::new(&provider.id.0).size(16.0).opacity(
                if state == AgentState::Ready {
                    1.0
                } else {
                    0.45
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.0))
                            .text_color(colors.foreground.opacity(if active { 1.0 } else { 0.85 }))
                            .when(active, |label| label.font_weight(FontWeight::MEDIUM))
                            .child(provider.label.clone()),
                    )
                    .child(
                        div()
                            .mt(px(2.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(11.0))
                            .text_color(colors.muted_foreground)
                            .child(div().flex_none().size(px(6.0)).rounded_full().bg(dot))
                            .child(div().truncate().child(line)),
                    ),
            )
            .into_any_element()
    }

    fn machine_provider_detail(
        &self,
        provider: &ProviderDescriptor,
        place: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let on = &self.providers.machine;
        let id = provider.id.0.clone();
        let state = agent_state(provider);
        let who = on.who.get(&id).cloned();
        let (line, dot) = state_line(&state, None);
        let problem = match &state {
            AgentState::Problem(reason) => Some(reason.clone()),
            _ => None,
        };
        let machine_id = on.place.clone().unwrap_or_default();
        let agent = MachineAgent {
            id: id.clone(),
            label: provider.label.clone(),
            state: state.clone(),
            signed_in_as: who.clone(),
        };
        let setup = self.setup_button(&machine_id, &agent, cx);
        let pending = on.pending.contains(&id);
        let error = on.errors.get(&id).cloned();
        let header = div()
            .flex()
            .items_start()
            .gap(px(12.0))
            .px(px(24.0))
            .pt(px(24.0))
            .pb(px(20.0))
            .child(div().mt(px(2.0)).child(ProviderIcon::new(&id).size(20.0)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(provider.label.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(colors.muted_foreground)
                                    .child(format!("em {place}")),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(6.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(12.0))
                            .text_color(colors.muted_foreground)
                            .child(div().size(px(6.0)).rounded_full().bg(dot))
                            .child(line),
                    )
                    .children(problem.map(|problem| {
                        div()
                            .mt(px(8.0))
                            .text_size(px(12.0))
                            .line_height(px(19.5))
                            .text_color(tw::AMBER_500.hsla())
                            .child(problem)
                    })),
            )
            .children(setup)
            .child({
                let toggle_id = id.clone();
                let this = cx.entity().downgrade();
                Switch::new("settings-machine-provider-enabled", provider.enabled)
                    .disabled(pending)
                    .on_toggle(move |on, _, cx| {
                        let id = toggle_id.clone();
                        let _ = this.update(cx, |settings, cx| {
                            settings.set_machine_availability(id, on, cx)
                        });
                    })
            });
        let account = div()
            .debug_selector(|| "settings-machine-provider-account".into())
            .text_size(px(12.5))
            .text_color(colors.foreground)
            .child(match (&who, &state) {
                (Some(who), _) => who.clone(),
                (None, AgentState::Ready) => {
                    format!("A conta em que o {} entrou em {place}.", provider.label)
                }
                _ => "Ninguém entrou ainda.".into(),
            });
        let usage = on.usage.get(&id).map(|usage| {
            let windows: Vec<String> = usage
                .windows
                .iter()
                .map(|window| {
                    let label = match crate::data::provider_usage::window_label(window) {
                        Ok(key) => cx.t(&format!("settings.model.{key}")).to_string(),
                        Err(spelled) => spelled,
                    };
                    format!("{label}: {:.0}% usado", window.used_percent)
                })
                .collect();
            detail_section(
                "Uso do plano".into(),
                None,
                div()
                    .text_size(px(12.5))
                    .child(windows.join(" · "))
                    .into_any_element(),
                cx,
            )
        });
        let update = (state != AgentState::NotInstalled)
            .then(|| self.machine_update_section(&id, &provider.label, place, cx));
        let models: Vec<String> = provider
            .models
            .iter()
            .map(|model| model.label.clone())
            .collect();
        div()
            .debug_selector(|| "settings-machine-provider-detail".into())
            .child(header)
            .children(error.map(|error| {
                div()
                    .px(px(24.0))
                    .pb(px(12.0))
                    .text_size(px(12.0))
                    .text_color(colors.destructive)
                    .child(error)
            }))
            .child(detail_section(
                "Conta".into(),
                Some(format!("Quem roda as tarefas do {} em {place}.", provider.label).into()),
                account.into_any_element(),
                cx,
            ))
            .children(usage)
            .children(update)
            .when(!models.is_empty(), |detail| {
                detail.child(detail_section(
                    "Modelos".into(),
                    Some(format!("Lidos da CLI de {place}.").into()),
                    div()
                        .text_size(px(12.5))
                        .child(models.join(", "))
                        .into_any_element(),
                    cx,
                ))
            })
            .into_any_element()
    }

    /// "Atualização": the CLI's version there and, when newer is out, an
    /// update run in a shell of the machine.
    fn machine_update_section(
        &self,
        id: &str,
        label: &str,
        place: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::ui::{Button, ButtonSize, ButtonVariant};
        use dcc_providers::cli_updates::short_version;
        let colors = cx.theme().colors.clone();
        let text = |text: String| {
            div()
                .debug_selector(|| "settings-machine-provider-update".into())
                .text_size(px(12.5))
                .text_color(colors.foreground)
                .child(text)
                .into_any_element()
        };
        let content = match &self.providers.machine.updates {
            Updates::Checking => text("Conferindo se há versão nova…".into()),
            Updates::Failed(error) => text(error.clone()),
            Updates::Found(found) => match found.get(id) {
                None => text("Em dia.".into()),
                Some(update) => {
                    let command = update.terminal_command.clone();
                    let (machine_id, agent_id, agent_label) = (
                        self.providers.machine.place.clone().unwrap_or_default(),
                        id.to_string(),
                        label.to_string(),
                    );
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(text(format!(
                            "{} instalada · {} disponível",
                            short_version(&update.installed),
                            short_version(&update.latest)
                        )))
                        .child(
                            Button::new(SharedString::from(format!("machine-cli-update-{id}")))
                                .variant(ButtonVariant::Outline)
                                .size(ButtonSize::Sm)
                                .text_size(12.0)
                                .disabled(self.connections.machines.setup.is_some())
                                .on_click(cx.listener(move |settings, _, window, cx| {
                                    settings.run_on_machine(
                                        &machine_id,
                                        &agent_id,
                                        &agent_label,
                                        "Atualizar",
                                        &command,
                                        window,
                                        cx,
                                    )
                                }))
                                .child("Atualizar"),
                        )
                        .into_any_element()
                }
            },
        };
        detail_section(
            "Atualização".into(),
            Some(format!("A versão do {label} em {place}.").into()),
            content,
            cx,
        )
    }
}
