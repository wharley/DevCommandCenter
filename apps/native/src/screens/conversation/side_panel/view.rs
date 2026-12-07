//! The "À parte" panel as the approved mockup draws it: a header that says
//! it only reads, one tab per question with its state's dot, the open
//! question's exchanges, and the field at the foot.

use dcc_core::domain::team_room_live::{LiveTurn, StoppedTurn};
use gpui::{
    AnyElement, ClipboardItem, Context, Focusable, FontWeight, Hsla, IntoElement, SharedString,
    Window, div, prelude::*, px,
};

use super::{BringSideAnswer, CONTEXT, NextSideQuestion, SidePanel};
use crate::data::side_questions::{self, Exchange, SideQuestion};
use crate::i18n::{Args, Translate};
use crate::markdown::{MarkdownStyle, render_markdown};
use crate::theme::ActiveTheme;
use crate::ui::{
    Button, ButtonSize, ButtonVariant, Icon, Tooltip, command_key, shortcut_keys, spinner,
};

/// The panel's width beside the conversation (`w-[392px]`).
pub(crate) const PANEL_WIDTH: f32 = 392.0;
/// The tabs' widest title before it ellipsizes.
const TAB_MAX: f32 = 170.0;
/// Lines of a quoted passage shown above the field.
const QUOTE_LINES: usize = 3;

impl Render for SidePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        div()
            .id("side-panel")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|panel, _: &NextSideQuestion, window, cx| panel.next_tab(window, cx)),
            )
            .on_action(cx.listener(|panel, _: &BringSideAnswer, _, cx| panel.bring_current(cx)))
            .flex()
            .flex_col()
            .w(px(PANEL_WIDTH))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .border_l_1()
            .border_color(colors.border)
            .bg(colors.sidebar)
            .child(self.header(cx))
            .child(self.tabs(cx))
            .child(self.body(window, cx))
            .child(self.field(cx))
    }
}

