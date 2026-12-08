//! "Referências: useBillingStatus": every place that names the symbol,
//! grouped by file, each line in the file's colors with the name marked.
//! The lines are read off the main thread; a click or ↩ opens the place.

use std::ops::Range;

use dcc_infra::lsp::byte_of;
use gpui::{
    AnyElement, Context, EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement, Render,
    ScrollHandle, SharedString, StyledText, Task, Window, div, prelude::*, px,
};

use super::code_lists::{CONTEXT, CodeListEvent, ListNext, ListOpen, ListPrevious};
use crate::data::highlight::{Span, highlight};
use crate::i18n::{Args, Translate};
use crate::screens::diff_view::{DiffPalette, styled_runs};
use crate::screens::file_view::{Place, Reference};
use crate::theme::ActiveTheme;

/// A line longer than this is cut (minified code).
const MAX_LINE: usize = 400;

struct Hit {
    reference: Reference,
    /// The line, once read (trimmed at the start), and where the name is.
    line: Option<(String, Range<usize>)>,
    spans: Vec<Span>,
}

pub struct ReferencesView {
    pub(crate) from: Place,
    pub(crate) symbol: String,
    hits: Vec<Hit>,
    outside: usize,
    selected: usize,
    /// The theme the lines were colored for.
    dark: Option<bool>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    _read: Task<()>,
}

impl EventEmitter<CodeListEvent> for ReferencesView {}

impl Focusable for ReferencesView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The line a place is on, trimmed at the start, and the name's bytes in it.
fn line_of(text: &str, reference: &Reference) -> Option<(String, Range<usize>)> {
    let line = text.lines().nth(reference.at.line as usize)?;
    let encoding = reference.at.encoding;
    let start = byte_of(line, reference.at.column, encoding);
    let end = if reference.end == u32::MAX {
        line.len()
    } else {
        byte_of(line, reference.end, encoding)
    }
    .max(start);
    let indent = line.len() - line.trim_start().len();
    let indent = indent.min(start);
    let mut shown = line[indent..].to_string();
    let (mut start, mut end) = (start - indent, end - indent);
    if shown.len() > MAX_LINE {
        let cut = (0..=MAX_LINE)
            .rev()
            .find(|at| shown.is_char_boundary(*at))
            .unwrap_or(0);
        shown.truncate(cut);
        start = start.min(cut);
        end = end.min(cut);
    }
    Some((shown, start..end))
}

