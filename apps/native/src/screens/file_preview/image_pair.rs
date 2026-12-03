//! A changed image in its card: the picture as it is now, or "Antes" and
//! "Depois" side by side when it changed, each fit in its half.

use std::sync::Arc;

use gpui::{AnyElement, App, Image, ObjectFit, SharedString, div, img, prelude::*, px};

use crate::i18n::Translate;
use crate::theme::ActiveTheme;

fn pane(label: Option<SharedString>, image: Arc<Image>, cx: &App) -> impl IntoElement {
    let colors = cx.theme().colors.clone();
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .gap(px(4.0))
        .when_some(label, |pane, label| {
            pane.child(
                div()
                    .text_size(px(11.0))
                    .text_color(colors.muted_foreground)
                    .child(label),
            )
        })
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(img(image).size_full().object_fit(ObjectFit::Contain)),
        )
}

pub fn image_pair(
    id: impl Into<SharedString>,
    before: Option<Arc<Image>>,
    after: Option<Arc<Image>>,
    cx: &App,
) -> AnyElement {
    let id: SharedString = id.into();
    let both = before.is_some() && after.is_some();
    let label = |key: &str| both.then(|| cx.t(key));
    div()
        .debug_selector(move || format!("{id}-images"))
        .flex()
        .size_full()
        .gap(px(12.0))
        .p(px(12.0))
        .children(before.map(|image| pane(label("filePreview.before"), image, cx)))
        .children(after.map(|image| pane(label("filePreview.after"), image, cx)))
        .into_any_element()
}