impl SidePanel {
    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let close = Button::new("side-panel-close")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconXs)
            .muted()
            .on_click(cx.listener(|panel, _, window, cx| panel.close(window, cx)))
            .child(Icon::new("x").size(14.0));
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(44.0))
            .flex_shrink_0()
            .pl(px(14.0))
            .pr(px(10.0))
            .border_b_1()
            .border_color(colors.border)
            .child(
                Icon::new("message-circle")
                    .size(14.0)
                    .color(colors.accent_calm),
            )
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.foreground)
                    .child(cx.t("sideQuestion.title")),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(colors.muted_foreground)
                    .truncate()
                    .child(cx.t("sideQuestion.subtitle")),
            )
            .child(div().flex_1())
            .child(Tooltip::text(
                "side-panel-close-tip",
                close,
                cx.t("sideQuestion.close"),
            ))
            .into_any_element()
    }

    fn tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let tabs: Vec<AnyElement> = self
            .list
            .iter()
            .enumerate()
            .map(|(index, question)| {
                let selected = self.selected.as_deref() == Some(question.session_id.as_str());
                self.tab(index, question, selected, cx)
            })
            .collect();
        let new = Button::new("side-panel-new")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconSm)
            .muted()
            .current(self.selected.is_none() && !self.list.is_empty())
            .on_click(cx.listener(|panel, _, window, cx| panel.select(None, window, cx)))
            .child(Icon::new("plus").size(14.0));
        div()
            .id("side-panel-tabs")
            .flex()
            .items_center()
            .gap(px(4.0))
            .flex_shrink_0()
            .px(px(10.0))
            .py(px(8.0))
            .overflow_x_scroll()
            .border_b_1()
            .border_color(colors.border)
            .children(tabs)
            .child(Tooltip::text(
                "side-panel-new-tip",
                new,
                cx.t("sideQuestion.new"),
            ))
            .into_any_element()
    }

    fn tab(
        &self,
        index: usize,
        question: &SideQuestion,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let (dot, ring) = if question.answering() {
            (colors.info, true)
        } else if question.failed() {
            (colors.destructive, false)
        } else {
            (colors.success, false)
        };
        let id = question.session_id.clone();
        let close_id = id.clone();
        let group: SharedString = format!("side-tab-{index}").into();
        let title = if question.title.is_empty() {
            // Its first turn has not started yet: what was sent names it.
            match self.sending.as_deref().filter(|_| selected) {
                Some(sent) => side_questions::title_of(sent).into(),
                None => cx.t("sideQuestion.untitled"),
            }
        } else {
            question.title.clone().into()
        };
        div()
            .id(("side-tab", index))
            .group(group.clone())
            .relative()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(6.0))
            .h(px(28.0))
            .max_w(px(TAB_MAX))
            .pl(px(10.0))
            .pr(px(22.0))
            .rounded(px(7.0))
            .border_1()
            .text_size(px(12.0))
            .cursor_pointer()
            .when(selected, |tab| {
                tab.border_color(colors.border)
                    .bg(colors.background)
                    .text_color(colors.foreground)
            })
            .when(!selected, |tab| {
                tab.border_color(gpui::transparent_black())
                    .text_color(colors.muted_foreground)
                    .hover(|style| style.bg(colors.muted))
            })
            .on_click(
                cx.listener(move |panel, _, window, cx| panel.select(Some(id.clone()), window, cx)),
            )
            .child(status_dot(dot, ring))
            .child(div().min_w_0().truncate().child(title))
            .child(
                div()
                    .id(("side-tab-close", index))
                    .absolute()
                    .right(px(4.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(16.0))
                    .rounded(px(4.0))
                    .opacity(0.0)
                    .group_hover(group, |style| style.opacity(1.0))
                    .text_color(colors.muted_foreground)
                    .hover(|style| style.bg(colors.muted))
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        cx.stop_propagation();
                        panel.close_tab(close_id.clone(), window, cx)
                    }))
                    .child(Icon::new("x").size(11.0)),
            )
            .into_any_element()
    }

    fn body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut column: Vec<AnyElement> = Vec::new();
        match self.current() {
            Some(question) => {
                column.push(self.read_note(question, cx));
                let last = question.exchanges.len().saturating_sub(1);
                for (index, exchange) in question.exchanges.iter().enumerate() {
                    column.push(self.exchange(exchange, index == last, window, cx));
                }
                if let Some(turn) = question.now.live() {
                    column.extend(self.live(question, turn, window, cx));
                } else if let Some(stopped) = question.now.stopped() {
                    column.push(self.stopped(question, stopped, cx));
                }
                if let Some(sent) = &self.sending
                    && !question.exchanges.iter().any(|e| e.question == sent.trim())
                {
                    column.push(self.question_bubble("side-sending", sent, window, cx));
                    column.push(working_line(cx.t("sideQuestion.opening"), cx));
                }
            }
            None if self.sending.is_some() || (self.selected.is_some() && self.busy) => {
                let sent = self.sending.clone().unwrap_or_default();
                column.push(self.question_bubble("side-sending", &sent, window, cx));
                column.push(working_line(cx.t("sideQuestion.opening"), cx));
            }
            None if self.selected.is_some() || self.loading => {
                column.push(working_line(cx.t("sideQuestion.loading"), cx));
            }
            None => column.push(empty_state(cx)),
        }
        div()
            .id("side-panel-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(12.0))
            .px(px(16.0))
            .py(px(14.0))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(column)
            .into_any_element()
    }

    /// "Leu a conversa até 14:32 · mesma conta e modelo"
    fn read_note(&self, question: &SideQuestion, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let time = chrono::DateTime::parse_from_rfc3339(&question.created_at)
            .map(|at| at.with_timezone(&chrono::Local).format("%H:%M").to_string())
            .unwrap_or_default();
        div()
            .text_size(px(11.5))
            .text_color(colors.muted_foreground)
            .child(cx.t_with(
                "sideQuestion.readUntil",
                &Args::default().with("time", time),
            ))
            .into_any_element()
    }

    fn question_bubble(
        &self,
        id: &str,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let blocks = self.markdown(&format!("{id}-q"), text);
        div()
            .flex()
            .justify_end()
            .child(
                div()
                    .max_w(px(300.0))
                    .min_w_0()
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(12.0))
                    .bg(colors.muted)
                    .text_color(colors.foreground)
                    .child(render_markdown(
                        &blocks,
                        compact(),
                        &format!("{id}-q"),
                        window,
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn exchange(
        &self,
        exchange: &Exchange,
        last: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let mut column = vec![self.question_bubble(&exchange.id, &exchange.question, window, cx)];
        if !exchange.answer.is_empty() {
            let blocks = self.markdown(&format!("{}-a", exchange.id), &exchange.answer);
            column.push(
                div()
                    .min_w_0()
                    .text_color(colors.conversation_body_foreground)
                    .child(render_markdown(
                        &blocks,
                        compact(),
                        &format!("{}-a", exchange.id),
                        window,
                        cx,
                    ))
                    .into_any_element(),
            );
            if last {
                column.push(self.answer_actions(exchange, cx));
            }
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .children(column)
            .into_any_element()
    }

    fn answer_actions(&self, exchange: &Exchange, cx: &mut Context<Self>) -> AnyElement {
        let answer = exchange.answer.clone();
        let copied = exchange.answer.clone();
        let bring = Button::new(SharedString::from(format!("side-bring-{}", exchange.id)))
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .on_click(cx.listener(move |panel, _, _, cx| panel.bring(answer.clone(), cx)))
            .child(Icon::new("reply").size(13.0))
            .child(cx.t("sideQuestion.bring"));
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(shortcut_tip(
                SharedString::from(format!("side-bring-tip-{}", exchange.id)),
                bring,
                "sideQuestion.bring",
                &[super::host::CMD, "Enter"],
            ))
            .child(
                Button::new(SharedString::from(format!("side-copy-{}", exchange.id)))
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .muted()
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                    })
                    .child(cx.t("sideQuestion.copy")),
            )
            .into_any_element()
    }

    /// The answer coming in: what it does now, the text so far, "Parar".
    fn live(
        &self,
        question: &SideQuestion,
        turn: &LiveTurn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let colors = cx.theme().colors.clone();
        let mut rows = Vec::new();
        if !turn.text.trim().is_empty() {
            let id = format!("{}-live", turn.turn_id);
            let blocks = self.markdown(&id, &turn.text);
            rows.push(
                div()
                    .min_w_0()
                    .text_color(colors.conversation_body_foreground)
                    .child(render_markdown(&blocks, compact(), &id, window, cx))
                    .into_any_element(),
            );
        }
        let label = match turn.running_step() {
            Some(step) => crate::screens::agent_page::step_text(step, cx),
            None if !turn.text.trim().is_empty() => cx.t("agents.room.live.writing"),
            None => cx.t("agents.room.live.thinking"),
        };
        let side = question.session_id.clone();
        rows.push(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(working_line(label, cx))
                .child(div().flex_1())
                .child(
                    Button::new("side-stop")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .muted()
                        .on_click(cx.listener(move |panel, _, _, cx| panel.stop(side.clone(), cx)))
                        .child(Icon::new("square").size(11.0))
                        .child(cx.t("sideQuestion.stop")),
                )
                .into_any_element(),
        );
        rows
    }

    /// "Não deu para perguntar" with the reason and "Tentar de novo".
    fn stopped(
        &self,
        question: &SideQuestion,
        stopped: &StoppedTurn,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let retry =
            stopped.retry.clone().map(|prompt| {
                let side = question.session_id.clone();
                Button::new("side-retry")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .disabled(self.busy)
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        panel.retry(side.clone(), prompt.clone(), cx)
                    }))
                    .child(cx.t("sideQuestion.retry"))
            });
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(12.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(colors.destructive.opacity(0.35))
            .bg(colors.destructive.opacity(0.06))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.foreground)
                    .child(cx.t("sideQuestion.failed")),
            )
            .children(
                stopped
                    .reason
                    .clone()
                    .filter(|r| !r.trim().is_empty())
                    .map(|reason| {
                        div()
                            .text_size(px(12.0))
                            .text_color(colors.muted_foreground)
                            .child(reason)
                    }),
            )
            .children(retry.map(|button| div().flex().child(button)))
            .into_any_element()
    }

    /// The field at the foot, the quoted passage above it.
    fn field(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let input = self.input.clone();
        let hint = if self.current().is_some() {
            cx.t("sideQuestion.hintMore")
        } else {
            cx.t("sideQuestion.hint")
        };
        div()
            .flex_shrink_0()
            .px(px(12.0))
            .pt(px(10.0))
            .pb(px(14.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(12.0))
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.background)
                    .children(self.quote_card(cx))
                    .child(
                        div()
                            .id("side-panel-input")
                            .min_h(px(20.0))
                            .text_size(px(13.0))
                            .line_height(px(19.0))
                            .text_color(colors.foreground)
                            .cursor_text()
                            .on_click(move |_, window, cx| {
                                let handle = input.read(cx).focus_handle(cx);
                                window.focus(&handle, cx);
                            })
                            .child(self.input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(11.0))
                            .text_color(colors.muted_foreground)
                            .child(hint)
                            .child(shortcut_keys(&[command_key(), "Shift", "B"], cx)),
                    ),
            )
            .into_any_element()
    }

    fn quote_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let quote = self.quote.as_ref()?;
        let colors = cx.theme().colors.clone();
        let excerpt: Vec<&str> = quote
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .take(QUOTE_LINES)
            .collect();
        Some(
            div()
                .flex()
                .items_start()
                .gap(px(8.0))
                .pl(px(10.0))
                .border_l_2()
                .border_color(colors.accent_calm)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.0))
                        .line_height(px(17.0))
                        .text_color(colors.muted_foreground)
                        .line_clamp(QUOTE_LINES)
                        .child(excerpt.join(" ")),
                )
                .child(
                    div()
                        .id("side-quote-clear")
                        .flex_shrink_0()
                        .cursor_pointer()
                        .text_color(colors.muted_foreground)
                        .hover(|style| style.text_color(colors.foreground))
                        .on_click(cx.listener(|panel, _, _, cx| {
                            panel.quote = None;
                            cx.notify();
                        }))
                        .child(Icon::new("x").size(12.0)),
                )
                .into_any_element(),
        )
    }
}

