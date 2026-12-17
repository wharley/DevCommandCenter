//! The choice of where a page shows (`.seg` of the mockups'
//! `docs/mockups/provedores-preparar-maquina.html` and
//! `docs/mockups/conectores-na-maquina.html`, local): "Este Mac", then each
//! machine with its dot, green once it answered. Provedores and Conectores
//! draw the same buttons; each page keeps which one is chosen.

use std::rc::Rc;

use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::Settings;
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::Icon;

/// What choosing a place does on the page.
pub(in crate::screens::settings) type ChoosePlace =
    Rc<dyn Fn(&mut Settings, Option<String>, &mut Context<Settings>)>;

impl Settings {
    /// "Este Mac" and each machine; `prefix` names their selectors
    /// (`<prefix>-this-mac`, `<prefix>-<machine>`).
    pub(in crate::screens::settings) fn place_segments(
        &self,
        prefix: &'static str,
        chosen: Option<String>,
        choose: ChoosePlace,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let online = StateTone::Done.text(theme);
        let segment = |id: Option<String>, icon: &'static str, name: String, dot: Option<bool>| {
            let on = id == chosen;
            let selector = format!("{prefix}-{}", id.as_deref().unwrap_or("this-mac"));
            let choose = choose.clone();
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
                .on_click(cx.listener(move |settings, _, _, cx| choose(settings, id.clone(), cx)))
                .into_any_element()
        };
        let mut places = vec![segment(None, "laptop", "Este Mac".into(), None)];
        // Green once the machine answered, as its page says "Conectada".
        let answered = |id: &str| {
            matches!(
                self.connections.machines.reach.get(id),
                Some(super::connections::Reach::Online(_))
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
        places
    }
}
