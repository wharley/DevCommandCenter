//! What the task's machine keeps up for it, in "Ambiente" under the
//! project's port (`docs/mockups/sempre-ligados-na-maquina.html`, screen 4,
//! local): each one's name, its port and whether it answers.

use dcc_infra::always_on::{Health, Shown};
use gpui::{AnyElement, App, SharedString, div, prelude::*, px};

use super::row;
use crate::i18n::Translate;
use crate::theme::{ActiveTheme, StateTone};

pub(super) fn rows(kept: &[Shown], cx: &App) -> Vec<AnyElement> {
    let theme = cx.theme();
    kept.iter()
        .enumerate()
        .map(|(at, item)| {
            let (tone, word) = match item.health {
                Health::Up => (StateTone::Done, "machinePlace.alwaysOnUp"),
                Health::Coming => (StateTone::Waiting, "machinePlace.alwaysOnComing"),
                Health::NeedsPerson => (StateTone::NeedsYou, "machinePlace.alwaysOnNeedsYou"),
            };
            let mark = if item.health == Health::Coming {
                crate::ui::spinner(
                    SharedString::from(format!("details-always-on-{at}-coming")),
                    10.0,
                )
                .into_any_element()
            } else {
                div()
                    .size(px(6.0))
                    .rounded_full()
                    .bg(tone.text(theme))
                    .into_any_element()
            };
            let line = div()
                .flex()
                .items_center()
                .gap(px(5.0))
                .child(mark)
                .child(SharedString::from(format!("{} · {}", item.port, cx.t(word))));
            div()
                .debug_selector(move || format!("details-always-on-{at}"))
                .child(
                    row(
                        "details-always-on",
                        crate::ui::Icon::new("plug").size(14.0).into_any_element(),
                        div()
                            .truncate()
                            .child(SharedString::from(item.name.clone()))
                            .into_any_element(),
                        Some(line.into_any_element()),
                        cx,
                    )
                    .cursor_default(),
                )
                .into_any_element()
        })
        .collect()
}
