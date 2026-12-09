//! Configurações › Voz › Vocabulário (after T3 Code's custom words): words
//! typed comma-separated become terms; each term takes spellings the model
//! hears instead ("Arley" → Wharley) and can be removed.

use dcc_speech::vocabulary::{self, MAX_ALIASES, Term};
use gpui::{AnyElement, Context, Entity, FontWeight, Subscription, Window, div, prelude::*, px};

use super::Settings;
use super::appearance::{heading, preference};
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::text_input::{TextInput, TextInputEvent};
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon};

pub(super) struct VoiceTerms {
    words: Entity<TextInput>,
    alias: Entity<TextInput>,
    /// The term getting a spelling now (its field shows on its chip).
    alias_for: Option<String>,
    _events: [Subscription; 2],
}

impl VoiceTerms {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Settings>) -> Self {
        let words = cx.new(|cx| {
            TextInput::new(window, cx).with_placeholder(cx.t("settings.voice.termsPlaceholder"))
        });
        let alias = cx.new(|cx| {
            TextInput::new(window, cx).with_placeholder(cx.t("settings.voice.aliasPlaceholder"))
        });
        let words_events = cx.subscribe(&words, |settings, _, event, cx| match event {
            TextInputEvent::Submitted => settings.add_voice_terms(cx),
            _ => cx.notify(),
        });
        let alias_events = cx.subscribe(&alias, |settings, _, event, cx| match event {
            TextInputEvent::Submitted => settings.add_voice_alias(cx),
            TextInputEvent::Cancelled | TextInputEvent::Blurred => {
                settings.voice_terms.alias_for = None;
                cx.notify();
            }
            TextInputEvent::Changed => cx.notify(),
        });
        Self {
            words,
            alias,
            alias_for: None,
            _events: [words_events, alias_events],
        }
    }
}

impl Settings {
    fn save_voice_terms(&mut self, terms: Vec<Term>, cx: &mut Context<Self>) {
        let mut voice = self.voice_settings();
        voice.terms = vocabulary::normalize(&terms);
        self.save_voice(voice, cx);
    }

    fn add_voice_terms(&mut self, cx: &mut Context<Self>) {
        let typed = self.voice_terms.words.read(cx).text().to_string();
        let added = vocabulary::parse_terms(&typed);
        if added.is_empty() {
            return;
        }
        let mut terms = self.voice_settings().terms;
        terms.extend(added.into_iter().map(|term| Term {
            term,
            aliases: Vec::new(),
        }));
        self.save_voice_terms(terms, cx);
        self.voice_terms
            .words
            .update(cx, |input, cx| input.set_text("", cx));
    }

    fn start_voice_alias(&mut self, term: String, window: &mut Window, cx: &mut Context<Self>) {
        self.voice_terms.alias_for = Some(term);
        let alias = self.voice_terms.alias.clone();
        alias.update(cx, |input, cx| input.set_text("", cx));
        let handle = gpui::Focusable::focus_handle(alias.read(cx), cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn add_voice_alias(&mut self, cx: &mut Context<Self>) {
        let Some(term) = self.voice_terms.alias_for.take() else {
            return;
        };
        let alias = self.voice_terms.alias.read(cx).text().trim().to_string();
        if !alias.is_empty() {
            let mut terms = self.voice_settings().terms;
            if let Some(entry) = terms.iter_mut().find(|entry| entry.term == term) {
                entry.aliases.push(alias);
            }
            self.save_voice_terms(terms, cx);
        }
        cx.notify();
    }

    fn remove_voice_term(&mut self, term: &str, cx: &mut Context<Self>) {
        let mut terms = self.voice_settings().terms;
        terms.retain(|entry| entry.term != term);
        self.save_voice_terms(terms, cx);
    }

    pub(super) fn voice_terms_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let terms = self.voice_settings().terms;
        let typed = !self.voice_terms.words.read(cx).text().trim().is_empty();
        let field = |input: Entity<TextInput>, colors: &crate::theme::Palette| {
            div()
                .flex()
                .items_center()
                .h(px(30.0))
                .px(px(10.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(colors.input)
                .bg(colors.background)
                .text_size(px(13.0))
                .text_color(colors.foreground)
                .child(input)
        };
        let chips = terms.iter().enumerate().map(|(index, entry)| {
            let editing = self.voice_terms.alias_for.as_deref() == Some(entry.term.as_str());
            let term = entry.term.clone();
            let removed = entry.term.clone();
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .py(px(2.0))
                .pl(px(8.0))
                .pr(px(2.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(colors.border.opacity(0.6))
                .bg(colors.muted.opacity(0.3))
                .text_size(px(12.0))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(entry.term.clone()),
                )
                .when(!entry.aliases.is_empty(), |chip| {
                    chip.child(
                        div()
                            .text_color(colors.muted_foreground)
                            .child(format!("← {}", entry.aliases.join(", "))),
                    )
                })
                .map(|chip| {
                    if editing {
                        chip.child(
                            field(self.voice_terms.alias.clone(), &colors)
                                .w(px(130.0))
                                .h(px(24.0)),
                        )
                    } else {
                        chip.child(
                            Button::new(("voice-term-alias", index))
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Xs)
                                .text_size(12.0)
                                .disabled(entry.aliases.len() >= MAX_ALIASES)
                                .on_click(cx.listener(move |settings, _, window, cx| {
                                    settings.start_voice_alias(term.clone(), window, cx)
                                }))
                                .child(cx.t("settings.voice.alias")),
                        )
                    }
                })
                .child(
                    Button::new(("voice-term-remove", index))
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::IconXs)
                        .on_click(cx.listener(move |settings, _, _, cx| {
                            settings.remove_voice_term(&removed, cx)
                        }))
                        .child(Icon::new("x").size(12.0).stroke(2.0)),
                )
        });
        preference(cx)
            .child(heading(
                cx.t("settings.voice.termsTitle"),
                cx.t("settings.voice.termsHint"),
                cx,
            ))
            .child(
                div()
                    .mt(px(14.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        field(self.voice_terms.words.clone(), &colors)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        Button::new("voice-terms-add")
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .disabled(!typed)
                            .on_click(
                                cx.listener(|settings, _, _, cx| settings.add_voice_terms(cx)),
                            )
                            .child(cx.t("settings.voice.add")),
                    ),
            )
            .when(!terms.is_empty(), |card| {
                card.child(
                    div()
                        .mt(px(10.0))
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(chips),
                )
            })
            .into_any_element()
    }
}
