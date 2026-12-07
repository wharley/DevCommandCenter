//! The reply's diagram card: the code block's frame and header, with
//! "Diagrama | Código", "Abrir no palco" and "Copiar". While the reply is
//! still streaming it stays code ("Desenha quando a resposta terminar"); a
//! source that does not draw stays code too, its bad line marked and one
//! line saying why, never an empty frame.

use gpui::{AnyElement, App, Entity, ObjectFit, SharedString, Window, div, img, prelude::*, px};

use super::{DiagramOpener, Drawn, Failure};
use crate::i18n::{Args, Translate};
use crate::markdown::MarkdownStyle;
use crate::markdown::render::{CODE_GROUP, copy_action};
use crate::theme::ActiveTheme;

/// A tall diagram shrinks toward this height in the reply, but never below
/// `MIN_FIT` of its size: its labels stay readable, the stage shows it whole.
const MAX_HEIGHT: f32 = 640.0;
const MIN_FIT: f32 = 0.85;

pub(in crate::markdown) fn mermaid_block(
    code: &str,
    style: MarkdownStyle,
    path: &str,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let outcome = (!style.streaming)
        .then(|| super::drawing(code, cx))
        .flatten();
    let show_code = window.use_keyed_state(
        SharedString::from(format!("{path}-mermaid-code")),
        cx,
        |_, _| false,
    );
    let theme = cx.theme();
    let colors = theme.colors.clone();
    let mono = theme.fonts.mono.clone();
    let radius = theme.radius;
    let copy = copy_action(code, path, window, cx);
    let drawn = match &outcome {
        Some(Ok(drawn)) => Some(drawn.clone()),
        _ => None,
    };
    let code_shown = *show_code.read(cx) || drawn.is_none();

    let mut actions = div().flex().items_center().gap(px(4.0));
    if style.streaming {
        actions = actions.child(
            div()
                .debug_selector(|| "mermaid-later".into())
                .mr(px(4.0))
                .text_size(px(11.0))
                .text_color(colors.muted_foreground.opacity(0.8))
                .child(cx.t("mermaid.later")),
        );
    }
    if drawn.is_some() {
        actions = actions
            .child(view_switch(
                SharedString::from(format!("{path}-mermaid-switch")),
                code_shown,
                {
                    let show_code = show_code.clone();
                    move |code, cx| set(&show_code, code, cx)
                },
                cx,
            ))
            .child(open_action(code, path, cx));
    }
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .h(px(32.0))
        .pl(px(12.0))
        .pr(px(6.0))
        .border_b_1()
        .border_color(colors.border.opacity(0.5))
        .child(
            div()
                .font_family(mono.clone())
                .text_size(px(11.0))
                .line_height(px(11.0))
                .text_color(colors.muted_foreground.opacity(0.7))
                .child("mermaid"),
        )
        .child(actions.child(copy));

    let failure = match &outcome {
        Some(Err(failure)) => Some(failure.clone()),
        _ => None,
    };
    let body = match (&drawn, code_shown) {
        (Some(drawn), false) => picture(drawn, path),
        _ => code_lines(code, failure.as_ref(), path, cx),
    };
    let footer = failure.map(|failure| {
        let (text, color) = match failure {
            Failure::TooLarge => (cx.t("mermaid.tooLarge"), colors.muted_foreground),
            Failure::Syntax { line, detail } => {
                let detail = detail.lines().next().unwrap_or_default().to_string();
                let text = match line {
                    Some(line) => cx.t_with(
                        "mermaid.failedAt",
                        &Args::default()
                            .with("line", line.to_string())
                            .with("detail", detail),
                    ),
                    None => cx.t_with("mermaid.failed", &Args::default().with("detail", detail)),
                };
                (text, colors.destructive)
            }
        };
        div()
            .debug_selector(|| "mermaid-failure".into())
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(12.0))
            .py(px(8.0))
            .border_t_1()
            .border_color(colors.border.opacity(0.5))
            .text_size(px(12.0))
            .line_height(px(16.0))
            .text_color(color)
            .child(crate::ui::Icon::new("circle-alert").size(13.0))
            .child(div().min_w_0().child(text))
    });

    div()
        .debug_selector(|| "mermaid-block".into())
        .group(CODE_GROUP)
        .relative()
        .my(px(12.0))
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded(radius.lg)
        .border_1()
        .border_color(colors.border.opacity(0.6))
        .bg(colors.background)
        .child(header)
        .child(body)
        .children(footer)
        .into_any_element()
}

fn set(show_code: &Entity<bool>, code: bool, cx: &mut App) {
    show_code.update(cx, |shown, cx| {
        *shown = code;
        cx.notify();
    });
}

