//! Voice dictation in the composer (⌘⇧D or the microphone): the live text
//! goes in at the caret, muted until the dictation ends; Pronto (⌘⇧D again)
//! decodes the rest, Esc throws it all away, Enter ends it and sends. Held
//! down, ⌘⇧D talks while held. The first time, the model downloads first.

use std::time::{Duration, Instant};

use gpui::{Context, Focusable, ModifiersChangedEvent, Task, Window};

use super::Composer;
use crate::data::voice::{self, Shortcut, VoiceSettings};
use crate::i18n::Translate;
use crate::ui::Toaster;

gpui::actions!(
    composer,
    [
        /// ⌘⇧D: start or finish a dictation in the composer.
        ToggleDictation
    ]
);

pub(crate) fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([gpui::KeyBinding::new("cmd-shift-d", ToggleDictation, None)]);
}

/// Redraws the waveform and picks up the live text this often.
const TICK: Duration = Duration::from_millis(80);
/// Held longer than this, ⌘⇧D is push-to-talk: letting go finishes.
const HOLD: Duration = Duration::from_millis(400);
/// The waveform's bars.
pub(crate) const WAVE_BARS: usize = 16;
/// A refused microphone shows as pure silence for this long.
const DENIED_AFTER: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub(crate) enum VoicePhase {
    #[default]
    Idle,
    /// The model is downloading (its strip above the field).
    Downloading,
    /// The microphone is opening off the UI thread (the first time, behind
    /// the system's permission prompt).
    Starting,
    Recording(Box<dcc_speech::Dictation>),
    /// The rest is being decoded after Pronto.
    Transcribing,
}

/// Where the dictated text sits in the field.
#[derive(Clone, Default)]
struct Inserted {
    at: usize,
    text: String,
}

#[derive(Default)]
pub(crate) struct VoiceState {
    pub(crate) phase: VoicePhase,
    pub(crate) levels: std::collections::VecDeque<f32>,
    inserted: Inserted,
    /// When ⌘⇧D went down, while it may still be held.
    pressed: Option<Instant>,
    /// Enter ended the dictation: send once the text is in.
    send_after: bool,
    /// A newer dictation (or a cancel) makes an older answer stale.
    generation: u64,
    _ticker: Option<Task<()>>,
}

impl VoiceState {
    pub(crate) fn active(&self) -> bool {
        matches!(
            self.phase,
            VoicePhase::Recording(_) | VoicePhase::Transcribing
        )
    }

    pub(crate) fn elapsed(&self) -> Duration {
        match &self.phase {
            VoicePhase::Recording(dictation) => dictation.elapsed(),
            _ => Duration::ZERO,
        }
    }
}

