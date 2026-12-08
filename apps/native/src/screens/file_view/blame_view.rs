//! The blame on screen: the caret line's note at its end, the ⌘⌥B gutter
//! (a bar darker the newer the change, who and when on a run's first
//! line), and the card for a line with its actions.

use gpui::{
    AnyElement, Context, FontWeight, Hsla, InteractiveElement, SharedString, div, prelude::*, px,
};

use super::blame::{AskAboutLine, BlameBefore, BlameEvent, FileHistory, ToggleBlame};
use super::{FileView, FileViewEvent, LINE};
use crate::data::git_graph::LaneColor;
use crate::i18n::Translate;
use crate::screens::code_column::history::lane_color;
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::Icon;

/// The gutter's width.
pub(crate) const GUTTER: f32 = 190.0;
const CARD_WIDTH: f32 = 360.0;

fn english(cx: &gpui::App) -> bool {
    matches!(
        cx.global::<crate::i18n::I18n>().locale(),
        crate::i18n::Locale::En
    )
}

fn ago(at: i64, cx: &gpui::App) -> String {
    let now = chrono::Utc::now().timestamp_millis();
    crate::data::time::relative_time(at * 1000, now, english(cx))
}

fn short(sha: &str) -> &str {
    &sha[..7.min(sha.len())]
}

