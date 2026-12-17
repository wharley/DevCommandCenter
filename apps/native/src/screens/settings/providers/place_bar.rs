//! The head of Provedores (`.phead` of the mockup's screen 1,
//! `docs/mockups/provedores-preparar-maquina.html`, local): its title, the
//! choice of where (`.seg`: "Este Mac", each machine with its dot, "+") and,
//! while a machine still needs something, its "pronta: X de Y" pill.

use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::super::{Settings, SettingsEvent};
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::Icon;

impl Settings {
    pub(in crate::screens::settings) fn providers_page_head(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let edge = crate::ui::surface_edge(theme);
        let online = StateTone::Done.text(theme);
        let chosen = self.providers.machine.place.clone();
        let segment = |id: Option<String>, icon: &'static str, name: String, dot: Option<bool>| {
            let on = id == chosen;
            let selector = format!(
                "providers-place-{}",
                id.as_deref().unwrap_or("this-mac")
            );
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector.clone())
                .flex()
                .items_center()
                .gap(px(6.0))
                .h(px(26.0))
                .px(px(11.0))
                .rounded(px(8.0))
                .cursor_pointer()
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .map(|segment| {
                    if on {
                        segment
                            .bg(colors.card)
                            .text_color(colors.foreground)
                            .border_1()
                            .border_color(colors.border)
                            .shadow(crate::ui::card_shadow())
                    } else {
                        segment
                            .text_color(colors.muted_foreground)
                            .hover(|segment| segment.text_color(colors.foreground))
                    }
                })
                .child(Icon::new(icon).size(14.0).color(if on {
                    colors.foreground
                } else {
                    colors.muted_foreground
                }))
                .child(div().max_w(px(180.0)).truncate().child(name))
                .children(dot.map(|connected| {
                    div()
                        .flex_none()
                        .size(px(7.0))
                        .rounded_full()
                        .map(|dot| {
                            if connected {
                                dot.bg(online)
                            } else {
                                dot.border_1().border_color(colors.muted_foreground)
                            }
                        })
                }))
                .on_click(cx.listener(move |settings, _, _, cx| {
                    settings.set_providers_place(id.clone(), cx)
                }))
        };
        let mut places = vec![segment(None, "laptop", "Este Mac".into(), None)];
        // Green once the machine answered, as its page says "Conectada".
        let answered = |id: &str| {
            matches!(
                self.connections.machines.reach.get(id),
                Some(crate::screens::settings::connections::Reach::Online(_))
            )
        };
        places.extend(self.connections.machines.list.iter().map(|machine| {
            segment(
                Some(machine.id.clone()),
                "server",
                self.machine_display_name(&machine.id),
                Some(answered(&machine.id)),
            )
        }));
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
