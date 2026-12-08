//! The "Histórico" tab on screen: the scope, the search and "Atualizar" on
//! top; a file's chip when the list is one file's; the rows (lanes, refs
//! and subject, author · when · hash); the line's place against its base
//! at the foot. Loading, empty, failed and "nothing found" have their own
//! faces.

use dcc_core::domain::git_history::LogScope;
use gpui::{
    AnyElement, Context, FontWeight, Hsla, KeyDownEvent, SharedString, Window, div, list,
    prelude::*, px,
};

use super::lanes::{Lanes, Node, ROW_HEIGHT, lane_color, lanes};
use super::refs::{Chip, ChipContext, ChipKind, chips};
use crate::data::git_graph::LaneColor;
use crate::i18n::{Args, Translate};
use crate::project::ProjectGlyph;
use crate::screens::code_column::{CodeColumn, CodeColumnEvent, Loaded};
use crate::theme::color::oklch;
use crate::theme::{ActiveTheme, Appearance};
use crate::ui::text_input::{TextInput, TextInputEvent};
use crate::ui::{Icon, Menu, MenuEntry, MenuItem, Tooltip, spinner};

/// Chips that fit beside the subject; the rest become "+N".
const MAX_CHIPS: usize = 2;

fn selection(appearance: Appearance) -> Hsla {
    match appearance {
        Appearance::Dark => oklch(0.3, 0.05, 290.0),
        Appearance::Light => oklch(0.95, 0.02, 290.0),
    }
}

impl CodeColumn {
    /// The search field, made the first time the tab shows.
    fn history_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.history.input.is_some() {
            return;
        }
        let placeholder = cx.t("codeColumn.history.searchPlaceholder");
        let input = cx.new(|cx| TextInput::new(window, cx).with_placeholder(placeholder));
        self.history._input = Some(cx.subscribe(&input, |column, _, event, cx| match event {
            TextInputEvent::Changed => column.history_search_changed(cx),
            TextInputEvent::Submitted => {
                let index = column.history.selected_index().unwrap_or(0);
                column.open_history_row(index, cx);
            }
            TextInputEvent::Cancelled => column.clear_history_search(cx),
            TextInputEvent::Blurred => {}
        }));
        self.history.input = Some(input);
        self.history.focus = Some(cx.focus_handle());
    }
}

fn chip(chip: &Chip, index: usize, cx: &mut Context<CodeColumn>) -> AnyElement {
    let theme = cx.theme();
    let colors = theme.colors.clone();
    let lane = |color| lane_color(color, theme.appearance, colors.accent_calm);
    let tint = match &chip.kind {
        ChipKind::Task => lane(LaneColor::Task),
        ChipKind::Base => lane(LaneColor::Base),
        ChipKind::Sibling(_) | ChipKind::Other => lane(LaneColor::Other(0)),
        ChipKind::Tag => colors.muted_foreground,
    };
    let base = div()
        .id(("history-chip", index))
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(3.0))
        .h(px(17.0))
        .max_w(px(150.0))
        .px(px(5.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(tint.opacity(0.45))
        .bg(tint.opacity(0.1))
        .text_color(tint)
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM);
    let label = div().min_w_0().truncate().child(chip.label.clone());
    match &chip.kind {
        ChipKind::Tag => base
            .child(Icon::new("tag").size(10.0).stroke(2.0))
            .child(label)
            .into_any_element(),
        ChipKind::Sibling(task) => {
            let id = task.id.clone();
            let name: SharedString = task.name.clone().into();
            let amber = crate::theme::tailwind::AMBER_500.hsla();
            Tooltip::new(
                ("history-chip-tip", index),
                base.cursor_pointer()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(CodeColumnEvent::OpenTask(id.clone()))
                    }))
                    .child(
                        ProjectGlyph::new(
                            task.icon.as_deref(),
                            task.color.as_deref(),
                            Some(&task.seed),
                        )
                        .tile(13.0),
                    )
                    .when(task.running, |chip| {
                        chip.child(div().size(px(6.0)).rounded_full().bg(amber))
                    })
                    .child(label)
                    .child(div().flex_shrink_0().child("↗")),
                move |_, cx| {
                    div()
                        .child(cx.t_with(
                            "codeColumn.history.openTask",
                            &Args::default().with("name", name.to_string()),
                        ))
                        .into_any_element()
                },
            )
            .into_any_element()
        }
        _ => base.child(label).into_any_element(),
    }
}

