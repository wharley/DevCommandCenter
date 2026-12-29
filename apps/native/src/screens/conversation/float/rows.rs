//! The thread's rows in a floating conversation: the person's bubble, and a
//! turn as its steps, one line each, with the agent's words between them.

use dcc_core::domain::provider::NativeSubagentStatus;
use dcc_core::domain::timeline::activity::{
    DiffStats, ToolKind, TurnSegment, classify_tool_action, diff_stats, mcp_tool_label,
    segment_turn, tool_target,
};
use dcc_core::domain::timeline::{Annotation, TimelineMessage, ToolCall};
use gpui::{AnyElement, App, Context, SharedString, Window, div, prelude::*, px, relative};

use super::super::ConversationView;
use super::super::assistant_row::{incomplete_notice, recovery_for};
use super::super::cards::{user_input_card, waits_on_person};
use super::super::tool_row::kind_icon;
use super::super::user_row::attachment_chip;
use crate::data::conversation::Conversation;
use crate::data::prompt::{PromptPart, basename, is_image_path, prompt_parts};
use crate::i18n::{Args, Translate};
use crate::markdown::{MarkdownStyle, render_markdown};
use crate::theme::ActiveTheme;
use crate::ui::{Icon, pulse_spinner};

/// A run shows its latest steps; the ones before are a click away.
const RUN: usize = 4;

/// The person's words, on the right.
pub(super) fn bubble(content: impl IntoElement, cx: &App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .flex()
        .justify_end()
        .min_w_0()
        .child(
            div()
                .debug_selector(|| "float-prompt".into())
                .max_w(relative(0.85))
                .min_w_0()
                .overflow_hidden()
                .rounded(px(16.0))
                .rounded_br(px(5.0))
                .bg(colors.muted)
                .px(px(13.0))
                .py(px(8.0))
                .text_size(px(13.5))
                .line_height(px(20.0))
                .text_color(colors.foreground)
                .child(content),
        )
        .into_any_element()
}

pub(super) fn prompt(
    view: &ConversationView,
    message: &TimelineMessage,
    window: &mut Window,
    cx: &mut Context<ConversationView>,
) -> AnyElement {
    let team = crate::data::team::Team::members(cx);
    let mut text = String::new();
    let mut attached = Vec::new();
    for part in prompt_parts(&message.content) {
        match part {
            PromptPart::Text(words) => {
                text.push_str(&crate::data::team::link_agents(&words, &team))
            }
            PromptPart::Mention(path) => {
                text.push_str(&super::super::user_row::mention_markdown(&path))
            }
            PromptPart::Attachment(path) => attached.push(path),
        }
    }
    let text = text.trim().to_string();
    let files = (!attached.is_empty()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .when(!text.is_empty(), |files| files.mb(px(6.0)))
            .children(attached.iter().map(|path| {
                is_image_path(path)
                    .then(|| super::super::attached::here(view, path, cx))
                    .flatten()
                    .and_then(|here| super::super::image::thumbnail(&here, cx))
                    .unwrap_or_else(|| attachment_chip(path, cx))
            }))
    });
    let words = (!text.is_empty()).then(|| {
        render_markdown(
            &view.prompt_markdown(&text),
            MarkdownStyle::compact(),
            &message.id,
            window,
            cx,
        )
    });
    bubble(div().min_w_0().children(files).children(words), cx)
}

/// One muted line: a mark and what it says.
pub(super) fn line(mark: impl IntoElement, text: SharedString, cx: &App) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .min_w_0()
        .text_size(px(12.5))
        .line_height(px(20.0))
        .text_color(cx.theme().colors.muted_foreground)
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .w(px(14.0))
                .justify_center()
                .child(mark),
        )
        .child(div().min_w_0().truncate().child(text))
}

/// `+6 −2`, whichever there are.
pub(super) fn stats(stats: DiffStats, cx: &App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .flex()
        .flex_shrink_0()
        .gap(px(8.0))
        .when(stats.additions > 0, |line| {
            line.child(
                div()
                    .text_color(colors.success)
                    .child(format!("+{}", stats.additions)),
            )
        })
        .when(stats.deletions > 0, |line| {
            line.child(
                div()
                    .text_color(colors.destructive)
                    .child(format!("−{}", stats.deletions)),
            )
        })
        .into_any_element()
}

/// "Editou ResumoDoPedido.tsx +6 −2".
fn step(call: &ToolCall, live: bool, cx: &App) -> AnyElement {
    let kind = classify_tool_action(&call.action);
    let failed = call.failure.is_some();
    let running = live && call.streaming && !failed;
    let verb = cx.t(&format!(
        "conversation.toolCall.verbs.{}.{}",
        kind.key(),
        if running { "live" } else { "done" }
    ));
    let target = match kind {
        ToolKind::Plan => None,
        ToolKind::Edit | ToolKind::Read => {
            tool_target(call).map(|file| basename(&file).to_string())
        }
        ToolKind::Mcp => Some(mcp_tool_label(&call.action)),
        ToolKind::Other => Some(call.action.clone()),
        _ => tool_target(call),
    };
    let text = match target {
        Some(target) => format!("{verb} {target}").into(),
        None => verb,
    };
    let mark = if running {
        pulse_spinner(SharedString::from(format!("float-{}", call.id)), 12.0).into_any_element()
    } else if failed {
        Icon::new("circle-alert")
            .size(14.0)
            .color(cx.theme().colors.destructive)
            .into_any_element()
    } else {
        // A command that went is its result: done.
        Icon::new(if kind == ToolKind::Command {
            "circle-check"
        } else {
            kind_icon(kind)
        })
        .size(14.0)
        .into_any_element()
    };
    let changed = diff_stats(
        call.detail
            .as_ref()
            .and_then(|detail| detail.diff.as_deref()),
    );
    line(mark, text, cx)
        .debug_selector(|| "float-step".into())
        .children(changed.map(|changed| stats(changed, cx)))
        .into_any_element()
}

