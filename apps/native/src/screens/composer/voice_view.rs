//! How a dictation looks in the composer (`docs/mockups/b7-ditado.html`):
//! the microphone beside send; recording, the bar's right side becomes a red
//! dot, the waveform, the time, Cancelar and Pronto; then "Transcrevendo…";
//! the first time, a strip with the model's download above the field.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px, relative};

use super::Composer;
use super::voice::{VoicePhase, WAVE_BARS};
use crate::data::voice;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Tooltip, spinner};

/// The microphone beside send (hidden while a dictation runs: the bar shows
/// it instead).
pub(super) fn mic_button(composer: &Composer, cx: &mut Context<Composer>) -> Option<AnyElement> {
    if composer.voice.active() || composer.quick {
        return None;
    }
    let downloading = matches!(
        composer.voice.phase,
        VoicePhase::Downloading | VoicePhase::Starting
    );
    let button = Button::new("composer-voice")
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::Icon)
        .disabled(!composer.session.usable() || downloading)
        .on_click(cx.listener(|composer, _, window, cx| composer.toggle_dictation(window, cx)))
        .child(if downloading {
            spinner("composer-voice-loading", 14.0).into_any_element()
        } else {
            Icon::new("mic").size(15.0).stroke(2.0).into_any_element()
        });
    Some(
        Tooltip::text("composer-voice-tip", button, cx.t("composer.voice.tooltip"))
            .into_any_element(),
    )
}

/// Recording or transcribing: the bar's right side.
pub(super) fn voice_bar(composer: &Composer, cx: &mut Context<Composer>) -> Option<AnyElement> {
    let colors = cx.theme().colors.clone();
    match &composer.voice.phase {
        VoicePhase::Recording(_) => {
            let elapsed = composer.voice.elapsed().as_secs();
            let bars = (0..WAVE_BARS).map(|index| {
                let level = WAVE_BARS
                    .checked_sub(composer.voice.levels.len())
                    .and_then(|pad| index.checked_sub(pad))
                    .and_then(|at| composer.voice.levels.get(at).copied())
                    .unwrap_or(0.0);
                let height = 4.0 + level.clamp(0.0, 1.0) * 16.0;
                div()
                    .w(px(3.0))
                    .h(px(height))
                    .rounded(px(2.0))
                    .bg(colors.foreground.opacity(0.75))
            });
            Some(
                div()
                    .id("composer-voice-recording")
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(div().size(px(8.0)).rounded_full().bg(colors.destructive))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .h(px(22.0))
                            .children(bars),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(colors.muted_foreground)
                            .child(format!("{}:{:02}", elapsed / 60, elapsed % 60)),
                    )
                    .child(
                        Button::new("composer-voice-cancel")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|composer, _, _, cx| {
                                composer.cancel_dictation(cx);
                            }))
                            .child(with_key(cx.t("composer.voice.cancel"), "esc", false, cx)),
                    )
                    .child(
                        Button::new("composer-voice-done")
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|composer, _, window, cx| {
                                composer.finish_dictation(false, window, cx)
                            }))
                            .child(with_key(cx.t("composer.voice.done"), "⌘⇧D", true, cx)),
                    )
                    .into_any_element(),
            )
        }
        VoicePhase::Transcribing => Some(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(12.5))
                .text_color(colors.muted_foreground)
                .child(spinner("composer-voice-transcribing", 13.0))
                .child(cx.t("composer.voice.transcribing"))
                .child(
                    Button::new("composer-voice-cancel-final")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|composer, _, _, cx| {
                            composer.cancel_dictation(cx);
                        }))
                        .child(cx.t("composer.voice.cancel")),
                )
                .into_any_element(),
        ),
        _ => None,
    }
}

fn with_key(
    label: gpui::SharedString,
    key: &'static str,
    on_primary: bool,
    cx: &mut Context<Composer>,
) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let tone = if on_primary {
        colors.primary_foreground
    } else {
        colors.muted_foreground
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(label)
        .child(
            div()
                .px(px(4.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(tone.opacity(0.35))
                .text_size(px(10.5))
                .text_color(tone)
                .child(key),
        )
        .into_any_element()
}

/// The first dictation: the model downloading, above the field.
pub(super) fn download_strip(
    composer: &Composer,
    cx: &mut Context<Composer>,
) -> Option<AnyElement> {
    if !matches!(composer.voice.phase, VoicePhase::Downloading) {
        return None;
    }
    let download = voice::download_state()?;
    let (written, total) = download.progress();
    let colors = cx.theme().colors.clone();
    let mb = |bytes: u64| (bytes / 1_000_000).to_string();
    let fraction = if total == 0 {
        0.0
    } else {
        (written as f32 / total as f32).clamp(0.0, 1.0)
    };
    let detail = cx.t_with(
        "composer.voice.downloadDetail",
        &Args::default()
            .with("done", mb(written))
            .with("total", mb(total)),
    );
    Some(
        div()
            .id("composer-voice-download")
            .mb(px(8.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(10.0))
            .py(px(8.0))
            .rounded(px(12.0))
            .bg(colors.muted.opacity(0.6))
            .child(
                div()
                    .size(px(30.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(9.0))
                    .bg(colors.card)
                    .text_color(colors.muted_foreground)
                    .child(Icon::new("mic").size(15.0).stroke(2.0)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .gap(px(4.0))
                            .text_size(px(12.5))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(colors.foreground)
                                    .child(cx.t("composer.voice.downloading")),
                            )
                            .child(div().text_color(colors.muted_foreground).child(detail)),
                    )
                    .child(
                        div()
                            .h(px(4.0))
                            .w_full()
                            .rounded_full()
                            .bg(colors.border)
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(fraction))
                                    .rounded_full()
                                    .bg(colors.foreground.opacity(0.8)),
                            ),
                    ),
            )
            .child(
                Button::new("composer-voice-download-cancel")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|composer, _, _, cx| {
                        composer.cancel_dictation(cx);
                    }))
                    .child(cx.t("composer.voice.cancel")),
            )
            .into_any_element(),
    )
}
