//! Configurações › Voz: the dictation's model (at most a few, all with
//! Portuguese; download, remove), its language, how ⌘⇧D works and a
//! microphone test with the live level (`docs/mockups/b7-ditado.html`).

use std::time::Duration;

use gpui::{AnyElement, Context, FontWeight, Task, div, prelude::*, px, relative};

use super::Settings;
use super::appearance::{heading, preference};
use crate::data::voice::{self, Shortcut, VoiceSettings};
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ToggleGroup, spinner};

const TEST_FOR: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct VoicePage {
    settings: Option<VoiceSettings>,
    /// The microphone test: its recording and the live level.
    test: Option<dcc_speech::Recording>,
    level: f32,
    /// The microphone is opening (maybe behind the system's prompt).
    opening: bool,
    test_error: Option<String>,
    _ticker: Option<Task<()>>,
}

impl Settings {
    pub(super) fn voice_settings(&mut self) -> VoiceSettings {
        self.voice
            .settings
            .get_or_insert_with(VoiceSettings::load)
            .clone()
    }

    pub(super) fn save_voice(&mut self, settings: VoiceSettings, cx: &mut Context<Self>) {
        settings.save();
        self.voice.settings = Some(settings);
        cx.notify();
    }

    fn download_voice_model(
        &mut self,
        model: &'static dcc_speech::SpeechModel,
        cx: &mut Context<Self>,
    ) {
        voice::start_download(model);
        self.tick_voice(cx);
    }

    fn remove_voice_model(
        &mut self,
        model: &'static dcc_speech::SpeechModel,
        cx: &mut Context<Self>,
    ) {
        voice::engine().unload();
        let _ = dcc_speech::download::remove(model);
        cx.notify();
    }