impl Composer {
    /// ⌘⇧D or the microphone button.
    pub(crate) fn toggle_dictation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.session.usable() {
            return;
        }
        match self.voice.phase {
            VoicePhase::Idle => {
                self.voice.pressed = Some(Instant::now());
                self.start_dictation(window, cx);
            }
            VoicePhase::Recording(_) => self.finish_dictation(false, window, cx),
            VoicePhase::Downloading | VoicePhase::Starting | VoicePhase::Transcribing => {}
        }
    }

    fn start_dictation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = VoiceSettings::load();
        let model = settings.model();
        if !voice::ready(model) {
            voice::start_download(model);
            self.voice.phase = VoicePhase::Downloading;
            self.voice.pressed = None;
            self.start_ticker(window, cx);
            cx.notify();
            return;
        }
        let locale = cx.global::<crate::i18n::I18n>().locale();
        let language = settings.language_code(locale);
        self.voice.phase = VoicePhase::Starting;
        self.voice.generation += 1;
        let generation = self.voice.generation;
        let engine = voice::engine().clone();
        let terms = settings.terms.clone();
        // Opening the microphone can wait on the system's prompt: never on
        // the UI thread (the prompt needs it free).
        let opening = cx
            .background_executor()
            .spawn(async move { dcc_speech::Dictation::start(engine, model, language, terms) });
        cx.spawn_in(window, async move |this, cx| {
            let opened = opening.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.dictation_opened(generation, opened, window, cx)
            });
        })
        .detach();
        cx.notify();
    }

    fn dictation_opened(
        &mut self,
        generation: u64,
        opened: Result<dcc_speech::Dictation, dcc_speech::mic::MicError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Cancelled (Esc) while the microphone was opening: let it go.
        if generation != self.voice.generation || !matches!(self.voice.phase, VoicePhase::Starting)
        {
            return;
        }
        match opened {
            Ok(dictation) => {
                self.voice.levels.clear();
                self.voice.send_after = false;
                let at = self.input.read(cx).cursor();
                self.voice.inserted = Inserted {
                    at,
                    text: String::new(),
                };
                self.voice.phase = VoicePhase::Recording(Box::new(dictation));
                let handle = self.input.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
                self.start_ticker(window, cx);
            }
            Err(error) => {
                self.voice.phase = VoicePhase::Idle;
                self.voice.pressed = None;
                mic_failed(&error, cx);
            }
        }
        cx.notify();
    }

    /// Pronto, ⌘⇧D again, letting go of a held ⌘⇧D, Enter (`send`) or the
    /// five-minute limit: decode the rest and put the text in for good.
    pub(crate) fn finish_dictation(
        &mut self,
        send: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let VoicePhase::Recording(dictation) = std::mem::take(&mut self.voice.phase) else {
            return;
        };
        self.voice.phase = VoicePhase::Transcribing;
        self.voice.pressed = None;
        self.voice.send_after = send;
        let generation = self.voice.generation;
        let answer = dictation.finish();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { answer.recv().unwrap_or_else(|_| Err("stopped".into())) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.voice.generation != generation {
                    return;
                }
                this.voice.phase = VoicePhase::Idle;
                match result {
                    Ok(text) => {
                        this.place_dictated(&text, cx);
                        this.input
                            .update(cx, |input, cx| input.set_pending(None, cx));
                        if this.voice.send_after && !text.trim().is_empty() {
                            this.send(window, cx);
                        } else if text.trim().is_empty() {
                            Toaster::info(cx.t("composer.voice.nothingHeard"), cx);
                        }
                    }
                    Err(error) => {
                        this.remove_dictated(cx);
                        Toaster::error_with(cx.t("composer.voice.failed"), error, cx);
                    }
                }
                this.voice.send_after = false;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Cancelar or Esc: the microphone stops and the dictated text goes away.
    pub(crate) fn cancel_dictation(&mut self, cx: &mut Context<Self>) -> bool {
        match std::mem::take(&mut self.voice.phase) {
            VoicePhase::Idle => return false,
            VoicePhase::Downloading => {
                if let Some(download) = voice::download_state() {
                    download.cancel();
                }
            }
            VoicePhase::Recording(dictation) => drop(dictation),
            VoicePhase::Starting | VoicePhase::Transcribing => {}
        }
        self.voice.generation += 1;
        self.voice.pressed = None;
        self.voice._ticker = None;
        self.remove_dictated(cx);
        cx.notify();
        true
    }

    /// A held ⌘⇧D let go: push-to-talk ends (a quick tap keeps recording).
    pub(crate) fn dictation_modifiers(
        &mut self,
        event: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pressed) = self.voice.pressed else {
            return;
        };
        let held = event.modifiers.platform && event.modifiers.shift;
        if held {
            return;
        }
        self.voice.pressed = None;
        let shortcut = VoiceSettings::load().shortcut;
        let long = pressed.elapsed() >= HOLD;
        if matches!(self.voice.phase, VoicePhase::Recording(_))
            && (shortcut == Shortcut::Hold || (shortcut == Shortcut::Both && long))
        {
            self.finish_dictation(false, window, cx);
        }
    }

    fn start_ticker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.voice._ticker = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let go_on = this
                    .update_in(cx, |this, window, cx| this.voice_tick(window, cx))
                    .unwrap_or(false);
                if !go_on {
                    break;
                }
            }
        }));
    }

    /// One tick: the waveform, the live text, the limits. `false` stops.
    fn voice_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match &self.voice.phase {
            VoicePhase::Downloading => {
                let Some(download) = voice::download_state() else {
                    self.voice.phase = VoicePhase::Idle;
                    cx.notify();
                    return false;
                };
                if let Some(outcome) = download.outcome() {
                    self.voice.phase = VoicePhase::Idle;
                    voice::clear_download();
                    match outcome {
                        Ok(()) => Toaster::success_with(
                            cx.t("composer.voice.ready"),
                            cx.t("composer.voice.readyHint"),
                            cx,
                        ),
                        Err(dcc_speech::download::DownloadError::Cancelled) => {}
                        Err(error) => Toaster::error_with(
                            cx.t("composer.voice.downloadFailed"),
                            error.to_string(),
                            cx,
                        ),
                    }
                    cx.notify();
                    return false;
                }
                cx.notify();
                true
            }
            VoicePhase::Recording(dictation) => {
                let level = dictation.level();
                let live = dictation.text();
                let error = dictation.error();
                let elapsed = dictation.elapsed();
                let denied = elapsed >= DENIED_AFTER && dictation.looks_denied();
                if self.voice.levels.len() >= WAVE_BARS {
                    self.voice.levels.pop_front();
                }
                self.voice.levels.push_back(level);
                if denied {
                    self.cancel_dictation(cx);
                    mic_failed(&dcc_speech::mic::MicError::Denied, cx);
                    return false;
                }
                if let Some(error) = error {
                    self.cancel_dictation(cx);
                    Toaster::error_with(cx.t("composer.voice.failed"), error, cx);
                    return false;
                }
                if live != self.voice.inserted.text.trim() {
                    self.place_dictated(&live, cx);
                    let range = self.dictated_range();
                    self.input
                        .update(cx, |input, cx| input.set_pending(range, cx));
                }
                if elapsed >= dcc_speech::dictation::MAX_DURATION {
                    self.finish_dictation(false, window, cx);
                }
                cx.notify();
                true
            }
            VoicePhase::Transcribing => true,
            VoicePhase::Idle | VoicePhase::Starting => false,
        }
    }

    fn dictated_range(&self) -> Option<std::ops::Range<usize>> {
        let Inserted { at, text } = &self.voice.inserted;
        (!text.is_empty()).then(|| *at..*at + text.len())
    }

    /// Puts `text` where the dictation started, in place of what it put
    /// there before. Typing meanwhile moved things: then it goes at the caret.
    fn place_dictated(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.trim();
        let field = self.input.read(cx).text().to_string();
        let Inserted {
            mut at,
            text: before,
        } = self.voice.inserted.clone();
        let still_there = field.get(at..at + before.len()) == Some(before.as_str());
        if !still_there {
            at = self.input.read(cx).cursor();
        }
        let range = if still_there {
            at..at + before.len()
        } else {
            at..at
        };
        let needs_space = at > 0
            && !text.is_empty()
            && field[..at]
                .chars()
                .next_back()
                .is_some_and(|c| !c.is_whitespace());
        let placed = if needs_space {
            format!(" {text}")
        } else {
            text.to_string()
        };
        self.input
            .update(cx, |input, cx| input.replace_range(range, &placed, cx));
        self.voice.inserted = Inserted { at, text: placed };
    }

    fn remove_dictated(&mut self, cx: &mut Context<Self>) {
        let range = self.dictated_range();
        let field = self.input.read(cx).text().to_string();
        let inserted = std::mem::take(&mut self.voice.inserted);
        self.input.update(cx, |input, cx| {
            input.set_pending(None, cx);
            if let Some(range) =
                range.filter(|range| field.get(range.clone()) == Some(inserted.text.as_str()))
            {
                input.replace_range(range, "", cx);
            }
        });
    }
}