fn row(column: &mut CodeColumn, index: usize, cx: &mut Context<CodeColumn>) -> AnyElement {
    let theme = cx.theme();
    let colors = theme.colors.clone();
    let appearance = theme.appearance;
    // The end of the list: the next page comes as it shows.
    let Some(row) = column.history.rows.get(index).cloned() else {
        column.load_more_history(cx);
        return div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .h(px(34.0))
            .text_size(px(11.5))
            .text_color(colors.muted_foreground)
            .child(spinner("history-more", 12.0))
            .child(cx.t("codeColumn.history.loadingMore"))
            .into_any_element();
    };
    let selected = column.history.selected_index() == Some(index);
    let head = column.history.head.as_deref();
    let node = match &row.commit {
        None => Node::Uncommitted,
        Some(commit) if Some(commit.sha.as_str()) == head && column.history.graph() => Node::Head,
        Some(_) => Node::Commit,
    };
    let graph = lanes(Lanes {
        row: row.graph.clone(),
        node,
        lanes: if column.history.graph() {
            column.history.lanes
        } else {
            1
        },
        appearance,
        calm: colors.accent_calm,
        background: colors.sidebar,
    });
    let english = matches!(
        cx.global::<crate::i18n::I18n>().locale(),
        crate::i18n::Locale::En
    );
    let (first, second): (AnyElement, SharedString) = match &row.commit {
        None => {
            let count = column.change_count() as i64;
            let mut second = cx.t_with("codeColumn.history.files", &Args::count(count));
            if column.turn_running {
                second = format!("{second} · {}", cx.t("codeColumn.history.agentRunning")).into();
            }
            (
                div()
                    .min_w_0()
                    .truncate()
                    .italic()
                    .text_color(colors.muted_foreground)
                    .child(cx.t("codeColumn.history.uncommitted"))
                    .into_any_element(),
                second,
            )
        }
        Some(commit) => {
            let branch = column.current_branch();
            let context = ChipContext {
                branch: branch.as_deref(),
                base: column.history.base.as_deref(),
                siblings: &column.history.siblings,
            };
            let found = chips(&commit.refs, &context);
            let hidden = found.len().saturating_sub(MAX_CHIPS);
            let mut line = div().flex().items_center().gap(px(5.0)).min_w_0();
            for (at, found) in found.iter().take(MAX_CHIPS).enumerate() {
                line = line.child(chip(found, index * 8 + at, cx));
            }
            if hidden > 0 {
                line = line.child(
                    div()
                        .flex_shrink_0()
                        .h(px(17.0))
                        .px(px(5.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(colors.border)
                        .text_size(px(10.5))
                        .text_color(colors.muted_foreground)
                        .child(format!("+{hidden}")),
                );
            }
            let now = chrono::Utc::now().timestamp_millis();
            let when = crate::data::time::relative_time(commit.at * 1000, now, english);
            let short: String = commit.sha.chars().take(7).collect();
            (
                line.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(colors.foreground)
                        .child(commit.subject.clone()),
                )
                .into_any_element(),
                format!("{} · {when} · {short}", commit.author).into(),
            )
        }
    };
    let hover = colors.muted.opacity(0.35);
    div()
        .id(("history-row", index))
        .flex()
        .h(px(ROW_HEIGHT))
        .pr(px(10.0))
        .cursor_pointer()
        .map(|line| {
            if selected {
                line.bg(selection(appearance))
            } else {
                line.hover(move |style| style.bg(hover))
            }
        })
        .on_click(cx.listener(move |column, _, _, cx| column.open_history_row(index, cx)))
        .child(graph)
        .child(
            div()
                .flex()
                .flex_col()
                .justify_center()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .text_size(px(12.5))
                        .child(first),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.0))
                        .text_color(colors.muted_foreground)
                        .child(second),
                ),
        )
        .into_any_element()
}

