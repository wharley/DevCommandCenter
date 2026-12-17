//! What a machine's Conectores shows over the list and in its rows
//! (`docs/mockups/conectores-na-maquina.html`, screens 1 and 2, local):
//! "N conectores vieram do seu Mac e precisam entrar na <máquina> [Entrar
//! em todos]" and, while it runs, "Entrando um por um · X de N · <nome>
//! agora [Parar]"; each row "Precisa entrar na <máquina> [Entrar]", then
//! "Na fila", "Termine o login no navegador do Mac… [Pular]" and "Pronto".

use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::super::Settings;
use super::machine_place::strip;
use super::machine_sign_in_all::{InRun, to_sign_in, twin};
use crate::data::connectors::{Status, View};
use crate::i18n::{Args, Translate};
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, spinner};

/// A row's own line and button on a machine; `None` keeps the usual row.
pub(super) struct MachineRow {
    pub line: AnyElement,
    pub action: Option<AnyElement>,
}

fn dot(color: gpui::Hsla, hollow: bool) -> gpui::Div {
    let dot = div().flex_none().size(px(7.0)).rounded_full();
    if hollow {
        dot.border_1().border_color(color)
    } else {
        dot.bg(color)
    }
}

impl Settings {
    /// "app do Slack do Mac": the app registered here goes along.
    fn mac_app_chip(&self, view: &View, cx: &gpui::App) -> Option<AnyElement> {
        let mac = twin(&view.integration, &self.connectors.place.mac)?;
        if !self.connectors.place.own_apps.contains(&mac.definition.id) {
            return None;
        }
        let colors = &cx.theme().colors;
        Some(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.0))
                .h(px(18.0))
                .px(px(6.0))
                .rounded(px(9.0))
                .bg(colors.muted)
                .text_size(px(10.5))
                .text_color(colors.muted_foreground)
                .child(Icon::new("laptop").size(11.0).color(colors.muted_foreground))
                .child(cx.t_with(
                    "settings.connectors.machine.macApp",
                    &Args::default().with("name", view.name.clone()),
                ))
                .into_any_element(),
        )
    }

    pub(super) fn machine_row(&self, view: &View, cx: &mut Context<Self>) -> Option<MachineRow> {
        let machine = self.connectors_machine_name()?;
        let theme = cx.theme();
        let (attn, ok, run_tone) = (
            StateTone::NeedsYou.text(theme),
            StateTone::Done.text(theme),
            StateTone::Waiting.text(theme),
        );
        let muted = theme.colors.muted_foreground;
        let id = view.id().to_string();
        let line = |color: gpui::Hsla, lead: AnyElement, text: SharedString| {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .min_w_0()
                .text_color(color)
                .child(lead)
                .child(div().truncate().child(text))
        };
        let place = &self.connectors.place;
        match place.run.as_ref().and_then(|run| run.of(&id)) {
            Some(InRun::Done) => Some(MachineRow {
                line: self.connector_status(view, cx).into_any_element(),
                action: Some(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .h(px(20.0))
                        .px(px(7.0))
                        .rounded(px(10.0))
                        .bg(ok.opacity(0.14))
                        .text_size(px(11.0))
                        .text_color(ok)
                        .child(Icon::new("check").size(12.0).color(ok))
                        .child(cx.t("settings.connectors.machine.ready"))
                        .into_any_element(),
                ),
            }),
            Some(InRun::Now) => Some(MachineRow {
                line: line(
                    run_tone,
                    spinner(SharedString::from(format!("connector-now-{id}")), 12.0)
                        .into_any_element(),
                    cx.t("settings.connectors.machine.finishInBrowser"),
                )
                .children(self.mac_app_chip(view, cx))
                .into_any_element(),
                action: Some(
                    Button::new(SharedString::from(format!("connector-skip-{id}")))
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Xs)
                        .text_size(11.5)
                        .on_click(cx.listener(|settings, _, _, cx| {
                            settings.skip_machine_sign_in(cx)
                        }))
                        .child(cx.t("settings.connectors.machine.skip"))
                        .into_any_element(),
                ),
            }),
            Some(InRun::Queued) => Some(MachineRow {
                line: line(
                    muted,
                    dot(muted, true).into_any_element(),
                    cx.t("settings.connectors.machine.queued"),
                )
                .into_any_element(),
                action: None,
            }),
            None if view.status == Status::NeedsAuth && view.remote => {
                let item = to_sign_in(std::slice::from_ref(&view.integration), &place.mac);
                Some(MachineRow {
                    line: line(
                        attn,
                        dot(attn, false).into_any_element(),
                        cx.t_with(
                            "settings.connectors.machine.needsSignIn",
                            &Args::default().with("machine", machine),
                        ),
                    )
                    .children(self.mac_app_chip(view, cx))
                    .into_any_element(),
                    action: Some(
                        Button::new(SharedString::from(format!("connector-sign-in-{id}")))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Xs)
                            .text_size(11.5)
                            .disabled(place.run.is_some())
                            .on_click(cx.listener(move |settings, _, _, cx| {
                                settings.sign_in_connectors_on_machine(item.clone(), cx)
                            }))
                            .child(cx.t("settings.connectors.machine.signIn"))
                            .into_any_element(),
                    ),
                })
            }
            None => None,
        }
    }

    /// The strip over the list: who waits to sign in there, or the run.
    pub(super) fn connectors_sign_in_offer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let machine = self.connectors_machine_name()?;
        let place = &self.connectors.place;
        let theme = cx.theme();
        let (attn, run_tone) = (StateTone::NeedsYou.text(theme), StateTone::Waiting.text(theme));
        if let Some(run) = &place.run {
            let title = cx.t_with(
                "settings.connectors.machine.running",
                &Args::default()
                    .with("done", run.done.len().to_string())
                    .with("total", run.queue.len().to_string())
                    .with("name", run.now_name().unwrap_or_default().to_string()),
            );
            let button = Button::new("connectors-sign-in-stop")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .text_size(12.0)
                .disabled(run.stopped)
                .on_click(cx.listener(|settings, _, _, cx| settings.stop_machine_sign_in(cx)))
                .child(cx.t("settings.connectors.machine.stop"))
                .into_any_element();
            return Some(strip(
                "connectors-sign-in-run",
                run_tone.opacity(0.10),
                div()
                    .text_color(run_tone)
                    .child(spinner("connectors-sign-in-spin", 16.0))
                    .into_any_element(),
                title,
                cx.t_with(
                    "settings.connectors.machine.runningHint",
                    &Args::default().with("machine", machine),
                ),
                button,
                cx,
            ));
        }
        let Some(Ok(there)) = &self.connectors.integrations else {
            return None;
        };
        let waiting = to_sign_in(there, &place.mac);
        let first = waiting.first()?;
        let from_mac = waiting.iter().all(|item| item.mac_id.is_some());
        let title = cx.t_with(
            if from_mac {
                "settings.connectors.machine.fromMac"
            } else {
                "settings.connectors.machine.waiting"
            },
            &Args::count(waiting.len() as i64)
                .with("name", first.name.clone())
                .with("machine", machine.clone()),
        );
        let apps: Vec<String> = waiting
            .iter()
            .filter(|item| {
                item.mac_id
                    .as_ref()
                    .is_some_and(|id| place.own_apps.contains(id))
            })
            .map(|item| item.name.clone())
            .collect();
        let locale = cx.global::<crate::i18n::I18n>().locale();
        let mut line = cx
            .t_with(
                "settings.connectors.machine.waitingHint",
                &Args::default().with("machine", machine),
            )
            .to_string();
        if !apps.is_empty() {
            line.push(' ');
            line.push_str(&cx.t_with(
                "settings.connectors.machine.macAppHint",
                &Args::count(apps.len() as i64)
                    .with("name", apps[0].clone())
                    .with("names", super::view::joined(&apps, locale)),
            ));
        }
        let button = Button::new("connectors-sign-in-all")
            .size(ButtonSize::Sm)
            .text_size(12.0)
            .on_click(cx.listener(move |settings, _, _, cx| {
                settings.sign_in_connectors_on_machine(waiting.clone(), cx)
            }))
            .child(cx.t("settings.connectors.machine.signInAll"))
            .into_any_element();
        Some(strip(
            "connectors-sign-in-offer",
            attn.opacity(0.10),
            Icon::new("plug").size(16.0).color(attn).into_any_element(),
            title,
            line.into(),
            button,
            cx,
        ))
    }
}