/// The diagram at its own size, no taller than `MAX_HEIGHT`, centered.
fn picture(drawn: &Drawn, path: &str) -> AnyElement {
    let (width, height) = drawn.size;
    let fit = (MAX_HEIGHT / height).clamp(MIN_FIT, 1.0);
    div()
        .id(SharedString::from(format!("{path}-mermaid-picture")))
        .debug_selector(|| "mermaid-picture".into())
        .flex()
        .justify_center()
        .px(px(12.0))
        .py(px(16.0))
        .child(
            img(drawn.image.clone())
                .w(px(width * fit))
                .h(px(height * fit))
                .max_w_full()
                .object_fit(ObjectFit::Contain),
        )
        .into_any_element()
}

/// The source as the code block shows it; the line that broke, tinted.
fn code_lines(code: &str, failure: Option<&Failure>, path: &str, cx: &App) -> AnyElement {
    let colors = &cx.theme().colors;
    let mono = cx.theme().fonts.mono.clone();
    let bad = match failure {
        Some(Failure::Syntax { line, .. }) => *line,
        _ => None,
    };
    let tint = colors.destructive.opacity(0.1);
    let lines = code.split('\n').enumerate().map(|(index, line)| {
        let marked = bad == Some(index + 1);
        div()
            .px(px(12.0))
            .min_w_full()
            .whitespace_nowrap()
            .when(marked, |row| {
                row.debug_selector(|| "mermaid-bad-line".into())
                    .bg(tint)
                    .border_l_2()
                    .border_color(colors.destructive)
                    .pl(px(10.0))
            })
            .child(SharedString::from(if line.is_empty() {
                " ".to_string()
            } else {
                line.to_string()
            }))
    });
    div()
        .id(SharedString::from(format!("{path}-code")))
        .debug_selector(|| "mermaid-code".into())
        .overflow_x_scroll()
        .py(px(10.0))
        .font_family(mono)
        .text_size(px(12.5))
        .line_height(gpui::relative(1.6))
        .text_color(colors.foreground)
        .child(div().flex().flex_col().min_w_full().children(lines))
        .into_any_element()
}

/// "Abrir no palco": the shell puts the diagram on the stage.
fn open_action(code: &str, path: &str, cx: &App) -> AnyElement {
    let colors = &cx.theme().colors;
    let (muted, foreground, hover) = (
        colors.muted_foreground.opacity(0.7),
        colors.foreground,
        colors.accent.opacity(0.7),
    );
    let code = code.to_string();
    let button = div()
        .id(SharedString::from(format!("{path}-mermaid-open")))
        .debug_selector(|| "mermaid-open".into())
        .flex()
        .items_center()
        .justify_center()
        .size(px(24.0))
        .rounded(px(6.0))
        .cursor_pointer()
        .text_color(muted)
        .hover(move |style| style.bg(hover).text_color(foreground))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if let Some(opener) = cx.try_global::<DiagramOpener>() {
                let open = opener.0.clone();
                open(code.clone(), window, cx);
            }
        })
        .child(crate::ui::Icon::new("maximize-2").size(14.0));
    crate::ui::Tooltip::text(
        SharedString::from(format!("{path}-mermaid-open-tip")),
        button,
        cx.t("mermaid.open"),
    )
    .into_any_element()
}

/// The small "Diagrama | Código" pill (also on the stage). `on_pick` gets
/// whether the code was picked.
pub(crate) fn view_switch(
    id: SharedString,
    code: bool,
    on_pick: impl Fn(bool, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let colors = &cx.theme().colors;
    let on_pick = std::rc::Rc::new(on_pick);
    let option = |label: SharedString, picks_code: bool| {
        let active = code == picks_code;
        let on_pick = on_pick.clone();
        let hover = colors.foreground;
        div()
            .id(SharedString::from(format!("{id}-{picks_code}")))
            .debug_selector(move || {
                if picks_code {
                    "mermaid-switch-code".into()
                } else {
                    "mermaid-switch-diagram".into()
                }
            })
            .px(px(8.0))
            .h(px(20.0))
            .flex()
            .items_center()
            .rounded(px(5.0))
            .text_size(px(11.0))
            .line_height(px(11.0))
            .cursor_pointer()
            .when(active, |option| {
                option
                    .bg(colors.background)
                    .text_color(colors.foreground)
                    .shadow_xs()
            })
            .when(!active, |option| {
                option
                    .text_color(colors.muted_foreground)
                    .hover(move |style| style.text_color(hover))
            })
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                on_pick(picks_code, cx);
            })
            .child(label)
    };
    div()
        .flex()
        .items_center()
        .gap(px(2.0))
        .p(px(2.0))
        .rounded(px(7.0))
        .bg(colors.muted)
        .child(option(cx.t("mermaid.diagram"), false))
        .child(option(cx.t("mermaid.code"), true))
        .into_any_element()
}
