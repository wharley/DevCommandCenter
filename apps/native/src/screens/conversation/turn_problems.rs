//! Where the reading ends, what the last turn left broken (B6, slice 6):
//! "O turno deixou 2 erros novos · 1 resolvido", the first few with their
//! place, "Ver Problemas" and "Pedir para consertar" (the request goes to
//! the composer, never sent by itself). Only when the editor's server
//! already ran for the checkout at the turn's start (`data::lsp::turns`).

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{AnyElement, Context, FontWeight, Window, div, prelude::*, px};

use super::{ConversationEvent, ConversationView};
use crate::data::lsp::turns::{TurnRecap, turn_checks};
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon};

/// Listed on the card; the rest are counted.
const LISTED: usize = 5;

impl ConversationView {
    /// The recap of the task on screen.
    pub(super) fn turn_recap(&self, cx: &mut Context<Self>) -> Option<Arc<TurnRecap>> {
        let task_id = self.task_id.as_deref()?;
        turn_checks(cx).read(cx).recap(task_id)
    }

    /// The end of the reading grows or shrinks with the card.
    pub(super) fn turn_checks_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(data) = self.data.as_ref() {
            let end = data.rows.len() + 1;
            self.list.remeasure_items(end..end + 1);
        }
        cx.notify();
    }

    fn ask_to_fix(&mut self, recap: &TurnRecap, window: &mut Window, cx: &mut Context<Self>) {
        let mut texts: HashMap<String, String> = HashMap::new();
        for problem in &recap.new {
            texts.entry(problem.path.clone()).or_insert_with(|| {
                std::fs::read_to_string(std::path::Path::new(&recap.root).join(&problem.path))
                    .unwrap_or_default()
            });
        }
        let english = crate::screens::file_view::english(cx);
        let prompt =
            crate::screens::stage::problems_view::problems_prompt(&recap.new, &texts, english);
        let sent = self
            .composer
            .update(cx, |composer, cx| composer.append_text(&prompt, window, cx));
        if sent && let Some(task_id) = self.task_id.clone() {
            turn_checks(cx).update(cx, |checks, cx| checks.dismiss(&task_id, cx));
        }
    }
}

pub(super) fn turn_problems(
    view: &ConversationView,
    cx: &mut Context<ConversationView>,
) -> Option<AnyElement> {
    let recap = view.turn_recap(cx)?;
    let colors = cx.theme().colors.clone();
    let mono = cx.theme().fonts.mono.clone();
    let error = crate::screens::file_view::severity_color(dcc_infra::lsp::Severity::Error, cx);
    let count = recap.new.len();
    let title = cx.t_with("turnProblems.title", &Args::count(count as i64));
    let resolved = (recap.resolved > 0)
        .then(|| cx.t_with("turnProblems.resolved", &Args::count(recap.resolved as i64)));
    let lines: Vec<AnyElement> = recap
        .new
        .iter()
        .take(LISTED)
        .map(|problem| {
            let place = format!(
                "{}:{}",
                problem.path,
                problem.diagnostic.range.start.line + 1
            );
            let message = problem.diagnostic.message.trim().replace('\n', " ");
            div()
                .flex()
                .gap(px(12.0))
                .min_w_0()
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(colors.foreground)
                        .child(place),
                )
                .child(div().min_w_0().truncate().child(message))
                .into_any_element()
        })
        .collect();
    let more = (count > LISTED)
        .then(|| cx.t_with("turnProblems.more", &Args::count((count - LISTED) as i64)));
    let first = recap.new.first().cloned();
    let root = recap.root.clone();
    let fix = recap.clone();
    Some(
        div()
            .px(px(16.0))
            .pb(px(16.0))
            .child(
                div()
                    .debug_selector(|| "turn-problems".into())
                    .w_full()
                    .max_w(px(672.0))
                    .mx_auto()
                    .px(px(14.0))
                    .py(px(12.0))
                    .rounded(px(12.0))
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.card)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(12.5))
                            .child(div().size(px(8.0)).flex_shrink_0().rounded_full().bg(error))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(colors.foreground)
                                    .child(title),
                            )
                            .children(resolved.map(|resolved| {
                                div().text_color(colors.muted_foreground).child(resolved)
                            }))
                            .child(div().flex_1())
                            .child(
                                div().debug_selector(|| "turn-problems-show".into()).child(
                                    Button::new("turn-problems-show")
                                        .variant(ButtonVariant::Outline)
                                        .size(ButtonSize::Sm)
                                        .child(cx.t("turnProblems.show"))
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            let Some(first) = first.as_ref() else {
                                                return;
                                            };
                                            cx.emit(ConversationEvent::ShowProblems {
                                                root: root.clone(),
                                                path: first.path.clone(),
                                                line: first.diagnostic.range.start.line + 1,
                                            })
                                        })),
                                ),
                            )
                            .child(
                                div().debug_selector(|| "turn-problems-fix".into()).child(
                                    Button::new("turn-problems-fix")
                                        .size(ButtonSize::Sm)
                                        .child(Icon::new("sparkles").size(12.0).stroke(1.8))
                                        .child(cx.t("turnProblems.fix"))
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.ask_to_fix(&fix, window, cx)
                                        })),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(8.0))
                            .ml(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .font_family(mono)
                            .text_size(px(12.0))
                            .text_color(colors.muted_foreground)
                            .children(lines)
                            .children(more.map(|more| div().child(more))),
                    ),
            )
            .into_any_element(),
    )
}