fn skeleton(cx: &mut Context<CodeColumn>) -> AnyElement {
    let muted = cx.theme().colors.muted;
    let line = |width: f32, height: f32| {
        div()
            .h(px(height))
            .w(gpui::relative(width))
            .rounded(px(5.0))
            .bg(muted)
    };
    let mut list = div()
        .flex()
        .flex_col()
        .gap(px(18.0))
        .px(px(12.0))
        .py(px(10.0));
    for (top, bottom) in [(0.78, 0.46), (0.64, 0.4), (0.84, 0.5), (0.58, 0.44)] {
        list = list.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(div().size(px(9.0)).rounded_full().bg(muted))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap(px(6.0))
                        .child(line(top, 10.0))
                        .child(line(bottom, 8.0)),
                ),
        );
    }
    list.into_any_element()
}

fn state(
    title: SharedString,
    detail: Option<AnyElement>,
    action: Option<AnyElement>,
    cx: &mut Context<CodeColumn>,
) -> AnyElement {
    let colors = cx.theme().colors.clone();
    div()
        .flex()
        .flex_col()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .p(px(24.0))
        .text_size(px(12.0))
        .text_color(colors.muted_foreground)
        .text_center()
        .child(
            div()
                .text_color(colors.foreground)
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .children(detail)
        .when_some(action, |state, action| {
            state.child(div().mt(px(6.0)).child(action))
        })
        .into_any_element()
}

fn button(
    id: &'static str,
    icon: Option<&'static str>,
    label: SharedString,
    cx: &mut Context<CodeColumn>,
) -> gpui::Stateful<gpui::Div> {
    let colors = cx.theme().colors.clone();
    let hover = colors.muted.opacity(0.5);
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(5.0))
        .h(px(26.0))
        .px(px(10.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(colors.border)
        .bg(colors.card)
        .text_color(colors.foreground)
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .when_some(icon, |button, icon| {
            button.child(Icon::new(icon).size(12.0).stroke(2.0))
        })
        .child(label)
}

fn toolbar(column: &CodeColumn, cx: &mut Context<CodeColumn>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let scope = column.history.scope;
    let scope_label = cx.t(match scope {
        LogScope::Task => "codeColumn.history.scopeTask",
        LogScope::All => "codeColumn.history.scopeAll",
    });
    let entity = cx.entity().downgrade();
    let (task_label, all_label) = (
        cx.t("codeColumn.history.scopeTask"),
        cx.t("codeColumn.history.scopeAll"),
    );
    let (task_detail, all_detail) = (
        cx.t("codeColumn.history.scopeTaskDetail"),
        cx.t("codeColumn.history.scopeAllDetail"),
    );
    let card = colors.card;
    let border = colors.border;
    let muted = colors.muted_foreground;
    let pill = Menu::dropdown(
        "history-scope",
        move |_| {
            div()
                .flex()
                .items_center()
                .gap(px(5.0))
                .h(px(26.0))
                .px(px(9.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(border)
                .bg(card)
                .text_size(px(12.0))
                .cursor_pointer()
                .child(scope_label)
                .child(
                    Icon::new("chevron-down")
                        .size(12.0)
                        .stroke(2.0)
                        .color(muted),
                )
                .into_any_element()
        },
        move |_, _| {
            let pick = |scope: LogScope| {
                let entity = entity.clone();
                move |_: &mut Window, cx: &mut gpui::App| {
                    let _ = entity.update(cx, |column, cx| column.set_history_scope(scope, cx));
                }
            };
            let mark = |on: bool| if on { "✓" } else { "" };
            vec![
                MenuItem::new(task_label.clone(), pick(LogScope::Task))
                    .detail(task_detail.clone())
                    .trailing(mark(scope == LogScope::Task))
                    .into(),
                MenuEntry::Item(
                    MenuItem::new(all_label.clone(), pick(LogScope::All))
                        .detail(all_detail.clone())
                        .trailing(mark(scope == LogScope::All)),
                ),
            ]
        },
    )
    .min_width(220.0);
    let search = div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(6.0))
        .h(px(26.0))
        .px(px(8.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(colors.border)
        .bg(colors.card)
        .text_size(px(12.0))
        .child(Icon::new("search").size(12.0).stroke(2.0).color(muted))
        .children(column.history.input.clone())
        .when(column.history.search.is_empty(), |search| {
            search.child(
                div()
                    .flex_shrink_0()
                    .px(px(4.0))
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(colors.border)
                    .text_size(px(10.5))
                    .text_color(muted)
                    .child("/"),
            )
        });
    let hover = colors.muted.opacity(0.5);
    let refresh_label = cx.t("codeColumn.history.refresh");
    let refresh = Tooltip::new(
        "history-refresh-tip",
        div()
            .id("history-refresh")
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(px(26.0))
            .rounded(px(8.0))
            .text_color(muted)
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_click(cx.listener(|column, _, _, cx| column.load_history(cx)))
            .child(Icon::new("refresh-cw").size(13.0).stroke(2.0)),
        move |_, _| div().child(refresh_label.clone()).into_any_element(),
    );
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.0))
        .px(px(10.0))
        .py(px(8.0))
        .border_b_1()
        .border_color(colors.border.opacity(0.6))
        .when(column.history.file.is_none(), |bar| bar.child(pill))
        .child(search)
        .child(refresh)
        .into_any_element()
}

fn file_chip(path: &str, cx: &mut Context<CodeColumn>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let label = cx.t("codeColumn.history.fileChip");
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.0))
        .mx(px(10.0))
        .mt(px(8.0))
        .px(px(8.0))
        .py(px(4.0))
        .rounded(px(8.0))
        .bg(colors.accent)
        .text_size(px(11.5))
        .child(label)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(cx.theme().fonts.mono.clone())
                .child(path.to_string()),
        )
        .child(
            div()
                .id("history-file-clear")
                .cursor_pointer()
                .text_color(colors.muted_foreground)
                .on_click(cx.listener(|column, _, _, cx| column.show_file_history(None, cx)))
                .child(Icon::new("x").size(12.0).stroke(2.0)),
        )
        .into_any_element()
}

