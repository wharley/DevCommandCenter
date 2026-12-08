//! The completion menu (B6): the items in the editor's font, each with a
//! badge for its kind and its type at the right; beside them, the chosen
//! one's signature and documentation. Under the caret's line, or above it
//! in the lower half; clicking an item takes it.

use dcc_infra::lsp::CompletionKind;
use gpui::{
    AnyElement, App, Context, FontWeight, HighlightStyle, Hsla, SharedString, StyledText, Window,
    div, prelude::*, px, rgb, uniform_list,
};

use super::{FileView, LINE};
use crate::data::highlight::highlight;
use crate::i18n::Translate;
use crate::markdown::{MarkdownStyle, parse, render_markdown};
use crate::screens::diff_view::{DiffPalette, styled_runs};
use crate::theme::ActiveTheme;

const ROW: f32 = 26.0;
const ROWS: usize = 10;
const LIST_WIDTH: f32 = 300.0;
const DOC_WIDTH: f32 = 260.0;
const FONT: &str = "Monaco";

/// The badge's letter and color (the grammar's colors, as in the mockup).
fn badge(kind: CompletionKind, dark: bool, cx: &App) -> (&'static str, Hsla) {
    let pick = |light: u32, night: u32| -> Hsla { rgb(if dark { night } else { light }).into() };
    let function = pick(0x6f42c1, 0xc39bff);
    let field = pick(0x0b6bcb, 0x78b8ff);
    let value = pick(0x17803d, 0x7ee2a8);
    let keyword = pick(0xc2185b, 0xff7ab2);
    let number = pick(0xb45309, 0xffb86b);
    let muted = cx.theme().colors.muted_foreground;
    match kind {
        CompletionKind::Function => ("f", function),
        CompletionKind::Field => ("p", field),
        CompletionKind::Variable => ("v", value),
        CompletionKind::Constant => ("c", number),
        CompletionKind::Type => ("t", field),
        CompletionKind::Module => ("m", number),
        CompletionKind::Keyword => ("k", keyword),
        CompletionKind::Snippet => ("s", muted),
        CompletionKind::Other => ("w", muted),
    }
}

