//! A file that is not text (a PDF, a font, an archive…): what it is and
//! how big, and the way to see it, with the app the system opens it with,
//! or where it is in Finder.

use std::path::PathBuf;

use gpui::{AnyElement, App, SharedString, div, prelude::*, px};

use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon};

/// `on_disk` is the file in the checkout, when it is there to open.
pub fn binary_card(
    id: &'static str,
    name: &str,
    before: Option<u64>,
    after: Option<u64>,
    on_disk: Option<PathBuf>,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let sizes = super::sizes_label(before, after);
    let actions = on_disk.filter(|path| path.is_file()).map(|path| {
        let reveal = path.clone();
        div()
            .flex()
            .gap(px(8.0))
            .mt(px(4.0))
            .child(
                Button::new(SharedString::from(format!("{id}-open")))
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, _, cx| cx.open_with_system(&path))
                    .child(Icon::new("external-link").size(14.0).stroke(1.8))
                    .child(cx.t("filePreview.openWithSystem")),
            )
            .child(
                Button::new(SharedString::from(format!("{id}-reveal")))
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, _, cx| cx.reveal_path(&reveal))
                    .child(Icon::new("folder-open").size(14.0).stroke(1.8))
                    .child(cx.t("filePreview.revealInFinder")),
            )
    });
    div()
        .debug_selector(move || format!("{id}-card"))
        .flex()
        .flex_col()
        .size_full()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .px(px(24.0))
        .text_center()
        .text_size(px(13.0))
        .text_color(colors.muted_foreground)
        .child(Icon::new("file").size(22.0).stroke(1.5))
        .child(
            div()
                .text_color(colors.foreground)
                .child(SharedString::from(name.to_string())),
        )
        .child(cx.t("filePreview.binary"))
        .when(!sizes.is_empty(), |card| {
            card.child(div().text_size(px(11.0)).child(sizes))
        })
        .children(actions)
        .into_any_element()
}
