//! The conversation's families (the approved mockup's section 2, drawn to
//! Synara's measures: the card as wide as a bubble): besides
//! what is said, a system line — "→ Frontend está nisso · vendeagora-app",
//! the only red one a failure — and the work card: the agent's face, the
//! task, a chip for where it stands, a body and a foot with the task's
//! place and its buttons. Every row of the conversation is one of these,
//! a message or a question.

use gpui::{AnyElement, App, Div, FontWeight, Hsla, SharedString, div, prelude::*, px, relative};

use crate::agent::AgentAvatarView;
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use dcc_core::domain::agent::AgentAvatar;

/// Where a work card stands, as its chip says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    Run,
    Ok,
    Bad,
}

impl Tone {
    pub(crate) fn color(self, cx: &App) -> Hsla {
        let colors = &cx.theme().colors;
        match self {
            Tone::Run => colors.info,
            Tone::Ok => tw::EMERALD_600.hsla(),
            Tone::Bad => colors.destructive,
        }
    }
}

/// A system line: who did what, on one quiet centered line.
pub(crate) struct Sys {
    pub id: SharedString,
    pub face: Option<AgentAvatar>,
    pub name: SharedString,
    pub text: SharedString,
    pub bad: bool,
    pub action: Option<AnyElement>,
}

pub(crate) fn sys_line(sys: Sys, cx: &App) -> AnyElement {
    let colors = &cx.theme().colors;
    let (muted, strong) = if sys.bad {
        (colors.destructive, colors.destructive)
    } else {
        (colors.muted_foreground, colors.foreground)
    };
    let id = sys.id.clone();
    div()
        .debug_selector(move || id.to_string())
        .w_full()
        .flex()
        .justify_center()
        .child(
            div()
                .max_w(px(620.0))
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(6.0))
                .h(px(26.0))
                .px(px(10.0))
                .text_size(px(12.0))
                .text_color(muted)
                .child("→")
                .children(sys.face.map(|face| {
                    AgentAvatarView::new(
                        SharedString::from(format!("{}-face", sys.id)),
                        &face,
                        None,
                        18.0,
                    )
                }))
                .when(!sys.name.is_empty(), |line| {
                    line.child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(strong)
                            .child(sys.name),
                    )
                })
                .child(div().min_w_0().truncate().child(sys.text))
                .children(sys.action),
        )
        .into_any_element()
}

/// The chip on a work card's head ("trabalhando", "pronto").
pub(crate) fn chip(text: SharedString, tone: Tone, cx: &App) -> AnyElement {
    let color = tone.color(cx);
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(6.0))
        .h(px(24.0))
        .px(px(10.0))
        .rounded_full()
        .bg(color.opacity(0.12))
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .child(div().size(px(6.0)).rounded_full().bg(color))
        .child(text)
        .into_any_element()
}

/// "Tarefa · vendeagora-app", or "Tarefa" when the project is not known.
pub(crate) fn place_text(project: &str, cx: &App) -> SharedString {
    use crate::i18n::{Args, Translate};
    if project.is_empty() {
        cx.t("agents.room.task.placeNone")
    } else {
        cx.t_with(
            "agents.room.task.place",
            &Args::default().with("project", project.to_string()),
        )
    }
}

/// A work card's parts.
pub(crate) struct Work {
    pub id: SharedString,
    pub face: AnyElement,
    pub title: SharedString,
    /// Under the title: where the task is, on a machine.
    pub sub: Option<AnyElement>,
    pub chip: Option<AnyElement>,
    pub body: Vec<AnyElement>,
    /// "Tarefa · vendeagora-app".
    pub place: SharedString,
    pub actions: Vec<AnyElement>,
    /// The head opens what the card is about, when it opens something.
    pub open: Option<OpenHead>,
}

/// The head's click: its test name, and what it does.
pub(crate) type OpenHead = (
    SharedString,
    Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut App) + 'static>,
);

/// The card, for the caller to make clickable when it opens something.
pub(crate) fn work_card(work: Work, cx: &App) -> gpui::Stateful<Div> {
    let colors = &cx.theme().colors;
    let id = work.id.clone();
    let id_head = work.id.clone();
    div()
        .id(work.id)
        .debug_selector(move || id.to_string())
        .w_full()
        .max_w(relative(super::room_view::BUBBLE_WIDTH))
        .flex()
        .flex_col()
        .rounded(px(16.0))
        .border_1()
        .border_color(colors.foreground.opacity(0.09))
        .bg(colors.card)
        .overflow_hidden()
        .child(
            div()
                .id(SharedString::from(format!("{id_head}-head")))
                .flex()
                .items_center()
                .gap(px(9.0))
                .px(px(14.0))
                .pt(px(12.0))
                .when_some(work.open, |head, (name, open)| {
                    head.debug_selector(move || name.to_string())
                        .cursor_pointer()
                        .on_click(open)
                })
                .child(work.face)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(colors.foreground)
                                .child(work.title),
                        )
                        .children(work.sub),
                )
                .children(work.chip),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .px(px(14.0))
                .pt(px(8.0))
                .pb(px(12.0))
                .text_size(px(12.5))
                .text_color(colors.foreground)
                .children(work.body),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(14.0))
                .py(px(8.0))
                .border_t_1()
                .border_color(colors.foreground.opacity(0.09))
                .text_size(px(11.5))
                .text_color(colors.muted_foreground)
                .child(div().flex_1().min_w_0().truncate().child(work.place))
                .children(work.actions),
        )
}