/// A run of steps, its older ones behind "+3 passos anteriores".
fn run(
    view: &ConversationView,
    key: String,
    work: &[&Annotation],
    live: bool,
    cx: &mut Context<ConversationView>,
) -> Vec<AnyElement> {
    let calls: Vec<&ToolCall> = work
        .iter()
        .filter_map(|annotation| match annotation {
            Annotation::ToolCall(call) => Some(call),
            _ => None,
        })
        .collect();
    let key = SharedString::from(key);
    let earlier = calls.len().saturating_sub(RUN);
    let folded = earlier > 0 && !view.is_open(&key);
    let mut lines = Vec::new();
    if folded {
        let foreground = cx.theme().colors.foreground;
        let text = cx.t_with("floatChat.earlier", &Args::count(earlier as i64));
        lines.push(
            line(Icon::new("chevron-right").size(12.0), text, cx)
                .id(key.clone())
                .debug_selector(|| "float-earlier".into())
                .cursor_pointer()
                .hover(move |line| line.text_color(foreground))
                .on_click(cx.listener(move |view, _, _, cx| view.toggle(key.clone(), cx)))
                .into_any_element(),
        );
    }
    let shown = if folded {
        &calls[earlier..]
    } else {
        &calls[..]
    };
    lines.extend(shown.iter().map(|call| step(call, live, cx)));
    lines
}

fn words(
    blocks: &[crate::markdown::Block],
    id: &str,
    streaming: bool,
    window: &mut Window,
    cx: &mut Context<ConversationView>,
) -> AnyElement {
    div()
        .min_w_0()
        .text_size(px(13.5))
        .line_height(px(20.0))
        .text_color(cx.theme().colors.foreground)
        .child(render_markdown(
            blocks,
            MarkdownStyle::compact().streaming(streaming),
            id,
            window,
            cx,
        ))
        .into_any_element()
}

/// A turn of the agent; none while it has nothing to show.
pub(super) fn turn(
    view: &ConversationView,
    data: &Conversation,
    message: &TimelineMessage,
    window: &mut Window,
    cx: &mut Context<ConversationView>,
) -> Option<AnyElement> {
    let live = message.streaming && message.status.is_none();
    let waiting = message.annotations.iter().any(waits_on_person);
    let mut parts: Vec<AnyElement> = Vec::new();
    let mut busy = false;
    let segments = segment_turn(&message.annotations);
    let last = segments.len().saturating_sub(1);
    for (index, segment) in segments.into_iter().enumerate() {
        match segment {
            TurnSegment::Prose(Annotation::Commentary {
                id,
                content,
                streaming,
                ..
            }) => {
                // Words followed by work, or by a question, are all said.
                let typing = live && *streaming && index == last && !waiting;
                busy |= typing;
                let blocks = if typing {
                    view.paced_markdown(id, content, window, cx)
                } else {
                    view.markdown(content)
                };
                parts.push(words(&blocks, id, typing, window, cx));
            }
            TurnSegment::Prose(_) => {}
            TurnSegment::Work(work) => {
                busy |= work.iter().any(|annotation| {
                    matches!(annotation, Annotation::ToolCall(call)
                        if call.streaming && call.failure.is_none())
                });
                let key = format!("float-{}-{index}", message.id);
                parts.extend(run(view, key, &work, live, cx));
            }
        }
    }
    for annotation in &message.annotations {
        match annotation {
            Annotation::NativeSubagent(agent) => {
                let running = live && agent.status == NativeSubagentStatus::Running;
                let mark = if running {
                    pulse_spinner(SharedString::from(format!("float-{}", agent.id)), 12.0)
                        .into_any_element()
                } else {
                    Icon::new("bot").size(14.0).into_any_element()
                };
                let name = agent
                    .name
                    .clone()
                    .or_else(|| agent.role.clone())
                    .map(SharedString::from)
                    .unwrap_or_else(|| cx.t("floatChat.subagent"));
                busy |= running;
                parts.push(line(mark, name, cx).into_any_element());
            }
            Annotation::UserInput {
                id,
                questions,
                answers,
                streaming: true,
                ..
            } => parts.extend(user_input_card(
                view, id, questions, answers, true, window, cx,
            )),
            _ => {}
        }
    }
    if !message.content.trim().is_empty() {
        busy = true;
        let blocks = view.reply_markdown(&message.id, &message.content, message.streaming);
        parts.push(words(&blocks, &message.id, message.streaming, window, cx));
    }
    if live && !busy && !waiting {
        parts.push(
            line(
                pulse_spinner(SharedString::from(format!("float-{}", message.id)), 12.0),
                cx.t("conversation.activity.turn.thinking"),
                cx,
            )
            .into_any_element(),
        );
    }
    parts.extend(incomplete_notice(
        message,
        recovery_for(data, message),
        true,
        cx,
    ));
    (!parts.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(12.0))
            .children(parts)
            .into_any_element()
    })
}