fn footer(column: &CodeColumn, cx: &mut Context<CodeColumn>) -> Option<AnyElement> {
    let colors = cx.theme().colors.clone();
    let branch = column.current_branch()?;
    let mut left = branch;
    if let (Some(ahead), Some(base)) = (column.history.ahead, column.history.base.as_deref()) {
        let ahead = cx.t_with(
            "codeColumn.history.ahead",
            &Args::count(ahead as i64).with("base", base),
        );
        left = format!("{left} · {ahead}");
    }
    let to_send = column
        .status
        .as_ref()
        .map_or(0, |status| status.ahead_of_remote_count);
    Some(
        div()
            .flex()
            .flex_shrink_0()
            .gap(px(10.0))
            .px(px(10.0))
            .py(px(6.0))
            .border_t_1()
            .border_color(colors.border.opacity(0.6))
            .text_size(px(11.0))
            .text_color(colors.muted_foreground)
            .child(div().min_w_0().truncate().child(left))
            .when(to_send > 0, |foot| {
                foot.child(div().ml_auto().flex_shrink_0().child(cx.t_with(
                    "codeColumn.history.toSend",
                    &Args::count(i64::from(to_send)),
                )))
            })
            .into_any_element(),
    )
}

/// ↑/↓ move, ↩ opens, `/` searches; in the search only the arrows.
fn key_down(
    column: &mut CodeColumn,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<CodeColumn>,
) {
    let keys = &event.keystroke;
    if keys.modifiers.platform || keys.modifiers.control || keys.modifiers.alt {
        return;
    }
    let searching =
        column.history.input.as_ref().is_some_and(|input| {
            gpui::Focusable::focus_handle(input.read(cx), cx).is_focused(window)
        });
    if searching && !matches!(keys.key.as_str(), "up" | "down") {
        return;
    }
    match keys.key.as_str() {
        "up" => column.move_history_selection(-1, cx),
        "down" => column.move_history_selection(1, cx),
        "enter" => {
            if let Some(index) = column.history.selected_index() {
                column.open_history_row(index, cx);
            }
        }
        "/" => {
            if let Some(input) = column.history.input.clone() {
                input.update(cx, |input, cx| input.focus_and_select_all(window, cx));
            }
        }
        _ => return,
    }
    cx.stop_propagation();
}

