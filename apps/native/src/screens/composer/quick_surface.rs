//! The composer inside the quick composer's window
//! (`docs/mockups/quick-composer.html`, local): no card of its own, only the
//! text, what is attached under it, and one bar with +, the approval, the
//! model, the microphone and send. What it opens drops below the bar, where
//! the window makes room (`menu_open`).

use gpui::{
    AnyElement, Context, ExternalPaths, Focusable, FontWeight, ObjectFit, SharedString, Window,
    div, img, prelude::*, px,
};

use super::{Busy, Composer, controls, images, popups, surface, uploads_view, voice_view};
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, spinner};

impl Composer {
    /// Something of the composer's drops below it: the window makes room.
    pub fn menu_open(&self) -> bool {
        self.picker.open
            || self.mention.is_some()
            || self.approval_menu_open
            || self.attach_open
            || self.appshots.is_some()
            || self.annotator.is_some()
    }

    /// The host is launching what was sent: the button turns, and the field
    /// takes no other send.
    pub fn set_quick_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy.then_some(Busy::Sending);
        cx.notify();
    }

    /// An interrupted launch's prompt, back in the field.
    pub fn set_quick_prompt(&mut self, text: &str, cx: &mut Context<Self>) {
        let parts = super::prompt::parts_of(text);
        self.input
            .update(cx, |input, cx| input.set_parts(parts, cx));
    }

    /// The machine's agents are still being read: none is not "none ready".
    pub fn reading_agents(&self) -> bool {
        self.machine().is_some()
            && self.machine_accounts.read == super::machine_scope::MachineRead::Reading
    }

    /// Esc, before it closes the window: whether the composer had something
    /// of its own to close with it.
    pub fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        use super::picker_host::ModelPickerHost;
        if self.cancel_dictation(cx) {
            return true;
        }
        if self.mention.is_some() {
            self.close_mention(cx);
        } else if self.picker.open {
            self.set_picker_open(false, window, cx);
        } else if self.approval_menu_open || self.confirm_full_access {
            self.approval_menu_open = false;
            self.confirm_full_access = false;
            cx.notify();
        } else {
            return false;
        }
        true
    }
}

/// The pencil over the thumbnail, while the pointer is on the image.
fn annotate(
    offset: usize,
    stored: String,
    file: std::path::PathBuf,
    group: SharedString,
    cx: &mut Context<Composer>,
) -> AnyElement {
    let colors = cx.theme().colors.clone();
    div()
        .id(("quick-attachment-annotate", offset))
        .debug_selector(move || format!("quick-attachment-annotate-{offset}"))
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(colors.foreground.opacity(0.6))
        .text_color(colors.background)
        .opacity(0.0)
        .group_hover(group, |style| style.opacity(1.0))
        .on_click(cx.listener(move |composer, _, window, cx| {
            cx.stop_propagation();
            composer.open_annotator(stored.clone(), file.clone(), window, cx);
        }))
        .child(Icon::new("pencil").size(12.0).stroke(2.2))
        .into_any_element()
}

/// An image as its thumbnail and name; a click opens it.
pub(super) fn attachments(
    composer: &Composer,
    inset: f32,
    cx: &mut Context<Composer>,
) -> Option<AnyElement> {
    let images = images::images(composer, cx);
    if images.is_empty() {
        return None;
    }
    let colors = cx.theme().colors.clone();
    Some(
        div()
            .debug_selector(|| "quick-attachments".into())
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .px(px(inset))
            .py(px(4.0))
            .children(images.into_iter().map(|(offset, stored, path)| {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let (open, file, hover) = (path.clone(), path.clone(), colors.muted);
                let group = SharedString::from(format!("quick-attachment-{offset}"));
                div()
                    .id(("quick-attachment", offset))
                    .group(group.clone())
                    .flex()
                    .max_w(px(250.0))
                    .items_center()
                    .gap(px(8.0))
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(colors.border)
                    .pl(px(5.0))
                    .pr(px(6.0))
                    .py(px(5.0))
                    .text_size(px(12.0))
                    .line_height(px(17.0))
                    .cursor_pointer()
                    .on_click(move |_, _, cx| cx.open_with_system(&open))
                    .child(
                        div()
                            .relative()
                            .flex_shrink_0()
                            .w(px(38.0))
                            .h(px(26.0))
                            .overflow_hidden()
                            .rounded(px(6.0))
                            .bg(colors.muted)
                            .child(img(path).size_full().object_fit(ObjectFit::Cover))
                            .child(annotate(offset, stored, file, group, cx)),
                    )
                    .child(div().min_w_0().truncate().child(SharedString::from(name)))
                    .child(
                        div()
                            .id(("quick-attachment-remove", offset))
                            .debug_selector(move || format!("quick-attachment-remove-{offset}"))
                            .flex_shrink_0()
                            .rounded(px(5.0))
                            .p(px(2.0))
                            .text_color(colors.muted_foreground)
                            .hover(move |style| style.bg(hover))
                            .on_click(cx.listener(move |composer, _, _, cx| {
                                cx.stop_propagation();
                                composer
                                    .input
                                    .update(cx, |input, cx| input.remove_chip(offset, cx));
                            }))
                            .child(Icon::new("x").size(11.0).stroke(2.2)),
                    )
            }))
            .into_any_element(),
    )
}

