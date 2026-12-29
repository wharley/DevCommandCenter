//! The composer at the foot of a floating conversation
//! (`docs/mockups/quick-composer.html`, local): a small card with the text
//! and one bar — +, the approval as its shield, the model, the microphone,
//! and stop while the agent works (or send, once something is written).

use gpui::{AnyElement, Context, ExternalPaths, Focusable, div, prelude::*, px};

use super::{
    Busy, Composer, controls, machine_away, popups, queue, quick_surface, reply, strips, surface,
    uploads_view, voice_view,
};
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::{Tooltip, pulse_spinner};

/// Stop: the bar's strong button, or a quiet one beside send.
fn stop_button(composer: &Composer, strong: bool, cx: &mut Context<Composer>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let stopping = composer.busy == Some(Busy::Stopping);
    let mark = if strong {
        colors.primary_foreground
    } else {
        colors.foreground
    };
    let button = div()
        .id("composer-stop")
        .debug_selector(|| "float-stop".into())
        .flex()
        .flex_shrink_0()
        .size(px(28.0))
        .items_center()
        .justify_center()
        .rounded(px(9.0))
        .bg(if strong { colors.primary } else { colors.muted })
        .text_color(mark)
        .cursor_pointer()
        .on_click(cx.listener(|composer, _, _, cx| composer.stop(cx)))
        .child(if stopping {
            pulse_spinner("composer-stopping", 14.0).into_any_element()
        } else {
            div()
                .size(px(10.0))
                .rounded(px(2.0))
                .bg(mark)
                .into_any_element()
        });
    Tooltip::text("composer-stop-tip", button, cx.t("floatChat.stop")).into_any_element()
}

pub(super) fn render(composer: &mut Composer, cx: &mut Context<Composer>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let input = composer.input.clone();
    let running = composer.session.running;
    let written = !composer.prompt(cx).trim().is_empty();
    let voice_bar = voice_view::voice_bar(composer, cx);
    let away = machine_away::away(composer);
    let text = div()
        .id("composer-input")
        .relative()
        .px(px(14.0))
        .pt(px(10.0))
        .pb(px(2.0))
        .text_size(px(13.5))
        .line_height(px(20.0))
        .text_color(colors.foreground)
        .cursor_text()
        .on_click(move |_, window, cx| {
            let handle = input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        })
        .child(composer.input.clone());
    let bar = div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .px(px(6.0))
        .pt(px(4.0))
        .pb(px(6.0))
        .child(popups::attach_menu(composer, cx))
        .child(controls::approval_menu(composer, cx))
        .child(div().flex_1())
        .children(match voice_bar {
            Some(bar) => Some(bar),
            // A long model name gives way to the buttons.
            None => surface::model_chip(composer, cx).map(|chip| {
                div()
                    .flex()
                    .min_w_0()
                    .overflow_hidden()
                    .child(chip)
                    .into_any_element()
            }),
        })
        .children(voice_view::mic_button(composer, cx))
        .when(running, |bar| {
            bar.child(stop_button(composer, !written, cx))
        })
        .when(!running || written, |bar| {
            bar.child(quick_surface::send_button(composer, cx))
        });
    let inset = |strip: AnyElement| div().px(px(12.0)).pt(px(8.0)).child(strip);
    div()
        .id("composer")
        .debug_selector(|| "float-composer".into())
        .relative()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .mx(px(12.0))
        .mb(px(12.0))
        .rounded(px(14.0))
        .border_1()
        .border_color(colors.border)
        .bg(colors.sidebar)
        .on_modifiers_changed(cx.listener(|composer, event, window, cx| {
            composer.dictation_modifiers(event, window, cx)
        }))
        .on_drop(cx.listener(|composer, paths: &ExternalPaths, _, cx| {
            composer.add_paths(paths.paths().to_vec(), cx)
        }))
        .children(popups::mention_popup(composer, cx))
        .children(uploads_view::strip(composer, 0.0, cx).map(inset))
        .children(strips::usage_limit_strip(composer, cx).map(inset))
        .children(strips::goal_strip(composer, cx).map(inset))
        .children(queue::queue_tray(composer, cx).map(inset))
        .children(reply::quote_strip(composer, cx).map(inset))
        .children(voice_view::download_strip(composer, cx).map(inset))
        .child(text)
        .children(quick_surface::attachments(composer, 14.0, cx))
        .children(
            uploads_view::waiting_note(composer, cx).map(|note| div().px(px(14.0)).child(note)),
        )
        // A line of its own: the bar has no room to share.
        .children(away.map(|place| {
            div()
                .px(px(14.0))
                .pt(px(4.0))
                .child(machine_away::reason(&place, cx))
        }))
        .children(quick_surface::full_access(composer, cx))
        .child(bar)
        .children(composer.appshots.as_ref().map(|(dialog, _)| dialog.clone()))
        .children(
            composer
                .annotator
                .as_ref()
                .map(|(editor, _)| editor.clone()),
        )
        .into_any_element()
}
