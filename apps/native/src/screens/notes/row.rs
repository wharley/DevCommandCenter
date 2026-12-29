//! A note in the page's list: its color, title, a line of text, its project
//! and where it came from; and the page with nothing to show (`notes-empty`,
//! the bulb and its two dots).

use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px, relative};

use super::palette::note_colors;
use super::{NotesWorkspace, StatusFilter};
use crate::data::notes::ProjectNote;
use crate::i18n::Translate;
use crate::theme::{ActiveTheme, Appearance};
use crate::ui::{Icon, Tracked};

impl NotesWorkspace {
    pub(super) fn row(
        &self,
        note: &ProjectNote,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let colors = &theme.colors;
        let accent = note_colors(&note.color, theme.appearance == Appearance::Dark).accent;
        let chosen = self.selected.as_deref() == Some(note.id.as_str());
        let title = if note.title.is_empty() {
            cx.t("notes.untitled").to_string()
        } else {
            note.title.clone()
        };
        let text = note
            .content
            .lines()
            .find(|line| !line.trim().is_empty())
            .map(str::to_string);
        let origin = if note.source_task_title.is_empty() {
            cx.t("notes.projectNote").to_string()
        } else {
            note.source_task_title.clone()
        };
        let hover = colors.accent.opacity(0.5);
        let id = note.id.clone();
        div()
            .id(SharedString::from(format!("note-row-{index}")))
            .debug_selector(move || format!("note-row-{index}"))
            .flex()
            .flex_none()
            .gap(px(10.0))
            .p(px(10.0))
            .rounded(px(10.0))
            .cursor_pointer()
            .map(|row| {
                if chosen {
                    row.bg(colors.accent)
                } else {
                    row.hover(move |row| row.bg(hover))
                }
            })
            .on_click(cx.listener(move |workspace, _, _, cx| workspace.select_note(&id, cx)))
            .child(div().flex_none().w(px(4.0)).rounded(px(3.0)).bg(accent))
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
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(title),
                            )
                            .when(note.pinned, |line| {
                                line.child(
                                    Icon::new("pin").size(12.0).color(colors.muted_foreground),
                                )
                            }),
                    )
                    .children(text.map(|text| {
                        div()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(colors.muted_foreground)
                            .child(text)
                    }))
                    .child(
                        div()
                            .mt(px(3.0))
                            .truncate()
                            .text_size(px(11.0))
                            .text_color(colors.muted_foreground)
                            .child(format!("{} · {origin}", note.project_name)),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let search = !self.search.read(cx).text().is_empty();
        let title = if self.status == StatusFilter::Completed {
            "notes.emptyCompleted"
        } else if search {
            "notes.noResults"
        } else {
            "notes.emptyTitle"
        };
        div()
            .debug_selector(|| "notes-empty".into())
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .p(px(25.0))
            .text_color(colors.muted_foreground)
            .child(
                div()
                    .relative()
                    .mb(px(7.0))
                    .flex()
                    .size(px(78.0))
                    .items_center()
                    .justify_center()
                    .rounded_tl(px(27.0))
                    .rounded_tr(px(27.0))
                    .rounded_br(px(27.0))
                    .rounded_bl(px(9.0))
                    .bg(colors.foreground.opacity(0.04))
                    .child(Icon::new("lightbulb").size(28.0))
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .right(px(-12.0))
                            .size(px(9.0))
                            .rounded_full()
                            .bg(crate::theme::color::hex(0xd4b279).opacity(0x55 as f32 / 255.0)),
                    )
                    .child(
                        div()
                            .absolute()
                            .bottom(px(9.0))
                            .left(px(-15.0))
                            .size(px(6.0))
                            .rounded_full()
                            .bg(crate::theme::color::hex(0xa69ac1).opacity(0x66 as f32 / 255.0)),
                    ),
            )
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.foreground)
                    .child(Tracked::new(cx.t(title), 16.0, -0.025)),
            )
            .child(
                div()
                    .max_w(px(350.0))
                    .text_size(px(12.0))
                    .line_height(relative(1.7))
                    .text_center()
                    .child(cx.t("notes.emptyHint")),
            )
            .when(self.status == StatusFilter::Open && !search, |empty| {
                empty.child(self.new_button("notes-new-empty", false, cx))
            })
            .into_any_element()
    }
}
