//! The end of a floating thread: the permissions the agent waits on, each
//! with its answer right there, or what the settled turn changed.

use dcc_core::domain::timeline::activity::DiffStats;
use dcc_core::domain::timeline::{Annotation, pending_permission_requests};
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::super::ConversationView;
use super::super::approval_reason::short_tool;
use super::super::requests::Sending;
use super::{facts, rows};
use crate::data::conversation::Conversation;
use crate::data::conversations::is_conversation;
use crate::i18n::{Args, Translate};
use crate::theme::tailwind as tw;
use crate::theme::{ActiveTheme, Appearance};
use crate::ui::{Icon, pulse_spinner};

/// The mockup's 28px button.
fn button(id: SharedString, strong: bool, cx: &gpui::App) -> gpui::Stateful<gpui::Div> {
    let colors = cx.theme().colors.clone();
    div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.0))
        .h(px(28.0))
        .px(px(11.0))
        .rounded(px(9.0))
        .border_1()
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .cursor_pointer()
        .map(|button| {
            if strong {
                button
                    .border_color(gpui::transparent_black())
                    .bg(colors.primary)
                    .text_color(colors.primary_foreground)
                    .hover(move |style| style.bg(colors.primary.opacity(0.9)))
            } else {
                button
                    .border_color(colors.border)
                    .bg(colors.background)
                    .text_color(colors.foreground)
                    .hover(move |style| style.bg(colors.muted))
            }
        })
}

fn card() -> gpui::Div {
    div()
        .min_w_0()
        .rounded(px(12.0))
        .border_1()
        .p(px(12.0))
        .text_size(px(13.5))
        .line_height(px(20.0))
}

pub(super) fn permissions(
    view: &ConversationView,
    data: &Conversation,
    cx: &mut Context<ConversationView>,
) -> Vec<AnyElement> {
    let theme = cx.theme();
    let (colors, mono) = (theme.colors.clone(), theme.fonts.mono.clone());
    let (amber, wash) = match theme.appearance {
        Appearance::Light => (tw::AMBER_700.alpha(0.45), tw::AMBER_100.hsla()),
        Appearance::Dark => (tw::AMBER_300.alpha(0.45), tw::AMBER_500.alpha(0.16)),
    };
    let writing = view.writing(cx);
    let pending = pending_permission_requests(&data.rows);
    pending
        .iter()
        .enumerate()
        .filter_map(|(index, annotation)| {
            let Annotation::Approval {
                id,
                tool_name,
                title,
                description,
                command,
                file,
                ..
            } = annotation
            else {
                return None;
            };
            let sending = view.sending(id);
            let title = title
                .as_deref()
                .or(description.as_deref())
                .map(|title| SharedString::from(title.to_string()))
                .unwrap_or_else(|| {
                    cx.t_with(
                        "floatChat.wants",
                        &Args::default().with("tool", short_tool(tool_name).to_string()),
                    )
                });
            let (allow, deny) = (id.clone(), id.clone());
            let turning = |kind: Sending| {
                (sending == Some(kind))
                    .then(|| pulse_spinner(SharedString::from(format!("float-{id}")), 12.0))
            };
            // ⌘⏎ answers the first, and only with nothing being written.
            let key = (index == 0 && !writing).then(|| {
                div()
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(colors.primary_foreground.opacity(0.6))
                    .px(px(5.0))
                    .font_family(".SystemUIFont")
                    .text_size(px(11.5))
                    .line_height(px(16.0))
                    .opacity(0.6)
                    .child("⌘⏎")
            });
            Some(
                card()
                    .debug_selector(|| "float-permission".into())
                    .border_color(amber)
                    .bg(wash)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .children(command.as_ref().or(file.as_ref()).map(|what| {
                        div()
                            .id(SharedString::from(format!("float-{id}-what")))
                            .max_h(px(120.0))
                            .overflow_y_scroll()
                            .mt(px(8.0))
                            .rounded(px(8.0))
                            .bg(colors.background)
                            .px(px(10.0))
                            .py(px(7.0))
                            .font_family(mono.clone())
                            .text_size(px(12.0))
                            .line_height(px(18.0))
                            .child(SharedString::from(what.clone()))
                    }))
                    .child(
                        div()
                            .mt(px(10.0))
                            .flex()
                            .gap(px(8.0))
                            .when(sending.is_some(), |row| row.opacity(0.6))
                            .child(
                                button(format!("float-{id}-allow").into(), true, cx)
                                    .debug_selector(|| "float-allow".into())
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.respond_permission(allow.clone(), true, cx)
                                    }))
                                    .children(turning(Sending::Allow))
                                    .child(cx.t("floatChat.allow"))
                                    .children(key),
                            )
                            .child(
                                button(format!("float-{id}-deny").into(), false, cx)
                                    .debug_selector(|| "float-deny".into())
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.respond_permission(deny.clone(), false, cx)
                                    }))
                                    .children(turning(Sending::Deny))
                                    .child(cx.t("floatChat.deny")),
                            ),
                    )
                    .into_any_element(),
            )
        })
        .collect()
}

/// "2 arquivos +7 −6 · Ver mudanças ↗".
pub(super) fn changes(
    data: &Conversation,
    cx: &mut Context<ConversationView>,
) -> Option<AnyElement> {
    let changes = facts::changes(data)?;
    let edge = cx.theme().colors.border;
    Some(
        card()
            .debug_selector(|| "float-changes".into())
            .border_color(edge)
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_nowrap()
                    .child(cx.t_with("floatChat.files", &Args::count(changes.files as i64))),
            )
            .child(rows::stats(
                DiffStats {
                    additions: changes.additions,
                    deletions: changes.deletions,
                },
                cx,
            ))
            .child(div().flex_1())
            .child(
                button("float-see-changes".into(), false, cx)
                    .debug_selector(|| "float-see-changes".into())
                    .on_click(cx.listener(|view, _, _, cx| view.see_changes(cx)))
                    .child(cx.t(if is_conversation(data.project_id.as_deref()) {
                        "floatChat.seeFiles"
                    } else {
                        "floatChat.seeChanges"
                    }))
                    .child(Icon::new("arrow-up-right").size(12.0)),
            )
            .into_any_element(),
    )
}
