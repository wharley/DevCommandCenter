//! A task of a machine that does not answer: the person may write, but
//! nothing is sent, and the composer says why beside the send button, with
//! no "Reconectar": it comes back by itself (T3's "Environment
//! disconnected"; `docs/mockups/maquina-fora-do-ar.html`, local).

use gpui::{AnyElement, App, div, prelude::*, px};

use super::Composer;
use crate::data::machine_places::{self, Place};
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Icon, spinner};

/// The machine of the composer's task, when it does not answer.
pub(super) fn away(composer: &Composer) -> Option<Place> {
    let path = composer.session.workspace_path.as_deref()?;
    machine_places::of_path(path)
        .map(|(_, place)| place)
        .filter(|place| !place.connected)
}

/// "VPS fora do ar" with the plug, or "Conectando à VPS…" turning.
pub(super) fn reason(place: &Place, cx: &App) -> AnyElement {
    let args = Args::default().with("name", machine_places::short(&place.name));
    let (mark, text) = if place.connecting {
        (
            spinner("composer-machine-connecting", 11.0).into_any_element(),
            cx.t_with("composer.machine.connecting", &args),
        )
    } else {
        (
            Icon::new("plug-off")
                .size(12.0)
                .stroke(1.8)
                .into_any_element(),
            cx.t_with("composer.machine.away", &args),
        )
    };
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(5.0))
        .text_size(px(11.5))
        .text_color(cx.theme().colors.muted_foreground)
        .debug_selector(|| "composer-machine-away".into())
        .child(mark)
        .child(text)
        .into_any_element()
}
