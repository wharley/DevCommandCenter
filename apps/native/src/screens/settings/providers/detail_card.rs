//! The pieces Provedores draws the same for this Mac and for a machine
//! (`docs/mockups/provedores-preparar-maquina.html`, screen 1, local): a
//! row of the list (`.prow`), the detail's head (`.dhead`), its cards
//! (`.sec`), two cards side by side (`.grid2`), the models as chips and an
//! account's row (`.acct`). Only where the data comes from differs.

use gpui::{AnyElement, FontWeight, Hsla, SharedString, div, prelude::*, px};

use crate::data::machine_providers::Line;
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::{Icon, spinner};

/// `.s`: the dot (or spinner) and the line under the agent's name.
pub(in crate::screens::settings) fn status_line(
    line: &Line,
    spinner_id: &str,
    cx: &gpui::App,
) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.colors.muted_foreground;
    let dot = |color: Hsla| {
        div()
            .flex_none()
            .size(px(7.0))
            .rounded_full()
            .bg(color)
            .into_any_element()
    };
    let (mark, color) = match line {
        Line::Ready(_) => (dot(StateTone::Done.text(theme)), muted),
        Line::Attention(_) => {
            let tone = StateTone::NeedsYou.text(theme);
            (dot(tone), tone)
        }
        Line::Running(_) => (
            spinner(SharedString::from(spinner_id.to_string()), 11.0).into_any_element(),
            StateTone::Waiting.text(theme),
        ),
        Line::Off(_) => (
            div()
                .flex_none()
                .size(px(7.0))
                .rounded_full()
                .border_1()
                .border_color(muted)
                .into_any_element(),
            muted,
        ),
    };
    div()
        .flex()
        .items_center()
        .gap(px(5.0))
        .text_size(px(11.0))
        .text_color(color)
        .child(mark)
        .child(div().truncate().child(line.text().to_string()))
        .into_any_element()
}

/// `.prow`: the agent's mark in its box, its name and its line.
pub(in crate::screens::settings) fn list_row(
    selector: String,
    mark: AnyElement,
    name: String,
    status: AnyElement,
    chosen: bool,
    cx: &gpui::App,
) -> gpui::Stateful<gpui::Div> {
    let colors = &cx.theme().colors;
    let hover = colors.accent.opacity(0.6);
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(8.0))
        .py(px(7.0))
        .rounded(px(9.0))
        .cursor_pointer()
        .map(|row| {
            if chosen {
                row.bg(colors.accent)
            } else {
                row.hover(move |row| row.bg(hover))
            }
        })
        .child(mark)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(name),
                )
                .child(status),
        )
}

/// `.grp`: the small capitals over a part of the list.
pub(in crate::screens::settings) fn list_group(text: &str, cx: &gpui::App) -> AnyElement {
    div()
        .mx(px(8.0))
        .mt(px(6.0))
        .mb(px(4.0))
        .text_size(px(10.0))
        .text_color(cx.theme().colors.muted_foreground)
        .child(text.to_uppercase())
        .into_any_element()
}

/// `.sep`
pub(in crate::screens::settings) fn list_separator(cx: &gpui::App) -> AnyElement {
    div()
        .h(px(1.0))
        .mx(px(6.0))
        .my(px(8.0))
        .bg(cx.theme().colors.border)
        .into_any_element()
}

/// `.where`: "na VPS Hostinger" or "neste Mac" beside the title.
pub(in crate::screens::settings) fn where_pill(
    icon: &'static str,
    text: String,
    cx: &gpui::App,
) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .debug_selector(|| "provider-where".into())
        .flex_none()
        .flex()
        .items_center()
        .gap(px(5.0))
        .h(px(22.0))
        .px(px(8.0))
        .rounded(px(11.0))
        .border_1()
        .border_color(colors.border)
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(colors.foreground)
        .child(Icon::new(icon).size(12.0).color(colors.foreground))
        .child(text)
        .into_any_element()
}

/// `.dhead`: the 40px mark, the title with where it is, the line under it
/// (the version, or what is wrong) and, at the right, its actions.
pub(in crate::screens::settings) fn detail_head(
    mark: AnyElement,
    title: String,
    place: AnyElement,
    under: Vec<AnyElement>,
    trailing: Vec<AnyElement>,
    cx: &gpui::App,
) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(mark)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(colors.foreground)
                                .child(title),
                        )
                        .child(place),
                )
                .children(under),
        )
        .children(trailing)
        .into_any_element()
}

/// The muted 12px line under the title.
pub(in crate::screens::settings) fn head_note(text: String, cx: &gpui::App) -> AnyElement {
    div()
        .mt(px(2.0))
        .text_size(px(12.0))
        .line_height(px(18.0))
        .text_color(cx.theme().colors.muted_foreground)
        .child(text)
        .into_any_element()
}

