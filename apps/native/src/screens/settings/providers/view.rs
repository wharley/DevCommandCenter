//! The list and the chosen provider's detail (`providers-settings.tsx`).

use dcc_core::domain::provider::ProviderDescriptor;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::super::Settings;
use super::detail_card::{
    ChipTone, card, chip, detail_head, head_note, list_row, pair, status_line, where_pill,
};
use crate::data::machine_providers::Line;
use crate::data::provider_text::{self, Tone};
use crate::i18n::{Args, Translate};
use crate::theme::tailwind as tw;
use crate::theme::{ActiveTheme, Appearance};
use crate::ui::{Icon, Switch};

/// `max-w-[60ch]` at 12px.
const MEASURE: f32 = 432.0;

impl Settings {
    pub(in super::super) fn providers_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let Some(current) = self.providers.current().cloned() else {
            return div()
                .rounded(px(14.0))
                .border_1()
                .border_dashed()
                .border_color(colors.border.opacity(0.6))
                .p(px(24.0))
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(cx.t(if self.providers.catalog.is_some() {
                    "settings.model.runtimeNoSupportedProviders"
                } else {
                    "settings.model.usageLoading"
                }))
                .into_any_element();
        };
        let catalog = self.providers.catalog.clone().unwrap_or_default();
        let rail = catalog
            .iter()
            .map(|provider| self.rail_item(provider, provider.id == current.id, cx))
            .collect::<Vec<_>>();
        div()
            .debug_selector(|| "settings-providers".into())
            .flex()
            .min_h(px(520.0))
            .overflow_hidden()
            .rounded(px(14.0))
            .border_1()
            .border_color(colors.border.opacity(0.6))
            .bg(colors.background)
            .child(
                div()
                    .flex_none()
                    .w(px(216.0))
                    .border_r_1()
                    .border_color(colors.border.opacity(0.6))
                    .bg(colors.muted.opacity(0.25))
                    .p(px(8.0))
                    .child(div().flex().flex_col().gap(px(4.0)).children(rail)),
            )
            .child(self.provider_detail(&current, cx))
            .into_any_element()
    }

    /// Provedores as a page: the providers down the left, each one's detail
    /// beside it, both scrolling.
    pub(in super::super) fn providers_page(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.providers.machine.place.is_some() {
            return self.machine_providers_page(cx);
        }
        let Some(current) = self.providers.current().cloned() else {
            return div()
                .p(px(28.0))
                .child(self.providers_section(cx))
                .into_any_element();
        };
        let colors = cx.theme().colors.clone();
        let edge = crate::ui::surface_edge(cx.theme());
        let catalog = self.providers.catalog.clone().unwrap_or_default();
        let list = catalog
            .iter()
            .map(|provider| self.rail_item(provider, provider.id == current.id, cx))
            .collect::<Vec<_>>();
        div()
            .debug_selector(|| "settings-providers".into())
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
                    .child(div().flex().flex_col().gap(px(1.0)).children(list)),
            )
            .child(
                div()
                    .id("providers-page-detail")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .max_w(px(860.0))
                            .child(self.provider_detail(&current, cx)),
                    ),
            )
            .into_any_element()
    }

    fn rail_item(
        &self,
        provider: &ProviderDescriptor,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let named = crate::data::provider_accounts::of_provider(
            &self.providers.accounts.list,
            &provider.id.0,
        )
        .len();
        let status = provider_text::rail_status(provider, named);
        let text = match status.count {
            Some(count) => cx.t_with(status.key, &Args::count(count)),
            None => cx.t(status.key),
        }
        .to_string();
        let line = match status.tone {
            Tone::Ready => Line::Ready(text),
            Tone::Attention => Line::Attention(text),
            Tone::Off => Line::Off(text),
        };
        let id = provider.id.0.clone();
        list_row(
            format!("settings-provider-{id}"),
            crate::screens::settings::connections::mark_box(&id, 28.0, cx),
            provider.label.clone(),
            status_line(&line, "settings-provider-line", cx),
            active,
            cx,
        )
        .opacity(if provider.enabled { 1.0 } else { 0.6 })
        .on_click(
            cx.listener(move |settings, _, _, cx| settings.choose_provider(id.clone(), cx)),
        )
        .into_any_element()
    }

    fn provider_detail(&self, provider: &ProviderDescriptor, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let amber = match cx.theme().appearance {
            Appearance::Light => tw::AMBER_600.hsla(),
            Appearance::Dark => tw::AMBER_400.hsla(),
        };
        let id = provider.id.0.clone();
        let enabled = provider.enabled;
        let pending = self.providers.pending.contains(&id);
        let checking = self.providers.checking;
        let problem = provider_text::health_reason(provider)
            .filter(|_| enabled)
            .map(|reason| match provider_text::setup_message(reason) {
                Some(message) => {
                    let mut args = Args::default();
                    if let Some(command) = message.command {
                        args = args.with("command", command);
                    }
                    if let Some(binary) = message.binary {
                        args = args.with("binary", binary);
                    }
                    cx.t_with(message.key, &args)
                }
                None => reason.to_string().into(),
            });
        let toggle_id = id.clone();
        // Under the title: its version and folder here, what is wrong.
        let mut under: Vec<AnyElement> = Vec::new();
        if let Some(cli) = self
            .providers
            .mac_cli
            .checked
            .as_ref()
            .and_then(|checked| checked.installed.get(&id))
        {
            under.push(head_note(
                format!(
                    "Versão {} · em {}",
                    dcc_providers::cli_updates::short_version(&cli.version),
                    cli.folder
                ),
                cx,
            ));
        }
        if !provider.stable {
            under.push(head_note(cx.t("settings.model.experimental").to_string(), cx));
        }
        under.extend(problem.map(|problem| {
            div()
                .debug_selector(|| "settings-provider-problem".into())
                .mt(px(6.0))
                .max_w(px(MEASURE))
                .flex()
                .flex_wrap()
                .gap_x(px(4.0))
                .text_size(px(12.0))
                .line_height(px(19.5))
                .text_color(amber)
                .child(problem)
                .child(
                    div()
                        .id("settings-provider-recheck")
                        .debug_selector(|| "settings-provider-recheck".into())
                        .font_weight(FontWeight::MEDIUM)
                        .map(|link| {
                            if checking {
                                link.text_color(colors.muted_foreground)
                            } else {
                                link.text_color(colors.foreground)
                                    .cursor_pointer()
                                    .hover(|link| link.underline())
                                    .on_click(cx.listener(|settings, _, _, cx| {
                                        settings.recheck_providers(cx)
                                    }))
                            }
                        })
                        .child(cx.t(if checking {
                            "settings.model.rechecking"
                        } else {
                            "settings.model.recheck"
                        })),
                )
                .into_any_element()
        }));
        if !enabled {
            under.push(
                div()
                    .mt(px(6.0))
                    .max_w(px(MEASURE))
                    .text_size(px(12.0))
                    .line_height(px(19.5))
                    .text_color(colors.muted_foreground)
                    .child(cx.t("settings.model.availabilityHint"))
                    .into_any_element(),
            );
        }
        if let Some(error) = self.providers.errors.get(&id) {
            under.push(
                div()
                    .mt(px(6.0))
                    .text_size(px(12.0))
                    .text_color(colors.destructive)
                    .child(error.clone())
                    .into_any_element(),
            );
        }
        let trailing = vec![
            div()
                .flex_none()
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(if pending {
                    "Salvando…"
                } else if enabled {
                    "Ligado"
                } else {
                    "Desligado"
                })
                .into_any_element(),
            Switch::new("settings-provider-enabled", enabled)
                .disabled(pending)
                .on_toggle({
                    let this = cx.entity().downgrade();
                    move |on, _, cx| {
                        let id = toggle_id.clone();
                        let _ = this.update(cx, |settings, cx| {
                            settings.set_availability(id, on, cx)
                        });
                    }
                })
                .into_any_element(),
        ];
        let head = detail_head(
            crate::screens::settings::connections::mark_box(&id, 40.0, cx),
            provider.label.clone(),
            where_pill("laptop", "neste Mac".into(), cx),
            under,
            trailing,
            cx,
        );
        let usage = (!provider.capabilities.supports_accounts
            && provider.capabilities.supports_account_usage)
            .then(|| {
                card(
                    "Uso do plano".into(),
                    None,
                    self.usage_details(provider, &(id.clone(), None), cx),
                    cx,
                )
            });
        let update = self.mac_update_card(&id, cx);
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .px(px(28.0))
            .py(px(22.0))
            .child(head)
            .children((id == "antigravity").then(|| {
                card(
                    cx.t("settings.model.antigravitySetupTitle"),
                    None,
                    self.antigravity_setup(provider, cx),
                    cx,
                )
            }))
            .children(provider.capabilities.supports_accounts.then(|| {
                card(
                    cx.t("settings.model.accountsTitle"),
                    Some(cx.t("settings.model.accountsHint")),
                    self.accounts_list(provider, cx),
                    cx,
                )
            }))
            .children(pair(usage.into_iter().chain(update).collect()))
            .child(card(
                cx.t("settings.model.modelsTitle"),
                Some(cx.t("settings.model.modelsHint")),
                self.model_list(provider, cx),
                cx,
            ))
            .children(
                crate::data::provider_runtime::supports_runtime(&provider.capabilities)
                    .then(|| self.advanced(provider, cx)),
            )
            .into_any_element()
    }

    /// "Atualização": the CLI's version here and whether newer is out (the
    /// card at the top of the window updates it).
    fn mac_update_card(&self, id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        use dcc_providers::cli_updates::short_version;
        let colors = cx.theme().colors.clone();
        let quiet = |text: String| {
            div()
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(text)
                .into_any_element()
        };
        let content = match &self.providers.mac_cli.checked {
            None => quiet("Conferindo se há versão nova…".into()),
            Some(checked) => {
                let version = checked.installed.get(id)?;
                match checked.updates.iter().find(|update| update.provider_id == id) {
                    Some(update) => div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(chip(
                            format!("{} disponível", short_version(&update.latest)),
                            ChipTone::Attention,
                            cx,
                        ))
                        .child(quiet(short_version(&version.version)))
                        .into_any_element(),
                    None => div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(chip("Em dia".into(), ChipTone::Ok, cx))
                        .child(quiet(short_version(&version.version)))
                        .into_any_element(),
                }
            }
        };
        Some(card(
            "Atualização".into(),
            None,
            div()
                .debug_selector(|| "settings-provider-update".into())
                .child(content)
                .into_any_element(),
            cx,
        ))
    }

    /// The models as chips; the one new tasks use is marked, a click picks.
    fn model_list(&self, provider: &ProviderDescriptor, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        if provider.models.is_empty() {
            return div()
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(cx.t("settings.model.modelsEmpty"))
                .into_any_element();
        }
        let enabled = provider.enabled;
        let recommended = cx.t("settings.model.modelRecommended");
        let chips = provider.models.iter().map(|model| {
            let selected =
                self.providers.pick.as_ref().is_some_and(|pick| {
                    pick.provider_id == provider.id.0 && pick.model_id == model.id
                });
            let (provider_id, model_id) = (provider.id.0.clone(), model.id.clone());
            let selector = format!("settings-model-{}", model.id);
            let text = if model.recommended {
                format!("{} · {recommended}", model.label)
            } else {
                model.label.clone()
            };
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector.clone())
                .map(|wrap| {
                    if enabled {
                        wrap.cursor_pointer()
                            .on_click(cx.listener(move |settings, _, _, cx| {
                                settings.pick_model(provider_id.clone(), model_id.clone(), cx)
                            }))
                    } else {
                        wrap.opacity(0.6).cursor_not_allowed()
                    }
                })
                .child(
                    chip(
                        text,
                        if selected {
                            ChipTone::Ok
                        } else {
                            ChipTone::Plain
                        },
                        cx,
                    )
                    .gap(px(4.0))
                    .when(selected, |chip| {
                        chip.child(Icon::new("check").size(11.0).stroke(2.4))
                    }),
                )
        });
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .children(chips)
            .into_any_element()
    }
}