pub(crate) fn mic_failed(error: &dcc_speech::mic::MicError, cx: &mut gpui::App) {
    use dcc_speech::mic::MicError;
    match error {
        MicError::Denied => {
            Toaster::error_with(
                cx.t("composer.voice.denied"),
                cx.t("composer.voice.deniedHint"),
                cx,
            );
            // Straight to the right pane: the person only has to tick the app.
            #[cfg(target_os = "macos")]
            let _ = std::process::Command::new("open")
                .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
                .spawn();
        }
        MicError::NoDevice => Toaster::error(cx.t("composer.voice.noDevice"), cx),
        MicError::Failed(reason) => {
            Toaster::error_with(cx.t("composer.voice.failed"), reason.clone(), cx)
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::Inserted;
    use crate::screens::composer::tests::open;

    /// The live text lands at the caret with a space, each newer guess
    /// replaces the last, and a cancel takes exactly it back out.
    #[gpui::test]
    fn dictated_text_follows_the_caret_and_comes_back_out(cx: &mut TestAppContext) {
        let (composer, cx) = open(cx);
        composer.update(cx, |composer, cx| {
            composer
                .input
                .update(cx, |input, cx| input.set_text("corrige o", cx));
            let at = composer.input.read(cx).cursor();
            composer.voice.inserted = Inserted {
                at,
                text: String::new(),
            };
            composer.place_dictated(" teste ", cx);
            assert_eq!(composer.input.read(cx).text(), "corrige o teste");
            composer.place_dictated("teste do botão", cx);
            assert_eq!(composer.input.read(cx).text(), "corrige o teste do botão");
            composer.remove_dictated(cx);
            assert_eq!(composer.input.read(cx).text(), "corrige o");
        });
    }

    /// If the person edits the dictated words meanwhile, the next guess goes
    /// to the caret instead of overwriting their edit.
    #[gpui::test]
    fn an_edited_guess_is_left_alone(cx: &mut TestAppContext) {
        let (composer, cx) = open(cx);
        composer.update(cx, |composer, cx| {
            composer.voice.inserted = Inserted::default();
            composer.place_dictated("olá", cx);
            composer
                .input
                .update(cx, |input, cx| input.set_text("oi", cx));
            composer.place_dictated("olá mundo", cx);
            assert_eq!(composer.input.read(cx).text(), "oi olá mundo");
        });
    }
}
