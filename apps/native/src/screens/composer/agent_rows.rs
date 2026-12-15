//! The team's part of the `@` list in a task's field: each agent with its
//! mascot, its name and what it does, under "Agentes" and above the files,
//! with a foot that says what a mention does and does not.

use gpui::{AnyElement, App, FontWeight, IntoElement, SharedString, div, prelude::*, px};

use crate::agent::AgentAvatarView;
use crate::data::team::{self, TeamMember};
use crate::i18n::Translate;
use crate::theme::ActiveTheme;

/// The face, the name and the line under it, in `row`.
pub(super) fn content(
    row: gpui::Stateful<gpui::Div>,
    member: Option<&TeamMember>,
    index: usize,
    cx: &App,
) -> AnyElement {
    let Some(member) = member else {
        return row.into_any_element();
    };
    let colors = &cx.theme().colors;
    row.py(px(6.0))
        .child(AgentAvatarView::new(
            SharedString::from(format!("composer-mention-face-{index}")),
            &member.avatar,
            None,
            24.0,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(member.name.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.0))
                        .line_height(px(15.0))
                        .text_color(colors.muted_foreground)
                        .child(team::what_it_does(
                            member.preset.as_deref(),
                            &member.role,
                            cx,
                        )),
                ),
        )
        .into_any_element()
}

/// A group's title ("Agentes", "Arquivos").
pub(super) fn header(title: SharedString, cx: &App) -> AnyElement {
    div()
        .px(px(8.0))
        .py(px(6.0))
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().colors.muted_foreground)
        .child(title)
        .into_any_element()
}

/// The line between the team and the files.
pub(super) fn separator(cx: &App) -> AnyElement {
    div()
        .mx(px(8.0))
        .my(px(4.0))
        .h(px(1.0))
        .bg(cx.theme().colors.border.opacity(0.6))
        .into_any_element()
}

/// "A menção abre a conversa dele…", under the list.
pub(super) fn foot(cx: &App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .border_t_1()
        .border_color(colors.border.opacity(0.6))
        .px(px(12.0))
        .py(px(8.0))
        .text_size(px(11.0))
        .line_height(px(15.0))
        .text_color(colors.muted_foreground)
        .child(cx.t("composer.agentMentions.foot"))
        .into_any_element()
}
