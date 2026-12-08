//! The commit's files beside the diff of the one picked (J/K move): its
//! status letter, its path and its size in lines.

use dcc_core::domain::git_history::CommitFileStatus;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::{CommitView, FileDiff, Load};
use crate::i18n::Translate;
use crate::theme::{ActiveTheme, StateTone};

fn letter(status: CommitFileStatus) -> (&'static str, StateTone) {
    match status {
        CommitFileStatus::Added => ("A", StateTone::Done),
        CommitFileStatus::Deleted => ("D", StateTone::Failed),
        CommitFileStatus::Renamed => ("R", StateTone::Waiting),
        CommitFileStatus::Copied => ("C", StateTone::Waiting),
        CommitFileStatus::Modified | CommitFileStatus::TypeChanged => ("M", StateTone::NeedsYou),
    }
}

fn size(additions: Option<u32>, deletions: Option<u32>) -> String {
    match (additions, deletions) {
        (None, None) => "bin".into(),
        (Some(a), Some(0)) => format!("+{a}"),
        (Some(0), Some(d)) => format!("−{d}"),
        (a, d) => format!("+{} −{}", a.unwrap_or(0), d.unwrap_or(0)),
    }
}

fn centered(text: SharedString, cx: &mut Context<CommitView>) -> AnyElement {
    let muted = cx.theme().colors.muted_foreground;
    div()
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .text_size(px(12.0))
        .text_color(muted)
        .child(text)
        .into_any_element()
}

pub(super) fn body(view: &mut CommitView, cx: &mut Context<CommitView>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let Load::Ready(detail) = &view.detail else {
        return div().flex_1().into_any_element();
    };
    if detail.files.is_empty() {
        return centered(cx.t("commitView.noFiles"), cx);
    }
    let mono = cx.theme().fonts.mono.clone();
    let hover = colors.muted.opacity(0.4);
    let mut list = div()
        .id("commit-files")
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w(px(250.0))
        .overflow_y_scroll()
        .border_r_1()
        .border_color(colors.border)
        .px(px(6.0))
        .py(px(8.0))
        .text_size(px(12.0));
    for (index, file) in detail.files.iter().enumerate() {
        let (mark, tone) = letter(file.status);
        let picked = index == view.file;
        let name = match &file.old_path {
            Some(old) => format!("{old} → {}", file.path),
            None => file.path.clone(),
        };
        list = list.child(
            div()
                .id(("commit-file", index))
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(6.0))
                .px(px(6.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .cursor_pointer()
                .map(|row| {
                    if picked {
                        row.bg(colors.accent)
                    } else {
                        row.hover(move |style| style.bg(hover))
                    }
                })
                .on_click(cx.listener(move |view, _, _, cx| view.pick_file(index, cx)))
                .child(
                    div()
                        .w(px(14.0))
                        .flex_shrink_0()
                        .font_family(mono.clone())
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tone.text(cx.theme()))
                        .child(mark),
                )
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.0))
                        .text_color(colors.muted_foreground)
                        .child(size(file.additions, file.deletions)),
                ),
        );
    }
    let diff = match &view.diff {
        Some(FileDiff::Ready(diff)) => diff.clone().into_any_element(),
        Some(FileDiff::Binary) => centered(cx.t("commitView.binary"), cx),
        Some(FileDiff::Failed(error)) => {
            let error: SharedString = error.clone().into();
            centered(error, cx)
        }
        Some(FileDiff::Loading) | None => centered(cx.t("commit.loadingFile"), cx),
    };
    div()
        .flex()
        .flex_1()
        .min_h_0()
        .mt(px(10.0))
        .border_t_1()
        .border_color(colors.border)
        .child(list)
        .child(div().flex().flex_1().min_w_0().min_h_0().child(diff))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::size;

    #[test]
    fn a_file_says_its_size_in_lines() {
        assert_eq!(size(Some(22), Some(0)), "+22");
        assert_eq!(size(Some(0), Some(1)), "−1");
        assert_eq!(size(Some(41), Some(12)), "+41 −12");
        assert_eq!(size(None, None), "bin");
    }
}
