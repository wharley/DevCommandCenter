//! "VPS Hostinger ●" beside the title of a task that runs on another
//! machine (`docs/mockups/tarefa-na-maquina.html`, local): where it runs,
//! and whether the machine answers. This computer's tasks show none.

use gpui::{AnyElement, Context, div, prelude::*, px};

use crate::i18n::{Args, Translate};
use crate::screens::conversation::ConversationView;
use crate::theme::ActiveTheme;
use crate::ui::Tooltip;

pub(super) fn machine_chip(
    view: &ConversationView,
    cx: &mut Context<ConversationView>,
) -> Option<AnyElement> {
    let path = view.data()?.workspace_path.clone()?;
    let (_, place) = crate::data::machine_places::of_path(&path)?;
    let colors = cx.theme().colors.clone();
    let args = Args::default().with("name", place.name.clone());
    let tip = cx.t_with(
        if place.connected {
            "machinePlace.machineTip"
        } else {
            "machinePlace.machineSilent"
        },
        &args,
    );
    let chip = div()
        .id("header-machine")
        .debug_selector(|| "header-machine".into())
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(5.0))
        .h(px(22.0))
        .px(px(8.0))
        .rounded_full()
        .border_1()
        .border_color(colors.border)
        .bg(colors.card)
        .child(crate::ui::machine_place::machine_tag(
            &place,
            place.name.clone(),
            11.5,
            cx,
        ))
        .child(div().size(px(6.0)).rounded_full().bg(if place.connected {
            colors.success
        } else {
            colors.muted_foreground
        }));
    Some(Tooltip::text("header-machine-tip", chip, tip).into_any_element())
}