/// Answers in the panel read at 13 px, like a prompt.
fn compact() -> MarkdownStyle {
    MarkdownStyle {
        paragraph_line: 1.6,
        ..MarkdownStyle::prompt()
    }
}

fn status_dot(color: Hsla, ring: bool) -> AnyElement {
    div()
        .flex_shrink_0()
        .size(px(6.0))
        .rounded_full()
        .bg(color)
        .when(ring, |dot| {
            dot.shadow(vec![gpui::BoxShadow {
                color: color.opacity(0.25),
                offset: gpui::point(px(0.0), px(0.0)),
                blur_radius: px(0.0),
                spread_radius: px(3.0),
                inset: false,
            }])
        })
        .into_any_element()
}

fn working_line(label: SharedString, cx: &mut gpui::App) -> AnyElement {
    let colors = cx.theme().colors.clone();
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .min_w_0()
        .text_size(px(12.0))
        .text_color(colors.info)
        .child(spinner("side-working", 12.0))
        .child(div().min_w_0().truncate().child(label))
        .into_any_element()
}

/// "Pergunte sem mexer na conversa": what the panel is for, before any.
fn empty_state(cx: &mut gpui::App) -> AnyElement {
    let colors = cx.theme().colors.clone();
    div()
        .flex()
        .flex_col()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .px(px(12.0))
        .text_center()
        .child(
            Icon::new("message-circle")
                .size(20.0)
                .color(colors.accent_calm),
        )
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.foreground)
                .child(cx.t("sideQuestion.emptyTitle")),
        )
        .child(
            div()
                .text_size(px(12.0))
                .line_height(px(18.0))
                .text_color(colors.muted_foreground)
                .child(cx.t("sideQuestion.emptyBody")),
        )
        .into_any_element()
}

/// A tooltip that names the action and shows its keys as caps, like the
/// sidebar's buttons.
pub(crate) fn shortcut_tip(
    id: SharedString,
    trigger: impl IntoElement,
    label_key: &'static str,
    keys: &'static [&'static str],
) -> AnyElement {
    Tooltip::new(id, trigger, move |_, cx| {
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(cx.t(label_key))
            .child(shortcut_keys(keys, cx))
            .into_any_element()
    })
    .into_any_element()
}
