//! What Provedores shows with a machine chosen
//! (`docs/mockups/provedores-preparar-maquina.html`, screen 1, local): the
//! machine's agents down the left, as each one reads there, and the chosen
//! one beside them in the same cards as this Mac's (accounts, plan usage,
//! update, models). Only the data comes from the machine.

use dcc_core::domain::provider::ProviderDescriptor;
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::super::Settings;
use super::detail_card::{
    ChipTone, account_row, card, chip, detail_head, hairlines, head_note, list_group, list_row,
    list_separator, pair, status_line, usage_bar, where_pill,
};
use super::on_machine::{ReadState, Updates};
use crate::data::machine_agents::{AgentState, MachineAgent, agent_state};
use crate::data::machine_providers::{line, split};
use crate::data::provider_accounts::of_provider;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Switch};

impl Settings {
    /// The machine's name, or none for this computer.
    fn place_name(&self) -> Option<String> {
        let id = self.providers.machine.place.as_deref()?;
        Some(self.machine_display_name(id))
    }

    /// The page for a machine: its agents and the chosen one.
    pub(in crate::screens::settings) fn machine_providers_page(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let edge = crate::ui::surface_edge(cx.theme());
        let on = &self.providers.machine;
        let machine_id = on.place.clone().unwrap_or_default();
        let place = self.place_name().unwrap_or_default();
        let current = on.current().cloned();
        let snapshot = self.prepare_snapshot(&machine_id);
        let uses = self.connections.machines.prepare.mac_uses.as_deref();
        let (shown, others) = split(&on.catalog, uses, &snapshot);
        let rows: Vec<AnyElement> = shown
            .iter()
            .map(|provider| {
                let chosen = current.as_ref().is_some_and(|c| c.id == provider.id);
                let read = line(provider, &snapshot, on.accounts.signed_in(&provider.id.0));
                let id = provider.id.0.clone();
                let spinner = format!("machine-provider-installing-{id}");
                list_row(
                    format!("settings-machine-provider-{id}"),
                    crate::screens::settings::connections::mark_box(&id, 28.0, cx),
                    provider.label.clone(),
                    status_line(&read, &spinner, cx),
                    chosen,
                    cx,
                )
                .on_click(cx.listener(move |settings, _, _, cx| {
                    settings.providers.machine.chosen = Some(id.clone());
                    cx.notify();
                }))
                .into_any_element()
            })
            .collect();
        let rest = (!others.is_empty()).then(|| {
            let machine = machine_id.clone();
            let mark = div()
                .flex_none()
                .size(px(28.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(colors.border)
                .bg(colors.card)
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new("terminal").size(14.0).color(colors.muted_foreground))
                .into_any_element();
            let quiet = div()
                .text_size(px(11.0))
                .text_color(colors.muted_foreground)
                .child("Instale quando quiser")
                .into_any_element();
            vec![
                list_separator(cx),
                list_group("Não usados neste Mac", cx),
                list_row(
                    "settings-machine-provider-others".into(),
                    mark,
                    "Outros CLIs".into(),
                    quiet,
                    false,
                    cx,
                )
                .on_click(cx.listener(move |settings, _, _, cx| {
                    settings.open_ready_sheet(&machine, cx)
                }))
                .into_any_element(),
            ]
        });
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
                    .w(px(260.0))
                    .h_full()
                    .overflow_y_scroll()
                    .border_r_1()
                    .border_color(edge)
                    .bg(colors.muted.opacity(0.25))
                    .px(px(8.0))
                    .py(px(10.0))
                    .child(
                        div()
                            .debug_selector(|| "providers-machine-hostnote".into())
                            .mx(px(6.0))
                            .mt(px(2.0))
                            .mb(px(10.0))
                            .flex()
                            .items_start()
                            .gap(px(6.0))
                            .text_size(px(11.0))
                            .line_height(px(16.0))
                            .text_color(colors.muted_foreground)
                            .child(
                                div().pt(px(1.0)).child(
                                    Icon::new("server")
                                        .size(12.0)
                                        .color(colors.muted_foreground),
                                ),
                            )
                            .child(div().flex_1().min_w_0().child(format!(
                                "Mostrando o que está na {place}. O que está neste Mac não muda."
                            ))),
                    )
                    .children(note.map(|note| {
                        div()
                            .debug_selector(|| "providers-machine-note".into())
                            .px(px(8.0))
                            .py(px(8.0))
                            .text_size(px(12.0))
                            .text_color(colors.muted_foreground)
                            .child(note)
                    }))
                    .child(div().flex().flex_col().gap(px(1.0)).children(rows))
                    .children(rest.into_iter().flatten()),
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
        let machine_id = on.place.clone().unwrap_or_default();
        let agent = MachineAgent {
            id: id.clone(),
            label: provider.label.clone(),
            state: state.clone(),
            signed_in_as: on.who.get(&id).cloned(),
        };
        let pending = on.pending.contains(&id);
        // Under the title: its version and folder there, else its state.
        let mut under = Vec::new();
        match (on.versions.get(&id), &state) {
            (Some(cli), _) => under.push(head_note(
                format!(
                    "Versão {} · em {}",
                    dcc_providers::cli_updates::short_version(&cli.version),
                    cli.folder
                ),
                cx,
            )),
            (None, AgentState::NotInstalled) => {
                under.push(head_note(format!("Não está instalado na {place}."), cx))
            }
            _ => {}
        }
        let step = self.prepare_step(&machine_id, &id).cloned();
        let installing = step.as_ref().is_some_and(|step| step.running());
        if let (
            Some(crate::data::machine_prepare::Step::Failed { message }),
            AgentState::NotInstalled | AgentState::Problem(_),
        ) = (&step, &state)
        {
            under.push(
                div()
                    .mt(px(6.0))
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .text_color(tw::AMBER_500.hsla())
                    .child(format!("Não instalou: {message}"))
                    .into_any_element(),
            );
        } else if let AgentState::Problem(reason) = &state {
            under.push(
                div()
                    .mt(px(6.0))
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .text_color(tw::AMBER_500.hsla())
                    .child(reason.clone())
                    .into_any_element(),
            );
        }
        if let Some(error) = on.errors.get(&id) {
            under.push(
                div()
                    .mt(px(6.0))
                    .text_size(px(12.0))
                    .text_color(colors.destructive)
                    .child(error.clone())
                    .into_any_element(),
            );
        }
        let mut trailing: Vec<AnyElement> = Vec::new();
        // Signing in goes by the Contas card when the agent keeps several.
        if !installing && (state != AgentState::SignedOut || !provider.capabilities.supports_accounts)
        {
            trailing.extend(self.setup_button(&machine_id, &agent, cx));
        }
        trailing.push(
            div()
                .flex_none()
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(if pending {
                    "Salvando…"
                } else if provider.enabled {
                    "Ligado"
                } else {
                    "Desligado"
                })
                .into_any_element(),
        );
        trailing.push({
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
                .into_any_element()
        });
        let head = detail_head(
            crate::screens::settings::connections::mark_box(&id, 40.0, cx),
            provider.label.clone(),
            where_pill("server", format!("na {place}"), cx),
            under,
            trailing,
            cx,
        );
        let installed = state != AgentState::NotInstalled;
        let accounts = installed.then(|| self.machine_accounts_card(provider, place, cx));
        let usage = self.machine_usage_card(provider, cx);
        let update = installed.then(|| self.machine_update_card(&id, &provider.label, cx));
        let models = (!provider.models.is_empty()).then(|| {
            card(
                "Modelos".into(),
                Some(format!("Lidos do {} da {place}", short_label(&provider.label)).into()),
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(provider.models.iter().map(|model| {
                        if model.recommended {
                            chip(format!("{} · recomendado", model.label), ChipTone::Ok, cx)
                        } else {
                            chip(model.label.clone(), ChipTone::Plain, cx)
                        }
                    }))
                    .into_any_element(),
                cx,
            )
        });
        div()
            .debug_selector(|| "settings-machine-provider-detail".into())
            .flex()
            .flex_col()
            .gap(px(16.0))
            .px(px(28.0))
            .py(px(22.0))
            .child(head)
            .children(accounts)
            .children(pair(usage.into_iter().chain(update).collect()))
            .children(models)
            .into_any_element()
    }

    /// "Contas": the machine's own login and, for an agent that keeps
    /// several, each named account there and "Adicionar conta na VPS".
    fn machine_accounts_card(
        &self,
        provider: &ProviderDescriptor,
        place: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on = &self.providers.machine;
        let machine_id = on.place.clone().unwrap_or_default();
        let id = provider.id.0.clone();
        let label = provider.label.clone();
        let entrar = |account: Option<String>, cx: &mut Context<Self>| {
            let (machine, provider_id, label) = (machine_id.clone(), id.clone(), label.clone());
            let selector = format!(
                "machine-account-sign-in-{}",
                account.as_deref().unwrap_or("default")
            );
            Button::new(SharedString::from(selector))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .text_size(12.0)
                .disabled(self.connections.machines.sign_in.is_some())
                .on_click(cx.listener(move |settings, _, window, cx| {
                    let account = account
                        .clone()
                        .map(crate::screens::settings::connections::ForAccount::Existing);
                    settings.sign_in_on_machine(
                        &machine,
                        &provider_id,
                        &label,
                        account,
                        window,
                        cx,
                    )
                }))
                .child("Entrar")
                .into_any_element()
        };
        let connected = |cx: &mut Context<Self>| {
            chip("Conectada".into(), ChipTone::Ok, cx).into_any_element()
        };
        let mut rows = Vec::new();
        if provider.capabilities.supports_accounts {
            let default = on.accounts.status.get(&(id.clone(), None));
            let signed_in = default.is_some_and(|status| status.signed_in());
            let found = default.and_then(|status| status.status.clone());
            let name = found
                .as_ref()
                .and_then(|status| status.email.clone())
                .unwrap_or_else(|| format!("Login da {place}"));
            let line = match found.as_ref().and_then(|status| status.plan.clone()) {
                Some(plan) if signed_in => format!("{plan} · padrão nesta máquina"),
                _ => "Padrão nesta máquina".into(),
            };
            rows.push(account_row(
                "machine-account-default".into(),
                name,
                line,
                if signed_in {
                    connected(cx)
                } else {
                    entrar(None, cx)
                },
                cx,
            ));
            for account in of_provider(&on.accounts.list, &id) {
                let status = on
                    .accounts
                    .status
                    .get(&(id.clone(), Some(account.id.clone())));
                let signed_in = status.is_some_and(|status| status.signed_in());
                let line = status
                    .and_then(|status| status.who())
                    .unwrap_or_else(|| "Ninguém entrou ainda".into());
                rows.push(account_row(
                    format!("machine-account-{}", account.id),
                    account.label.clone(),
                    line,
                    if signed_in {
                        connected(cx)
                    } else {
                        entrar(Some(account.id.clone()), cx)
                    },
                    cx,
                ));
            }
            let (machine, provider_id, label) = (machine_id.clone(), id.clone(), label.clone());
            let colors = cx.theme().colors.clone();
            rows.push(
                div()
                    .py(px(7.0))
                    .child(
                        Button::new("machine-account-add")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .text_size(11.5)
                            .disabled(
                                on.adding_account || self.connections.machines.sign_in.is_some(),
                            )
                            .on_click(cx.listener(move |settings, _, window, cx| {
                                settings.add_machine_account(
                                    &machine,
                                    &provider_id,
                                    &label,
                                    window,
                                    cx,
                                )
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_color(colors.muted_foreground)
                                    .child(Icon::new("plus").size(13.0))
                                    .child(format!("Adicionar conta na {}", place)),
                            ),
                    )
                    .into_any_element(),
            );
        } else {
            let state = agent_state(provider);
            let who = on.who.get(&id).cloned();
            let ready = state == AgentState::Ready;
            rows.push(account_row(
                "machine-account-default".into(),
                who.clone()
                    .or_else(|| ready.then(|| format!("Login da {place}")))
                    .unwrap_or_else(|| "Ninguém entrou ainda".into()),
                "Padrão nesta máquina".into(),
                if ready {
                    connected(cx)
                } else {
                    div().into_any_element()
                },
                cx,
            ));
        }
        card(
            "Contas".into(),
            Some(
                format!(
                    "Os logins ficam guardados na {}. As contas deste Mac continuam como estão.",
                    place
                )
                .into(),
            ),
            div()
                .debug_selector(|| "settings-machine-provider-account".into())
                .children(hairlines(rows, cx))
                .into_any_element(),
            cx,
        )
    }

    /// "Uso do plano" of the machine's own login.
    fn machine_usage_card(
        &self,
        provider: &ProviderDescriptor,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let on = &self.providers.machine;
        let usage = on.usage.get(&provider.id.0)?;
        if usage.windows.is_empty() {
            return None;
        }
        let bars: Vec<AnyElement> = usage
            .windows
            .iter()
            .map(|window| {
                let label = match crate::data::provider_usage::window_label(window) {
                    Ok(key) => cx.t(&format!("settings.model.{key}")).to_string(),
                    Err(spelled) => spelled,
                };
                usage_bar(label, window.used_percent, cx)
            })
            .collect();
        let whose = on
            .accounts
            .status
            .get(&(provider.id.0.clone(), None))
            .and_then(|status| status.status.as_ref())
            .and_then(|status| status.email.clone());
        Some(card(
            "Uso do plano".into(),
            whose.map(Into::into),
            div()
                .debug_selector(|| "settings-machine-provider-usage".into())
                .flex()
                .flex_col()
                .gap(px(9.0))
                .children(bars)
                .into_any_element(),
            cx,
        ))
    }

    /// "Atualização": the CLI's version there and, when newer is out, its
    /// update run in a shell of the machine.
    fn machine_update_card(
        &self,
        id: &str,
        label: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use dcc_providers::cli_updates::short_version;
        let colors = cx.theme().colors.clone();
        let on = &self.providers.machine;
        let version = on
            .versions
            .get(id)
            .map(|cli| short_version(&cli.version));
        let quiet = |text: String| {
            div()
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(text)
                .into_any_element()
        };
        // Updated there since the versions were read.
        let fresh = self.machine_upkeep_updated(id);
        let content = match &on.updates {
            Updates::Checking => quiet("Conferindo se há versão nova…".into()),
            Updates::Failed(error) => quiet(error.clone()),
            Updates::Found(found) if fresh.is_some() || !found.contains_key(id) => div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(chip("Em dia".into(), ChipTone::Ok, cx))
                .children(fresh.map(|version| short_version(&version)).or(version).map(quiet))
                .into_any_element(),
            Updates::Found(found) => match found.get(id) {
                None => div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(chip("Em dia".into(), ChipTone::Ok, cx))
                    .children(version.map(quiet))
                    .into_any_element(),
                Some(update) => {
                    let trailing = self.machine_upkeep_state(id, cx);
                    let command = update.terminal_command.clone();
                    let (machine_id, agent_id, agent_label) = (
                        on.place.clone().unwrap_or_default(),
                        id.to_string(),
                        label.to_string(),
                    );
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(chip(
                            format!("{} disponível", short_version(&update.latest)),
                            ChipTone::Attention,
                            cx,
                        ))
                        .child(quiet(short_version(&update.installed)))
                        .child(div().flex_1())
                        .child(trailing.unwrap_or_else(|| {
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
                                .child("Atualizar")
                                .into_any_element()
                        }))
                        .into_any_element()
                }
            },
        };
        let hint = self
            .place_name()
            .and_then(|place| self.machine_upkeep_hint(&place));
        card(
            "Atualização".into(),
            None,
            div()
                .debug_selector(|| "settings-machine-provider-update".into())
                .child(content)
                .children(hint.map(|hint| {
                    div()
                        .debug_selector(|| "settings-machine-provider-update-hint".into())
                        .mt(px(8.0))
                        .text_size(px(11.5))
                        .text_color(colors.muted_foreground)
                        .child(hint)
                }))
                .into_any_element(),
            cx,
        )
    }
}

/// "Claude Code" reads "Claude" in "Lidos do Claude da VPS".
fn short_label(label: &str) -> &str {
    label.strip_suffix(" Code").unwrap_or(label)
}