impl ReferencesView {
    pub fn new(
        root: String,
        from: Place,
        symbol: String,
        found: Vec<Reference>,
        outside: usize,
        cx: &mut Context<Self>,
    ) -> Self {
        let selected = found
            .iter()
            .position(|reference| reference.at.path == from.path && reference.at.line == from.line)
            .unwrap_or(0);
        let wanted: Vec<Reference> = found.clone();
        let read_root = root.clone();
        let read = cx.spawn(async move |this, cx| {
            let lines = cx
                .background_executor()
                .spawn(async move {
                    let mut texts: std::collections::HashMap<String, String> = Default::default();
                    wanted
                        .iter()
                        .map(|reference| {
                            let text =
                                texts.entry(reference.at.path.clone()).or_insert_with(|| {
                                    std::fs::read_to_string(
                                        std::path::Path::new(&read_root).join(&reference.at.path),
                                    )
                                    .unwrap_or_default()
                                });
                            line_of(text, reference)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                for (hit, line) in view.hits.iter_mut().zip(lines) {
                    hit.line = line;
                }
                view.dark = None;
                cx.notify();
            });
        });
        Self {
            from,
            symbol,
            hits: found
                .into_iter()
                .map(|reference| Hit {
                    reference,
                    line: None,
                    spans: Vec::new(),
                })
                .collect(),
            outside,
            selected,
            dark: None,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            _read: read,
        }
    }

    fn files(&self) -> usize {
        let mut paths: Vec<&str> = self
            .hits
            .iter()
            .map(|hit| hit.reference.at.path.as_str())
            .collect();
        paths.dedup();
        paths.len()
    }

    fn color(&mut self, dark: bool) {
        if self.dark == Some(dark) {
            return;
        }
        self.dark = Some(dark);
        for hit in &mut self.hits {
            hit.spans = hit
                .line
                .as_ref()
                .and_then(|(line, _)| {
                    highlight(line, &hit.reference.at.path, dark, usize::MAX)
                        .into_iter()
                        .next()
                })
                .unwrap_or_default();
        }
    }

    fn walk(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.selected = super::code_lists::step(self.selected, self.hits.len(), forward);
        self.scroll.scroll_to_item(self.row_of(self.selected));
        cx.notify();
    }

    /// The child row a place is drawn in (the files' rows come between).
    fn row_of(&self, at: usize) -> usize {
        let mut row = 0;
        let mut last: Option<&str> = None;
        for (index, hit) in self.hits.iter().enumerate() {
            if last != Some(hit.reference.at.path.as_str()) {
                last = Some(hit.reference.at.path.as_str());
                row += 1;
            }
            if index == at {
                return row;
            }
            row += 1;
        }
        row
    }

    fn open(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(hit) = self.hits.get(at) else {
            return;
        };
        self.selected = at;
        cx.emit(CodeListEvent::Open(hit.reference.at.clone()));
    }

    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let count = cx.t_with(
            "codeList.referencesCount",
            &Args::count(self.hits.len() as i64).with("files", self.files().to_string()),
        );
        let outside = (self.outside > 0)
            .then(|| cx.t_with("codeList.outside", &Args::count(self.outside as i64)));
        let hint = |text: SharedString| {
            div()
                .text_size(px(11.5))
                .text_color(colors.muted_foreground)
                .child(text)
        };
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(16.0))
            .py(px(12.0))
            .border_b_1()
            .border_color(colors.border)
            .child(
                div()
                    .font_family(cx.theme().fonts.mono.clone())
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.symbol.clone()),
            )
            .child(hint(count))
            .children(outside.map(hint))
            .child(div().flex_1())
            .child(super::code_lists::kbd("J", cx))
            .child(super::code_lists::kbd("K", cx))
            .child(hint(cx.t("codeList.walk")))
            .child(super::code_lists::kbd("↵", cx))
            .child(hint(cx.t("codeList.open")))
            .into_any_element()
    }

    fn hit_row(&self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let hit = &self.hits[at];
        let dark = self.dark.unwrap_or(false);
        let palette = DiffPalette::new(dark);
        let code: AnyElement = match &hit.line {
            Some((line, mark)) => {
                let runs = styled_runs(
                    line.len(),
                    &hit.spans,
                    std::slice::from_ref(mark),
                    crate::theme::tailwind::SKY_500.hsla().opacity(0.22),
                );
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(palette.foreground)
                    .child(StyledText::new(SharedString::from(line.clone())).with_highlights(runs))
                    .into_any_element()
            }
            None => div().into_any_element(),
        };
        let selected = at == self.selected;
        div()
            .id(("reference", at))
            .debug_selector(move || format!("reference-{at}"))
            .flex()
            .items_center()
            .gap(px(10.0))
            .h(px(26.0))
            .pl(px(32.0))
            .pr(px(16.0))
            .font_family(cx.theme().fonts.mono.clone())
            .text_size(px(12.0))
            .cursor_pointer()
            .when(selected, |row| row.bg(colors.muted.opacity(0.7)))
            .hover(|row| row.bg(colors.muted.opacity(0.4)))
            .on_click(cx.listener(move |view, _, _, cx| view.open(at, cx)))
            .child(
                div()
                    .w(px(34.0))
                    .flex_shrink_0()
                    .text_right()
                    .text_color(colors.muted_foreground)
                    .child((hit.reference.at.line + 1).to_string()),
            )
            .child(code)
            .into_any_element()
    }
}

impl Render for ReferencesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.theme().appearance == crate::theme::Appearance::Dark;
        self.color(dark);
        let colors = cx.theme().colors.clone();
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut index = 0;
        while index < self.hits.len() {
            let path = self.hits[index].reference.at.path.clone();
            let count = self.hits[index..]
                .iter()
                .take_while(|hit| hit.reference.at.path == path)
                .count();
            rows.push(super::code_lists::file_row(&path, count, cx));
            for at in index..index + count {
                rows.push(self.hit_row(at, cx));
            }
            index += count;
        }
        div()
            .id("stage-references")
            .debug_selector(|| "stage-references".into())
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|view, _: &ListNext, _, cx| view.walk(true, cx)))
            .on_action(cx.listener(|view, _: &ListPrevious, _, cx| view.walk(false, cx)))
            .on_action(cx.listener(|view, _: &ListOpen, _, cx| {
                let at = view.selected;
                view.open(at, cx)
            }))
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(colors.background)
            .child(self.header(cx))
            .child(
                div()
                    .id("stage-references-list")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .pb(px(12.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_infra::lsp::Encoding;

    fn reference(line: u32, column: u32, end: u32) -> Reference {
        Reference {
            at: Place {
                path: "a.ts".into(),
                line,
                column,
                encoding: Encoding::Utf16,
            },
            end,
        }
    }

    #[test]
    fn the_line_is_trimmed_and_the_name_marked_in_bytes() {
        let text = "import x;\n    const é = useBilling(id);\n";
        // UTF-16 column 14 is after "const é = ", which is 1 byte longer.
        let (line, mark) = line_of(text, &reference(1, 14, 24)).unwrap();
        assert_eq!(line, "const é = useBilling(id);");
        assert_eq!(&line[mark], "useBilling");
        assert!(line_of(text, &reference(9, 0, 1)).is_none());
    }
}
