//! The strip while DCC signs a test account in: with which one, and
//! "Assumir", which leaves the sign-in to the person.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use super::surface::BrowserSurface;
use crate::data::task_place::TaskPlace;
use crate::i18n::{Args, Translate};
use crate::ui::{Button, ButtonSize, ButtonVariant, spinner};

impl BrowserSurface {
    pub(super) fn sign_in_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let name = self.signing_in.clone()?;
        Some(
            div()
                .debug_selector(|| "browser-signing-in".into())
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(8.0))
                .child(spinner("browser-sign-in", 12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(cx.t_with("browser.signingIn", &Args::default().with("name", name))),
                )
                .child(
                    Button::new("browser-take-over")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .height(20.0)
                        .padding_x(8.0)
                        .on_click(cx.listener(|surface, _, _, cx| surface.take_over(cx)))
                        .child(cx.t("browser.takeOver")),
                )
                .into_any_element(),
        )
    }

    fn take_over(&mut self, cx: &mut Context<Self>) {
        self.signing_in = None;
        cx.notify();
        let Some(session) = self.request.session_id.clone() else {
            return;
        };
        // The page's own computer signs in on it.
        let api = if self.machine.is_some() {
            TaskPlace::api_of_session(&session).ok()
        } else {
            self.bridge_api.clone()
        };
        let Some(api) = api else {
            return;
        };
        cx.background_executor()
            .spawn(async move {
                let _ = api.take_over_sign_in(&session);
            })
            .detach();
    }
}