/// `.sec`: a card with its title, the hint beside it, and what it holds.
pub(in crate::screens::settings) fn card(
    title: SharedString,
    hint: Option<SharedString>,
    body: AnyElement,
    cx: &gpui::App,
) -> AnyElement {
    let colors = &cx.theme().colors;
    // Full height beside another card (`.grid2` rows are even).
    div()
        .min_w_0()
        .h_full()
        .rounded(px(12.0))
        .border_1()
        .border_color(colors.border)
        .bg(colors.card)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap_x(px(8.0))
                .px(px(14.0))
                .pt(px(11.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(title),
                )
                .children(hint.map(|hint| {
                    div()
                        .text_size(px(11.5))
                        .text_color(colors.muted_foreground)
                        .child(hint)
                })),
        )
        .child(div().px(px(14.0)).pt(px(10.0)).pb(px(12.0)).child(body))
        .into_any_element()
}

/// `.grid2`: two cards side by side; one alone takes the row.
pub(in crate::screens::settings) fn pair(cards: Vec<AnyElement>) -> Option<AnyElement> {
    if cards.is_empty() {
        return None;
    }
    Some(
        div()
            .flex()
            .gap(px(12.0))
            .children(
                cards
                    .into_iter()
                    .map(|card| div().flex_1().min_w_0().child(card)),
            )
            .into_any_element(),
    )
}

/// The chip's colors (`.chip`, `.chip.ok`, `.chip.attn`, `.chip.run`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChipTone {
    Plain,
    Ok,
    Attention,
    Running,
}

pub(crate) fn chip(
    text: String,
    tone: ChipTone,
    cx: &gpui::App,
) -> gpui::Div {
    let theme = cx.theme();
    let colors = &theme.colors;
    let (bg, fg) = match tone {
        ChipTone::Plain => (colors.muted, colors.muted_foreground),
        ChipTone::Ok => {
            let tone = StateTone::Done.text(theme);
            (tone.opacity(0.14), tone)
        }
        ChipTone::Attention => {
            let tone = StateTone::NeedsYou.text(theme);
            (tone.opacity(0.14), tone)
        }
        ChipTone::Running => {
            let tone = StateTone::Waiting.text(theme);
            (tone.opacity(0.14), tone)
        }
    };
    div()
        .flex_none()
        .flex()
        .items_center()
        .h(px(20.0))
        .px(px(7.0))
        .rounded(px(10.0))
        .bg(bg)
        .text_color(fg)
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .child(text)
}

/// `.bar`: how much of a window is used.
pub(in crate::screens::settings) fn usage_bar(
    label: String,
    percent: f64,
    cx: &gpui::App,
) -> AnyElement {
    let colors = &cx.theme().colors;
    let part = (percent / 100.0).clamp(0.0, 1.0) as f32;
    div()
        .child(
            div()
                .flex()
                .items_center()
                .text_size(px(11.5))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .child(
                    div()
                        .text_color(colors.muted_foreground)
                        .child(format!("{percent:.0}%")),
                ),
        )
        .child(
            div()
                .mt(px(4.0))
                .h(px(5.0))
                .rounded(px(3.0))
                .bg(colors.muted)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative(part))
                        .rounded(px(3.0))
                        .bg(colors.foreground.opacity(0.75)),
                ),
        )
        .into_any_element()
}

/// `.acct`: the round initials, the name, the line under it and, at the
/// right, its state or what to do.
pub(in crate::screens::settings) fn account_row(
    selector: String,
    name: String,
    line: String,
    trailing: AnyElement,
    cx: &gpui::App,
) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .debug_selector(move || selector.clone())
        .flex()
        .items_center()
        .gap(px(10.0))
        .py(px(7.0))
        .child(
            div()
                .flex_none()
                .size(px(24.0))
                .rounded_full()
                .bg(colors.muted)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(crate::data::machine_accounts::initials(&name)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(name),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.0))
                        .text_color(colors.muted_foreground)
                        .child(line),
                ),
        )
        .child(trailing)
        .into_any_element()
}

/// Rows with a hairline between them (`.acct + .acct`).
pub(in crate::screens::settings) fn hairlines(
    rows: Vec<AnyElement>,
    cx: &gpui::App,
) -> Vec<AnyElement> {
    let border = cx.theme().colors.border;
    rows.into_iter()
        .enumerate()
        .map(|(at, row)| {
            div()
                .when(at > 0, |wrap| wrap.border_t_1().border_color(border))
                .child(row)
                .into_any_element()
        })
        .collect()
}
