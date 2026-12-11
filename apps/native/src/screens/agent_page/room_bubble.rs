//! The person's message in the team room: their words in Synara's bubble
//! on the right, a firmer fill than an answer's, drawn
//! as the composer's chat draws a prompt (links inline with their site's
//! icon, an `@Agent` a pill in the agent's color), the images they attached
//! as thumbnails (`room_images`) under it, and who took it.

use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*, px, relative};

use super::room::TeamRoom;
use super::room_said::Said;
use crate::markdown::{MarkdownStyle, render_markdown};
use crate::theme::ActiveTheme;

impl TeamRoom {
    pub(super) fn person_line(
        &self,
        key: String,
        said: &Said,
        note: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let thumbs = self.image_thumbs(&key, said.images.clone(), cx);
        let bubble = (!said.words.is_empty()).then(|| {
            div()
                .max_w(relative(super::room_view::BUBBLE_WIDTH))
                .px(px(14.0))
                .py(px(9.0))
                .rounded(px(super::room_view::BUBBLE_CORNER))
                .bg(colors.foreground.opacity(0.13))
                .text_size(px(13.5))
                .text_color(colors.foreground)
                .child(render_markdown(
                    &said.blocks,
                    MarkdownStyle::prompt(),
                    &format!("{key}-words"),
                    window,
                    cx,
                ))
        });
        // Its own copy button, while the pointer is over the message.
        let group = SharedString::from(format!("{key}-row"));
        let copy = (!said.words.is_empty()).then(|| {
            div()
                .opacity(0.0)
                .group_hover(group.clone(), |style| style.opacity(1.0))
                .child(self.copy_button(&key, &said.words, cx))
        });
        div()
            .debug_selector(move || key.clone())
            .group(group.clone())
            .flex()
            .flex_col()
            .items_end()
            .gap(px(4.0))
            .children(bubble)
            .children(thumbs)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(11.0))
                    .text_color(colors.muted_foreground)
                    .children(copy)
                    .child(note),
            )
            .into_any_element()
    }
}
