//! The head of Provedores (`.phead` of the mockup's screen 1,
//! `docs/mockups/provedores-preparar-maquina.html`, local): its title, the
//! choice of where (`.seg`, `place_seg`, then "+") and,
//! while a machine still needs something, its "pronta: X de Y" pill.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use super::super::{Settings, SettingsEvent};
use crate::theme::ActiveTheme;
use crate::ui::Icon;

impl Settings {
    pub(in crate::screens::settings) fn providers_page_head(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let edge = crate::ui::surface_edge(theme);
        let chosen = self.providers.machine.place.clone();
        let places = self.place_segments(
            "providers-place",
            chosen.clone(),
            std::rc::Rc::new(|settings, id, cx| settings.set_providers_place(id, cx)),
            cx,
        );
        let add = div()
            .id("providers-place-add")
            .debug_selector(|| "providers-place-add".into())
            .flex()
            .items_center()
            .h(px(26.0))
            .px(px(8.0))
            .rounded(px(8.0))
            .cursor_pointer()
            .hover(|add| add.bg(colors.accent.opacity(0.6)))
            .child(Icon::new("plus").size(14.0).color(colors.muted_foreground))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::AddMachine)));
        let pill = chosen
            .as_deref()
            .and_then(|machine| self.ready_pill(machine, cx));
        div()
            .flex_none()
            .h(px(56.0))
            .flex()
            .items_center()
            .gap(px(14.0))
            .px(px(20.0))
            .border_b_1()
            .border_color(edge)
            .child(
                div()
                    .debug_selector(|| "settings-page-title".into())
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Provedores"),
            )
            .child(
                div()
                    .debug_selector(|| "providers-place".into())
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .p(px(3.0))
                    .rounded(px(10.0))
                    .bg(colors.muted)
                    .children(places)
                    .child(add),
            )
            .children(pill)
            .into_any_element()
    }
}