    fn test_microphone(&mut self, cx: &mut Context<Self>) {
        if self.voice.test.is_some() || self.voice.opening {
            self.voice.test = None;
            self.voice.opening = false;
            cx.notify();
            return;
        }
        self.voice.opening = true;
        self.voice.test_error = None;
        // Off the UI thread: the first time it waits on the system's prompt.
        let opening = cx
            .background_executor()
            .spawn(async { dcc_speech::Recorder::start() });
        cx.spawn(async move |this, cx| {
            let opened = opening.await;
            let _ = this.update(cx, |settings, cx| {
                if !settings.voice.opening {
                    return;
                }
                settings.voice.opening = false;
                match opened {
                    Ok(recording) => {
                        settings.voice.test = Some(recording);
                        settings.tick_voice(cx);
                    }
                    Err(error) => {
                        crate::screens::composer::mic_failed(&error, cx);
                        settings.voice.test_error = Some(
                            match error {
                                dcc_speech::mic::MicError::Denied => cx.t("composer.voice.denied"),
                                dcc_speech::mic::MicError::NoDevice => {
                                    cx.t("composer.voice.noDevice")
                                }
                                dcc_speech::mic::MicError::Failed(_) => {
                                    cx.t("composer.voice.failed")
                                }
                            }
                            .to_string(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Redraws the level and the download's progress while either runs.
    fn tick_voice(&mut self, cx: &mut Context<Self>) {
        self.voice._ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                let go_on = this
                    .update(cx, |settings, cx| {
                        let downloading = voice::download_state()
                            .is_some_and(|download| download.outcome().is_none());
                        if let Some(test) = &settings.voice.test {
                            settings.voice.level = test.level();
                            if test.elapsed() >= TEST_FOR {
                                if test.looks_denied() {
                                    settings.voice.test_error =
                                        Some(cx.t("composer.voice.denied").to_string());
                                }
                                settings.voice.test = None;
                            }
                        }
                        if !downloading {
                            voice::clear_download();
                        }
                        cx.notify();
                        downloading || settings.voice.test.is_some()
                    })
                    .unwrap_or(false);
                if !go_on {
                    break;
                }
            }
        }));
    }

    pub(super) fn voice_section(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let settings = self.voice_settings();
        let colors = cx.theme().colors.clone();
        let download = voice::download_state().filter(|download| download.outcome().is_none());
        let models = voice::models().iter().enumerate().map(|(index, model)| {
            let selected = settings.model() == model;
            let installed = voice::ready(model) || model.installed();
            let busy = download.as_ref().filter(|download| download.model == model);
            let size = format!("{} MB", model.size_bytes / 1_000_000);
            let hint = cx.t(&format!(
                "settings.voice.models.{}",
                model.id.replace('.', "_")
            ));
            let entity = cx.entity().downgrade();
            let pick = move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = entity.update(cx, |settings, cx| {
                    let mut voice = settings.voice_settings();
                    voice.model = model.id.to_string();
                    settings.save_voice(voice, cx);
                });
            };
            let action: AnyElement = if let Some(download) = busy {
                let (written, total) = download.progress();
                let fraction = if total == 0 {
                    0.0
                } else {
                    written as f32 / total as f32
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .w(px(150.0))
                    .child(spinner(("voice-model-downloading", index), 12.0))
                    .child(
                        div()
                            .flex_1()
                            .h(px(4.0))
                            .rounded_full()
                            .bg(colors.border)
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(fraction.clamp(0.0, 1.0)))
                                    .rounded_full()
                                    .bg(colors.foreground.opacity(0.8)),
                            ),
                    )
                    .into_any_element()
            } else if installed {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(Badge::new(
                        cx.t("settings.voice.installed"),
                        BadgeVariant::Secondary,
                    ))
                    .child(
                        Button::new(("voice-model-remove", index))
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(move |settings, _, _, cx| {
                                settings.remove_voice_model(model, cx)
                            }))
                            .child(cx.t("settings.voice.remove")),
                    )
                    .into_any_element()
            } else {
                Button::new(("voice-model-download", index))
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .disabled(download.is_some())
                    .on_click(cx.listener(move |settings, _, _, cx| {
                        settings.download_voice_model(model, cx)
                    }))
                    .child(cx.t("settings.voice.download"))
                    .into_any_element()
            };
            div()
                .id(("voice-model", index))
                .flex()
                .items_center()
                .gap(px(12.0))
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(10.0))
                .border_1()
                .border_color(if selected {
                    colors.foreground.opacity(0.35)
                } else {
                    colors.border.opacity(0.6)
                })
                .bg(if selected {
                    colors.background
                } else {
                    colors.background.opacity(0.0)
                })
                .cursor_pointer()
                .on_click(pick)
                .child(
                    div()
                        .size(px(14.0))
                        .rounded_full()
                        .border_1()
                        .border_color(colors.muted_foreground)
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(selected, |dot| {
                            dot.child(div().size(px(8.0)).rounded_full().bg(colors.foreground))
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(colors.foreground)
                                .child(model.label)
                                .when(model == dcc_speech::DEFAULT_MODEL, |row| {
                                    row.child(Badge::new(
                                        cx.t("settings.voice.recommended"),
                                        BadgeVariant::Outline,
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .mt(px(2.0))
                                .text_size(px(12.0))
                                .text_color(colors.muted_foreground)
                                .child(format!("{hint} · {size}")),
                        ),
                )
                .child(action)
        });
        let entity = cx.entity().downgrade();
        let language = ToggleGroup::new(
            "settings-voice-language",
            vec![
                cx.t("settings.voice.languageApp"),
                cx.t("settings.voice.languageAuto"),
            ],
            Some(usize::from(settings.language == "auto")),
        )
        .on_select(move |index, _, cx| {
            let _ = entity.update(cx, |settings, cx| {
                let mut voice = settings.voice_settings();
                voice.language = if index == 1 { "auto" } else { "app" }.to_string();
                settings.save_voice(voice, cx);
            });
        });
        let entity = cx.entity().downgrade();
        let shortcuts = [Shortcut::Both, Shortcut::Tap, Shortcut::Hold];
        let shortcut = ToggleGroup::new(
            "settings-voice-shortcut",
            vec![
                cx.t("settings.voice.shortcutBoth"),
                cx.t("settings.voice.shortcutTap"),
                cx.t("settings.voice.shortcutHold"),
            ],
            shortcuts.iter().position(|item| *item == settings.shortcut),
        )
        .on_select(move |index, _, cx| {
            let _ = entity.update(cx, |settings, cx| {
                let mut voice = settings.voice_settings();
                voice.shortcut = shortcuts[index.min(2)];
                settings.save_voice(voice, cx);
            });
        });
        let device = dcc_speech::Recorder::default_device_name()
            .unwrap_or_else(|| cx.t("composer.voice.noDevice").to_string());
        let testing = self.voice.test.is_some() || self.voice.opening;
        let level = self.voice.level.clamp(0.0, 1.0);
        let row = |title: gpui::SharedString,
                   hint: gpui::SharedString,
                   control: AnyElement,
                   cx: &Context<Self>| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(20.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(200.0))
                        .child(heading(title, hint, cx)),
                )
                .child(control)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(
                preference(cx)
                    .child(heading(
                        cx.t("settings.voice.modelTitle"),
                        cx.t_with(
                            "settings.voice.modelHint",
                            &Args::default().with("key", "⌘⇧D"),
                        ),
                        cx,
                    ))
                    .child(
                        div()
                            .mt(px(14.0))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .children(models),
                    ),
            )
            .child(
                preference(cx).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(18.0))
                        .child(row(
                            cx.t("settings.voice.languageTitle"),
                            cx.t("settings.voice.languageHint"),
                            language.into_any_element(),
                            cx,
                        ))
                        .child(row(
                            cx.t("settings.voice.shortcutTitle"),
                            cx.t("settings.voice.shortcutHint"),
                            shortcut.into_any_element(),
                            cx,
                        ))
                        .child(row(
                            cx.t("settings.voice.microphoneTitle"),
                            device.into(),
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .when(testing, |line| {
                                    line.child(
                                        div()
                                            .w(px(120.0))
                                            .h(px(6.0))
                                            .rounded_full()
                                            .bg(colors.border)
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(level))
                                                    .rounded_full()
                                                    .bg(colors.success),
                                            ),
                                    )
                                })
                                .child(
                                    Button::new("settings-voice-test")
                                        .variant(ButtonVariant::Outline)
                                        .size(ButtonSize::Sm)
                                        .on_click(cx.listener(|settings, _, _, cx| {
                                            settings.test_microphone(cx)
                                        }))
                                        .child(if testing {
                                            cx.t("settings.voice.stopTest")
                                        } else {
                                            cx.t("settings.voice.test")
                                        }),
                                )
                                .into_any_element(),
                            cx,
                        ))
                        .children(self.voice.test_error.clone().map(|error| {
                            div()
                                .text_size(px(12.0))
                                .text_color(colors.destructive)
                                .child(error)
                        })),
                ),
            )
            .child(self.voice_terms_card(cx))
            .into_any_element()
    }
}