/// A key cap in the UI font (the mono one has no "↵").
pub(crate) fn key_cap(key: &'static str, cx: &App) -> AnyElement {
    let colors = cx.theme().colors.clone();
    div()
        .px(px(5.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(colors.border)
        .text_size(px(10.5))
        .text_color(colors.muted_foreground)
        .child(key)
        .into_any_element()
}

struct Row {
    label: SharedString,
    matched: Vec<usize>,
    letter: &'static str,
    tint: Hsla,
    right: Option<SharedString>,
}

impl FileView {
    /// "Tab aceita · Esc fecha" in the strip while the menu is open.
    pub(crate) fn completion_hint(&self, cx: &App) -> Option<AnyElement> {
        if !self.completion_menu_open() {
            return None;
        }
        Some(
            div()
                .debug_selector(|| "lsp-complete-hint".into())
                .flex()
                .items_center()
                .gap(px(5.0))
                .child(key_cap("Tab", cx))
                .child(cx.t("fileView.lsp.complete.accept"))
                .child("·")
                .child(key_cap("Esc", cx))
                .child(cx.t("fileView.lsp.complete.close"))
                .into_any_element(),
        )
    }

    /// The menu, while open and the editor has the keys.
    pub(crate) fn completion_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.focus.is_focused(window) {
            return None;
        }
        let menu = self.lsp.as_ref()?.completing.menu.as_ref()?;
        let geometry = self.geometry.get();
        let (width, height) = (
            f32::from(geometry.bounds.size.width),
            f32::from(geometry.bounds.size.height),
        );
        let at = self.point_for(menu.start);
        let x = f32::from(at.x - geometry.bounds.left());
        let y = f32::from(at.y - geometry.bounds.top());
        if y < 0.0 || y > height {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let dark = self.dark;
        let rows: std::rc::Rc<Vec<Row>> = std::rc::Rc::new(
            menu.shown
                .iter()
                .map(|shown| {
                    let item = &menu.items[shown.index];
                    let (letter, tint) = badge(item.kind, dark, cx);
                    Row {
                        label: item.label.clone().into(),
                        matched: shown.matched.clone(),
                        letter,
                        tint,
                        right: item
                            .detail
                            .clone()
                            .or_else(|| item.description.clone())
                            .map(|text| text.lines().next().unwrap_or_default().to_string().into()),
                    }
                })
                .collect(),
        );
        let selected = menu.selected;
        let list_height = rows.len().min(ROWS) as f32 * ROW + 8.0;
        let entity = cx.entity().downgrade();
        // The typed letters in the names' blue (the editor font has no bold).
        let (sel_bg, muted) = (colors.muted, colors.muted_foreground);
        let matched_color: Hsla = rgb(if dark { 0x78b8ff } else { 0x0b6bcb }).into();
        let list = uniform_list("lsp-complete-items", rows.len(), move |range, _, _| {
            range
                .map(|ix| {
                    let row = &rows[ix];
                    let entity = entity.clone();
                    let bold = HighlightStyle {
                        color: Some(matched_color),
                        ..Default::default()
                    };
                    let runs: Vec<_> = row
                        .matched
                        .iter()
                        .filter_map(|at| {
                            let ch = row.label[*at..].chars().next()?;
                            Some((*at..*at + ch.len_utf8(), bold))
                        })
                        .collect();
                    div()
                        .id(("lsp-complete-item", ix))
                        .w_full()
                        .debug_selector(move || format!("lsp-complete-item-{ix}"))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .h(px(ROW))
                        .px(px(8.0))
                        .rounded(px(7.0))
                        .when(ix == selected, |row| row.bg(sel_bg))
                        .cursor_pointer()
                        .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            let _ = entity.update(cx, |view, cx| view.accept_completion(ix, cx));
                        })
                        .child(
                            div()
                                .flex_none()
                                .size(px(16.0))
                                .rounded(px(4.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(row.tint.opacity(0.18))
                                .text_color(row.tint)
                                .font_family(crate::theme::fonts::SANS)
                                .text_size(px(9.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(row.letter),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(StyledText::new(row.label.clone()).with_highlights(runs)),
                        )
                        .children(row.right.clone().map(|right| {
                            div()
                                .ml_auto()
                                .pl(px(8.0))
                                .flex_shrink_0()
                                .max_w(px(120.0))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(right)
                        }))
                })
                .collect()
        })
        .track_scroll(&menu.scroll)
        .h(px(list_height - 8.0));
        let doc = menu.selected_item().and_then(|item| {
            let signature = item
                .detail
                .clone()
                .filter(|detail| !detail.trim().is_empty());
            let text = item.doc.trim().to_string();
            (signature.is_some() || !text.is_empty()).then(|| {
                let palette = DiffPalette::new(dark);
                let signature = signature.map(|signature| {
                    let spans = highlight(&signature, &self.path, dark, usize::MAX);
                    div()
                        .debug_selector(|| "lsp-complete-signature".into())
                        .mb(px(6.0))
                        .font_family(FONT)
                        .text_size(px(11.5))
                        .line_height(px(17.0))
                        .text_color(palette.foreground)
                        .children(signature.lines().enumerate().map(|(index, line)| {
                            let line_spans = spans.get(index).cloned().unwrap_or_default();
                            let runs =
                                styled_runs(line.len(), &line_spans, &[], palette.added_word);
                            div().child(
                                StyledText::new(SharedString::from(line.to_string()))
                                    .with_highlights(runs),
                            )
                        }))
                });
                div()
                    .id("lsp-complete-doc")
                    .debug_selector(|| "lsp-complete-doc".into())
                    .w(px(DOC_WIDTH))
                    .flex_none()
                    .max_h(px(list_height.max(140.0)))
                    .overflow_y_scroll()
                    .px(px(12.0))
                    .py(px(10.0))
                    .border_l_1()
                    .border_color(colors.border)
                    .font_family(crate::theme::fonts::SANS)
                    .text_size(px(11.5))
                    .line_height(px(17.0))
                    .text_color(colors.muted_foreground)
                    .children(signature)
                    .when(!text.is_empty(), |pane| {
                        pane.child(render_markdown(
                            &parse(&text),
                            MarkdownStyle::review(),
                            "lsp-complete-doc",
                            window,
                            cx,
                        ))
                    })
            })
        });
        let total = LIST_WIDTH + if doc.is_some() { DOC_WIDTH } else { 0.0 };
        // The label lines up with the name being typed.
        let label_inset = 4.0 + 8.0 + 16.0 + 8.0;
        let left = (x - label_inset).min(width - total - 8.0).max(8.0);
        let shell = div()
            .id("lsp-complete")
            .debug_selector(|| "lsp-complete".into())
            .occlude()
            .absolute()
            .left(px(left))
            .flex()
            .items_start()
            .rounded(px(10.0))
            .border_1()
            .border_color(colors.border)
            .bg(colors.card)
            .shadow_lg()
            .overflow_hidden()
            .text_color(colors.foreground)
            .cursor_default()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .w(px(LIST_WIDTH))
                    .flex_none()
                    .p(px(4.0))
                    .font_family(FONT)
                    .text_size(px(12.0))
                    .child(list),
            )
            .children(doc);
        // The lower half opens it above the line.
        Some(if y > height * 0.55 {
            shell.bottom(px(height - y + 2.0)).into_any_element()
        } else {
            shell.top(px(y + LINE + 2.0)).into_any_element()
        })
    }
}