pub(in crate::screens::code_column) fn history(
    column: &mut CodeColumn,
    window: &mut Window,
    cx: &mut Context<CodeColumn>,
) -> AnyElement {
    column.history_input(window, cx);
    if column.root.is_none() {
        // A task on another machine: its git is there.
        let colors = cx.theme().colors.clone();
        return div()
            .px(px(16.0))
            .py(px(12.0))
            .text_size(px(12.0))
            .text_color(colors.muted_foreground)
            .child(cx.t("inspector.codeSection.unavailable"))
            .into_any_element();
    }
    let body = match &column.history.state {
        Loaded::Pending => skeleton(cx),
        Loaded::Failed(error) => {
            let mono = cx.theme().fonts.mono.clone();
            let detail = div()
                .text_size(px(11.0))
                .font_family(mono)
                .child(error.clone())
                .into_any_element();
            let retry = button(
                "history-retry",
                Some("refresh-cw"),
                cx.t("codeColumn.history.retry"),
                cx,
            )
            .on_click(cx.listener(|column, _, _, cx| column.load_history(cx)))
            .into_any_element();
            state(
                cx.t("codeColumn.history.failed"),
                Some(detail),
                Some(retry),
                cx,
            )
        }
        Loaded::Ready(())
            if column.history.rows.is_empty() && !column.history.search.is_empty() =>
        {
            let detail = div()
                .child(cx.t_with(
                    "codeColumn.history.nothingFoundDetail",
                    &Args::default().with("search", column.history.search.clone()),
                ))
                .into_any_element();
            let clear = button(
                "history-clear",
                None,
                cx.t("codeColumn.history.clearSearch"),
                cx,
            )
            .on_click(cx.listener(|column, _, _, cx| column.clear_history_search(cx)))
            .into_any_element();
            state(
                cx.t("codeColumn.history.nothingFound"),
                Some(detail),
                Some(clear),
                cx,
            )
        }
        Loaded::Ready(()) if column.history.rows.is_empty() => state(
            cx.t("codeColumn.history.empty"),
            Some(
                div()
                    .child(cx.t("codeColumn.history.emptyDetail"))
                    .into_any_element(),
            ),
            None,
            cx,
        ),
        Loaded::Ready(()) => {
            let entity = cx.entity();
            list(column.history.list.clone(), move |index, _, cx| {
                entity.update(cx, |column, cx| row(column, index, cx))
            })
            .size_full()
            .into_any_element()
        }
    };
    let focus = column
        .history
        .focus
        .clone()
        .unwrap_or_else(|| column.focus.clone());
    div()
        .id("code-history")
        .debug_selector(|| "code-history".into())
        .track_focus(&focus)
        .on_key_down(cx.listener(|column, event: &KeyDownEvent, window, cx| {
            key_down(column, event, window, cx)
        }))
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .child(toolbar(column, cx))
        .when_some(column.history.file.clone(), |tab, path| {
            tab.child(file_chip(&path, cx))
        })
        .child(div().flex().flex_col().flex_1().min_h_0().child(body))
        .children(footer(column, cx).filter(|_| column.history.file.is_none()))
        .into_any_element()
}
