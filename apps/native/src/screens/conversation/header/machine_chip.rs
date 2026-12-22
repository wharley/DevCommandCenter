//! "VPS Hostinger ●" beside the title of a task that runs on another
//! machine (`docs/mockups/tarefa-na-maquina.html`, local): where it runs,
//! and whether the machine answers. This computer's tasks show none. In a
//! narrow header the name is cut, never drawn under the buttons.

use gpui::{AnyElement, Context, div, prelude::*, px};

use crate::i18n::{Args, Translate};
use crate::screens::conversation::ConversationView;
use crate::theme::ActiveTheme;
use crate::ui::Tooltip;

/// The chip with no room for its name: where it runs, and that it answers.
/// No wider, or a lone "." of the cut name shows between the two.
const ICON_AND_DOT: gpui::Pixels = px(44.5);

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
        .min_w_0()
        .overflow_hidden()
        .items_center()
        .gap(px(5.0))
        .h(px(22.0))
        .px(px(8.0))
        .rounded_full()
        .border_1()
        .border_color(colors.border)
        .bg(colors.card)
        .child(
            crate::ui::machine_place::machine_tag(&place, place.name.clone(), 11.5, cx)
                .min_w_0()
                .flex_shrink(1.0),
        )
        .child(
            div()
                .flex_shrink_0()
                .size(px(6.0))
                .rounded_full()
                .bg(if place.connected {
                    colors.success
                } else {
                    colors.muted_foreground
                }),
        );
    Some(
        div()
            .flex()
            .min_w(ICON_AND_DOT)
            .child(Tooltip::text("header-machine-tip", chip, tip).shrink())
            .into_any_element(),
    )
}