impl FileView {
    /// The gutter's cell for `line`, while it is on.
    pub(crate) fn blame_gutter(&self, line: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let layer = self.blame.as_ref().filter(|layer| layer.gutter)?;
        let theme = cx.theme();
        let muted = theme.colors.muted_foreground;
        let border = theme.colors.border;
        let task = lane_color(LaneColor::Task, theme.appearance, theme.colors.accent_calm);
        let pending = StateTone::NeedsYou.text(theme);
        let at = layer.at(line);
        let (bar, label): (Option<Hsla>, Option<String>) = match at {
            None => (None, None),
            Some(None) => (
                Some(pending),
                Some(cx.t("fileView.blame.uncommittedShort").to_string()),
            ),
            Some(Some(commit)) => (
                Some(task.opacity(0.25 + layer.age(commit) * 0.75)),
                Some(format!("{} · {}", commit.author, ago(commit.at, cx))),
            ),
        };
        let first = layer.starts_run(line);
        Some(
            div()
                .id(("blame-gutter", line))
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(6.0))
                .w(px(GUTTER))
                .h(px(LINE))
                .px(px(8.0))
                .border_r_1()
                .border_color(border)
                .font_family(crate::theme::fonts::SANS)
                .text_size(px(11.0))
                .text_color(muted)
                .cursor_pointer()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |view, _, _, cx| view.open_blame_card(Some(line), cx)))
                .child(
                    div()
                        .w(px(3.0))
                        .h_full()
                        .flex_shrink_0()
                        .rounded(px(2.0))
                        .when_some(bar, |bar_div, color| bar_div.bg(color)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when(!first, |who| who.invisible())
                        .children(label),
                )
                .into_any_element(),
        )
    }

    /// The caret line's note, `left` px into the code, after `chars`.
    pub(crate) fn blame_inline(
        &self,
        line: usize,
        left: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let layer = self.blame.as_ref()?;
        if layer.gutter || layer.typing || !self.buffer.selection.is_empty() {
            return None;
        }
        let text: SharedString = match layer.at(line)? {
            None => cx.t("fileView.blame.uncommittedShort"),
            Some(commit) => format!(
                "{}, {} · {}",
                commit.author,
                ago(commit.at, cx),
                commit.summary
            )
            .into(),
        };
        let muted = cx.theme().colors.muted_foreground;
        Some(
            div()
                .id(("blame-inline", line))
                .debug_selector(|| "blame-inline".into())
                .absolute()
                .top_0()
                .h_full()
                .left(px(left))
                .flex()
                .items_center()
                .whitespace_nowrap()
                .font_family(crate::theme::fonts::SANS)
                .text_size(px(11.5))
                .text_color(muted)
                .opacity(0.75)
                .cursor_pointer()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |view, _, _, cx| view.open_blame_card(Some(line), cx)))
                .child(text)
                .into_any_element(),
        )
    }

    /// The card over the text, under its line.
    pub(crate) fn blame_card(&self, text_left: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let layer = self.blame.as_ref()?;
        let card = layer.card.as_ref()?;
        let step = card.steps.last()?;
        let colors = cx.theme().colors.clone();
        let top = self.list.logical_scroll_top();
        let rows = card.line as f32 - top.item_ix as f32;
        let y = super::view::TOP + rows * LINE - f32::from(top.offset_in_item) + LINE + 4.0;
        let height = f32::from(self.geometry.get().bounds.size.height);
        // Off screen: no card floating where its line is not.
        if y < 0.0 || (height > 0.0 && y > height) {
            return None;
        }
        let x = if layer.gutter { 8.0 } else { text_left + 24.0 };
        let mono = cx.theme().fonts.mono.clone();
        let button = |id: &'static str, label: SharedString, keys: Option<&'static str>| {
            let hover = colors.muted.opacity(0.6);
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex()
                .items_center()
                .gap(px(5.0))
                .h(px(24.0))
                .px(px(8.0))
                .rounded(px(7.0))
                .border_1()
                .border_color(colors.border)
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .children(keys.map(|keys| {
                    // "✦" is the agent's sparkles, as on the commit's button.
                    if keys == "✦" {
                        Icon::new("sparkles")
                            .size(12.0)
                            .stroke(2.0)
                            .color(colors.muted_foreground)
                            .into_any_element()
                    } else {
                        div()
                            .text_size(px(10.5))
                            .text_color(colors.muted_foreground)
                            .child(keys)
                            .into_any_element()
                    }
                }))
                .child(label)
        };
        let mut body = div().flex().flex_col().gap(px(8.0));
        match &step.commit {
            None => {
                body = body
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(cx.t("fileView.blame.uncommitted")),
                            )
                            .child(
                                div()
                                    .text_color(colors.muted_foreground)
                                    .child(cx.t("fileView.blame.uncommittedDetail")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .pt(px(8.0))
                            .border_t_1()
                            .border_color(colors.border)
                            .child(
                                button(
                                    "blame-card-changes",
                                    cx.t("fileView.blame.showChanges"),
                                    None,
                                )
                                .on_click(cx.listener(
                                    |_, _, _, cx| {
                                        cx.emit(FileViewEvent::Blame(BlameEvent::ShowChanges))
                                    },
                                )),
                            )
                            .child(
                                button(
                                    "blame-card-ask",
                                    cx.t("fileView.blame.askAgent"),
                                    Some("✦"),
                                )
                                .on_click(cx.listener(|view, _, _, cx| view.ask_about_line(cx))),
                            ),
                    );
            }
            Some(commit) => {
                let sha = commit.sha.clone();
                let can_go_back = commit.previous.is_some();
                body = body
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(commit.author.clone()),
                            )
                            .child(
                                div()
                                    .text_color(colors.muted_foreground)
                                    .child(ago(commit.at, cx)),
                            )
                            .child(
                                div()
                                    .ml_auto()
                                    .font_family(mono)
                                    .text_size(px(11.0))
                                    .text_color(colors.muted_foreground)
                                    .child(short(&commit.sha).to_string()),
                            ),
                    )
                    .child(div().child(commit.summary.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .pt(px(8.0))
                            .border_t_1()
                            .border_color(colors.border)
                            .child(
                                button("blame-card-open", cx.t("fileView.blame.openCommit"), None)
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.open_blame_commit(sha.clone(), cx)
                                    })),
                            )
                            .when(can_go_back, |row| {
                                row.child(
                                    button(
                                        "blame-card-before",
                                        cx.t("fileView.blame.before"),
                                        Some("⌥["),
                                    )
                                    .on_click(cx.listener(|view, _, _, cx| view.blame_before(cx))),
                                )
                            })
                            .child(
                                button(
                                    "blame-card-ask",
                                    cx.t("fileView.blame.askAgent"),
                                    Some("✦"),
                                )
                                .on_click(cx.listener(|view, _, _, cx| view.ask_about_line(cx))),
                            ),
                    );
            }
        }
        let depth = card.steps.len();
        let header = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(11.0))
            .text_color(colors.muted_foreground)
            .when(depth > 1, |header| {
                header.child(
                    div()
                        .id("blame-card-back")
                        .cursor_pointer()
                        .hover(|style| style.underline())
                        .on_click(cx.listener(|view, _, _, cx| view.blame_forward(cx)))
                        .child(format!("← {}", cx.t("fileView.blame.newer"))),
                )
            })
            .when(card.loading, |header| {
                header.child(crate::ui::spinner("blame-card-loading", 11.0))
            })
            .child(div().flex_1())
            .child(
                div()
                    .id("blame-card-close")
                    .cursor_pointer()
                    .on_click(cx.listener(|view, _, _, cx| view.open_blame_card(None, cx)))
                    .child(Icon::new("x").size(12.0).stroke(2.0)),
            );
        Some(
            div()
                .id("blame-card")
                .debug_selector(|| "blame-card".into())
                .occlude()
                .absolute()
                .top(px(y))
                .left(px(x))
                .w(px(CARD_WIDTH))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .p(px(12.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(colors.border)
                .bg(colors.card)
                .shadow_lg()
                .font_family(crate::theme::fonts::SANS)
                .text_size(px(12.0))
                .text_color(colors.foreground)
                .on_mouse_down_out(cx.listener(|view, _, _, cx| view.open_blame_card(None, cx)))
                .child(header)
                .child(body)
                .into_any_element(),
        )
    }

    pub(crate) fn register_blame_actions(div: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        div.on_action(cx.listener(|view, _: &ToggleBlame, _, cx| view.toggle_blame_gutter(cx)))
            .on_action(cx.listener(|view, _: &BlameBefore, _, cx| view.blame_before(cx)))
            .on_action(cx.listener(|view, _: &AskAboutLine, _, cx| view.ask_about_line(cx)))
            .on_action(cx.listener(|view, _: &FileHistory, _, cx| view.show_file_history(cx)))
    }
}