/// "Ativar acesso completo?" in the window itself: a dialog would dim the
/// app behind it.
pub(super) fn full_access(composer: &Composer, cx: &mut Context<Composer>) -> Option<AnyElement> {
    if !composer.confirm_full_access {
        return None;
    }
    let colors = cx.theme().colors.clone();
    Some(
        div()
            .debug_selector(|| "quick-full-access".into())
            .flex()
            .items_center()
            .gap(px(10.0))
            .mx(px(12.0))
            .mt(px(6.0))
            .px(px(12.0))
            .py(px(9.0))
            .rounded(px(11.0))
            .bg(tw::ORANGE_500.alpha(0.1))
            .text_size(px(12.5))
            .line_height(px(18.0))
            .child(
                Icon::new("shield-alert")
                    .size(16.0)
                    .color(tw::ORANGE_500.hsla()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(cx.t("composer.approval.confirm.title")),
                    )
                    .child(
                        div()
                            .text_color(colors.muted_foreground)
                            .child(cx.t("composer.approval.confirm.description")),
                    ),
            )
            .child(
                Button::new("quick-full-access-cancel")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|composer, _, _, cx| {
                        composer.confirm_full_access = false;
                        cx.notify();
                    }))
                    .child(cx.t("composer.approval.confirm.cancel")),
            )
            .child(
                Button::new("quick-full-access-enable")
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|composer, _, _, cx| {
                        composer.confirm_full_access = false;
                        composer.set_approval(
                            dcc_core::domain::provider::ProviderApprovalPolicy::FullAccess,
                            cx,
                        );
                    }))
                    .child(cx.t("composer.approval.confirm.enable")),
            )
            .into_any_element(),
    )
}

pub(super) fn send_button(composer: &Composer, cx: &mut Context<Composer>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let going = composer.going_as(Busy::Sending);
    let ready = composer.can_send(cx);
    let strong = ready || going;
    div()
        .id("composer-send")
        .debug_selector(|| "quick-send".into())
        .flex()
        .flex_shrink_0()
        .size(px(28.0))
        .items_center()
        .justify_center()
        .rounded(px(9.0))
        .map(|button| {
            if strong {
                button
                    .bg(colors.primary)
                    .text_color(colors.primary_foreground)
            } else {
                button.bg(colors.muted).text_color(colors.muted_foreground)
            }
        })
        .when(ready, |button| {
            button
                .cursor_pointer()
                .on_click(cx.listener(|composer, _, window, cx| composer.send(window, cx)))
        })
        .child(if going {
            spinner("composer-sending", 14.0).into_any_element()
        } else {
            Icon::new("arrow-up")
                .size(16.0)
                .stroke(2.0)
                .into_any_element()
        })
        .into_any_element()
}

pub(super) fn render(composer: &mut Composer, cx: &mut Context<Composer>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let input = composer.input.clone();
    let voice_bar = voice_view::voice_bar(composer, cx);
    let text = div()
        .id("composer-input")
        .relative()
        .min_h(px(66.0))
        .px(px(20.0))
        .pt(px(10.0))
        .pb(px(4.0))
        .text_size(px(15.0))
        .line_height(px(22.0))
        .text_color(colors.foreground)
        .cursor_text()
        .on_click(move |_, window, cx| {
            let handle = input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        })
        .child(composer.input.clone())
        .children(popups::mention_popup(composer, cx));
    let bar = div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .px(px(12.0))
        .pt(px(6.0))
        .pb(px(12.0))
        .child(popups::attach_menu(composer, cx))
        .child(controls::approval_menu(composer, cx))
        .child(div().flex_1())
        .children(match voice_bar {
            Some(bar) => Some(bar),
            None => surface::model_chip(composer, cx),
        })
        .children(voice_view::mic_button(composer, cx))
        .child(send_button(composer, cx));
    let inset = |strip: AnyElement| div().px(px(12.0)).child(strip);
    div()
        .id("composer")
        .relative()
        .flex()
        .flex_col()
        .on_modifiers_changed(cx.listener(|composer, event, window, cx| {
            composer.dictation_modifiers(event, window, cx)
        }))
        .on_drop(cx.listener(|composer, paths: &ExternalPaths, _, cx| {
            composer.add_paths(paths.paths().to_vec(), cx)
        }))
        .children(uploads_view::strip(composer, 0.0, cx).map(inset))
        .children(voice_view::download_strip(composer, cx).map(inset))
        .child(text)
        .children(attachments(composer, 20.0, cx))
        .children(
            uploads_view::waiting_note(composer, cx).map(|note| div().px(px(20.0)).child(note)),
        )
        .children(full_access(composer, cx))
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
