//! "Usar o simulador deste Mac?": the card for a paired machine whose
//! agents want this Mac's iOS Simulator (`kind: "simulator"`), which has
//! none of its own. "Permitir" stays for the machine until its switch in
//! Máquinas is turned off (`docs/mockups/simulador-na-maquina.html`, local).

use gpui::{AnyElement, App, Context, FontWeight, SharedString, div, prelude::*, px};

use super::approval::BrowserApprovals;
use crate::data::browser_opens::OpenRequest;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::dialog::{Dialog, dialog_footer};
use crate::ui::{Button, ButtonVariant, Icon};

/// `Roda em  [icon] VPS`: a long value is cut in its line.
fn row(label: SharedString, icon: Option<&'static str>, value: String, cx: &App) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .w(px(62.0))
                .flex_shrink_0()
                .text_color(cx.theme().colors.muted_foreground)
                .child(label),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .items_center()
                .gap(px(5.0))
                .min_w_0()
                .font_weight(FontWeight::MEDIUM)
                .children(icon.map(|icon| Icon::new(icon).size(13.0)))
                .child(div().min_w_0().truncate().child(value)),
        )
        .into_any_element()
}

impl BrowserApprovals {
    pub(super) fn simulator_card(
        &self,
        request: &OpenRequest,
        conversation: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let muted = colors.muted_foreground;
        let busy = self.busy.is_some();
        let header = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(16.0))
                    .line_height(px(16.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(Icon::new("shield-alert").size(17.0))
                    .child(cx.t("browser.approval.simulator.title")),
            )
            .child(div().text_color(muted).child(cx.t_with(
                "browser.approval.simulator.description",
                &Args::default().with("machine", request.machine.clone()),
            )));
        let details = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .text_size(px(12.0))
            .line_height(px(17.0))
            .child(row(
                cx.t("browser.approval.conversation"),
                None,
                conversation,
                cx,
            ))
            .child(row(
                cx.t("browser.approval.provider"),
                None,
                request.provider_id.clone(),
                cx,
            ))
            .child(row(
                cx.t("browser.approval.runsOn"),
                Some("server"),
                request.machine.clone(),
                cx,
            ))
            .child(row(
                cx.t("browser.approval.simulator.simulator"),
                Some("smartphone"),
                request.simulator.clone(),
                cx,
            ));
        let deny = Button::new("simulator-approval-deny")
            .variant(ButtonVariant::Outline)
            .disabled(busy)
            .on_click(cx.listener(|approvals, _, _, cx| approvals.decide(false, cx)))
            .child(cx.t("browser.approval.deny"));
        let allow = Button::new("simulator-approval-allow")
            .disabled(busy)
            .on_click(cx.listener(|approvals, _, _, cx| approvals.decide(true, cx)))
            .child(cx.t("browser.approval.simulator.allow"));
        Dialog::new("simulator-approval", |_, _| {})
            .max_width(500.0)
            .close_button(false)
            .child(header)
            .child(
                div()
                    .debug_selector(|| "simulator-approval".into())
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(details)
                    .child(Self::field(
                        cx.t("browser.approval.reason"),
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(request.reason.clone()),
                        false,
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .text_color(muted)
                            .child(cx.t("browser.approval.simulator.everyTask")),
                    )
                    .children(self.error.clone().map(|error| {
                        div()
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .text_color(colors.destructive)
                            .child(error)
                    })),
            )
            .child(dialog_footer(
                [deny.into_any_element(), allow.into_any_element()],
                cx,
            ))
            .into_any_element()
    }
}
