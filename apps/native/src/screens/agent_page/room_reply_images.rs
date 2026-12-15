//! The pictures an answer names, as thumbnails under its bubble with their
//! names (`data::reply_images` takes them out of the words). One that does
//! not load says so and keeps the link it was written as. A click opens it
//! in the room's viewer, which the person's own images open in too.

use std::path::PathBuf;

use gpui::{AnyElement, Context, ObjectFit, SharedString, Window, div, img, prelude::*, px};

use super::room::TeamRoom;
use crate::data::reply_images::ReplyImage;
use crate::i18n::Translate;
use crate::screens::conversation::image::{fit, size_of};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Dialog};

/// A thumbnail's picture (the mockup's `.thumb .pic`).
const TILE_WIDTH: f32 = 132.0;
const TILE_HEIGHT: f32 = 92.0;
/// A remote picture's largest size in the viewer, its own size unknown.
const REMOTE_MAX: f32 = 720.0;

/// The picture itself, from the file or the address.
fn picture(image: &ReplyImage) -> gpui::Img {
    if image.remote() {
        img(SharedString::from(image.src.clone()))
    } else {
        img(PathBuf::from(&image.src))
    }
}

impl TeamRoom {
    /// The answer's pictures under its bubble, or nothing.
    pub(super) fn reply_thumbs(
        &self,
        key: &str,
        images: &[ReplyImage],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if images.is_empty() {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let broken = cx.t("agents.room.images.broken");
        let tiles = images.iter().enumerate().map(|(index, image)| {
            let id = format!("{key}-reply-image-{index}");
            let (written, src) = (image.written.clone(), image.src.clone());
            let (muted, info, border) = (
                colors.muted_foreground,
                colors.info,
                colors.border.opacity(0.7),
            );
            let broken = broken.clone();
            let shown = image.clone();
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .w(px(TILE_WIDTH))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .text_size(px(11.0))
                .text_color(colors.muted_foreground)
                .cursor_pointer()
                .on_click(cx.listener(move |room, _, _, cx| {
                    room.image_open = Some(shown.clone());
                    cx.notify();
                }))
                .child(
                    div()
                        .h(px(TILE_HEIGHT))
                        .overflow_hidden()
                        .rounded(px(10.0))
                        .border_1()
                        .border_color(colors.border.opacity(0.6))
                        .bg(colors.muted)
                        .hover(|pic| pic.opacity(0.9))
                        .child(
                            picture(image)
                                .w(px(TILE_WIDTH))
                                .h(px(TILE_HEIGHT))
                                .object_fit(ObjectFit::Cover)
                                .with_fallback(move || {
                                    // What it was written as stays readable.
                                    let src = src.clone();
                                    div()
                                        .id("broken")
                                        .size_full()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .p(px(6.0))
                                        .rounded(px(10.0))
                                        .border_1()
                                        .border_dashed()
                                        .border_color(border)
                                        .bg(gpui::transparent_black())
                                        .text_size(px(11.0))
                                        .text_color(muted)
                                        .child(broken.clone())
                                        .child(
                                            div()
                                                .id("broken-link")
                                                .max_w_full()
                                                .truncate()
                                                .text_color(info)
                                                .underline()
                                                .cursor_pointer()
                                                .on_click(move |_, window, cx| {
                                                    open_link(&src, window, cx)
                                                })
                                                .child(written.clone()),
                                        )
                                        .into_any_element()
                                }),
                        ),
                )
                .child(div().truncate().child(image.label.clone()))
                .into_any_element()
        });
        Some(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.0))
                .pt(px(6.0))
                .pl(px(2.0))
                .children(tiles)
                .into_any_element(),
        )
    }

    /// The opened picture, as large as the window allows, its name and
    /// "Abrir" over it.
    pub(super) fn image_viewer(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let image = self.image_open.clone()?;
        let viewport = window.viewport_size();
        let max_width = (f32::from(viewport.width) * 0.9).min(1152.0) - 16.0;
        let max_height = f32::from(viewport.height) * 0.85 - 56.0;
        let (width, height) = if image.remote() {
            (max_width.min(REMOTE_MAX), max_height.min(REMOTE_MAX))
        } else {
            fit(size_of(&image.src, cx)?, max_width, max_height)
        };
        let colors = cx.theme().colors.clone();
        let this = cx.entity().downgrade();
        let src = image.src.clone();
        Some(
            Dialog::new("room-image", move |_, cx| {
                let _ = this.update(cx, |room, cx| {
                    room.image_open = None;
                    cx.notify();
                });
            })
            .max_width(width + 16.0)
            .padding(8.0)
            .gap(8.0)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .pl(px(4.0))
                    .pr(px(28.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(colors.muted_foreground)
                            .child(image.label.clone()),
                    )
                    .child(
                        Button::new("room-image-open")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Xs)
                            .on_click(move |_, window, cx| open_link(&src, window, cx))
                            .child(cx.t("agents.room.images.open")),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "room-image-viewer".into())
                    .overflow_hidden()
                    .rounded(cx.theme().radius.md)
                    .child(
                        picture(&image)
                            .w(px(width))
                            .h(px(height))
                            .object_fit(ObjectFit::Contain),
                    ),
            )
            .into_any_element(),
        )
    }
}

/// A file opens in its app, an address in the browser.
fn open_link(src: &str, _: &mut Window, cx: &mut gpui::App) {
    if src.starts_with("https://") {
        cx.open_url(src);
    } else {
        cx.open_with_system(std::path::Path::new(src));
    }
}
