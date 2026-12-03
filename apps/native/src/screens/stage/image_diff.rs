//! A changed image on the stage: the version there is (added or deleted),
//! or "Antes" and "Depois" side by side, each with its own zoom.

use gpui::{AnyElement, App, Entity, SharedString, div, prelude::*, px};

use super::image::ImageView;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;

fn pane(label: Option<SharedString>, view: Entity<ImageView>, cx: &App) -> gpui::Div {
    let colors = cx.theme().colors.clone();
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .when_some(label, |pane, label| {
            pane.child(
                div()
                    .flex_shrink_0()
                    .px(px(12.0))
                    .py(px(6.0))
                    .border_b_1()
                    .border_color(colors.border)
                    .text_size(px(11.0))
                    .text_color(colors.muted_foreground)
                    .child(label),
            )
        })
        .child(div().flex_1().min_h_0().child(view))
}

pub(crate) fn image_diff(
    before: Option<&Entity<ImageView>>,
    after: Option<&Entity<ImageView>>,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let both = before.is_some() && after.is_some();
    let label = |key: &str| both.then(|| cx.t(key));
    div()
        .debug_selector(|| "stage-image-diff".into())
        .flex()
        .size_full()
        .children(before.map(|view| {
            pane(label("filePreview.before"), view.clone(), cx)
                .when(both, |pane| pane.border_r_1().border_color(colors.border))
        }))
        .children(after.map(|view| pane(label("filePreview.after"), view.clone(), cx)))
        .into_any_element()
}
