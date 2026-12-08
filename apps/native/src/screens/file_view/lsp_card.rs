//! The card over the text (B6): a problem's message with "Consertar com o
//! agente", "Copiar" and "Próximo" (F8), or what a symbol is — its
//! signature in the file's colors, its documentation, "Ir para definição"
//! (F12) and "Referências" (⇧F12). Under the line, or above it in the lower half.

use std::ops::Range;

use dcc_infra::lsp::{Diagnostic, Hover};
use gpui::{
    AnyElement, ClipboardItem, Context, FontWeight, HighlightStyle, SharedString, StyledText,
    Window, div, prelude::*, px,
};

use super::lsp_hover::CardBody;
use super::lsp_nav::LspEvent;
use super::{FileView, FileViewEvent, LINE};
use crate::data::highlight::highlight;
use crate::i18n::Translate;
use crate::markdown::{MarkdownStyle, parse, render_markdown};
use crate::screens::diff_view::{DiffPalette, styled_runs};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize as Size, ButtonVariant as Variant, Icon};

const WIDTH: f32 = 470.0;
/// Lines of code around the problem the agent gets.
const AROUND: usize = 2;

/// The quoted names in a message (`'canManag'`, `` `Vec<u8>` ``), in bold.
pub(crate) fn quoted(message: &str) -> Vec<(Range<usize>, HighlightStyle)> {
    let bold = HighlightStyle {
        font_weight: Some(FontWeight::SEMIBOLD),
        ..Default::default()
    };
    let mut runs = Vec::new();
    let mut open: Option<(char, usize)> = None;
    for (at, ch) in message.char_indices() {
        if ch != '\'' && ch != '`' {
            continue;
        }
        match open {
            Some((quote, start)) if quote == ch => {
                if at > start + 1 {
                    runs.push((start..at + 1, bold));
                }
                open = None;
            }
            None => open = Some((ch, at)),
            Some(_) => {}
        }
    }
    runs
}

/// What the agent gets for "Consertar com o agente": where, the message,
/// and the lines around it.
pub(crate) fn fix_prompt(
    path: &str,
    diagnostic: &Diagnostic,
    lines: &[&str],
    english: bool,
) -> String {
    let line = diagnostic.range.start.line as usize;
    let first = line.saturating_sub(AROUND);
    let last = (line + AROUND).min(lines.len().saturating_sub(1));
    let code = lines
        .get(first..=last)
        .map(|lines| lines.join("\n"))
        .unwrap_or_default();
    let label = diagnostic
        .code_label()
        .map(|code| format!(" ({code})"))
        .unwrap_or_default();
    let number = line + 1;
    let message = diagnostic.message.trim();
    if english {
        format!(
            "Fix this problem in `{path}` line {number}{label}:\n> {message}\n```\n{code}\n```\n"
        )
    } else {
        format!(
            "Conserte este problema em `{path}` linha {number}{label}:\n> {message}\n```\n{code}\n```\n"
        )
    }
}

pub(crate) fn english(cx: &gpui::App) -> bool {
    matches!(
        cx.global::<crate::i18n::I18n>().locale(),
        crate::i18n::Locale::En
    )
}

impl FileView {
    /// "Consertar com o agente": the problem in the composer.
    pub(crate) fn fix_with_agent(&mut self, diagnostic: &Diagnostic, cx: &mut Context<Self>) {
        let lines: Vec<&str> = self.buffer.text().lines().collect();
        let prompt = fix_prompt(&self.path, diagnostic, &lines, english(cx));
        self.hide_card(cx);
        cx.emit(FileViewEvent::Lsp(LspEvent::AskAgent(prompt)));
    }

    /// The card, when one is open.
    pub(crate) fn lsp_card(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let card = self.lsp.as_ref()?.pointer.card.clone()?;
        let geometry = self.geometry.get();
        let (width, height) = (
            f32::from(geometry.bounds.size.width),
            f32::from(geometry.bounds.size.height),
        );
        let at = self.point_for(card.at.start);
        let x = f32::from(at.x - geometry.bounds.left());
        let y = f32::from(at.y - geometry.bounds.top());
        if y < 0.0 || y > height {
            return None;
        }
        let card_width = WIDTH.min(width - 24.0).max(200.0);
        let left = x.min(width - card_width - 12.0).max(8.0);
        let colors = cx.theme().colors.clone();
        let body = match &card.body {
            CardBody::Problem(diagnostic) => self.problem_card(diagnostic, cx),
            CardBody::Symbol(hover) => self.symbol_card(hover, window, cx),
        };
        let shell = div()
            .id("lsp-card")
            .debug_selector(|| "lsp-card".into())
            .occlude()
            .absolute()
            .left(px(left))
            .w(px(card_width))
            .flex()
            .flex_col()
            .rounded(px(12.0))
            .border_1()
            .border_color(colors.border)
            .bg(colors.card)
            .shadow_lg()
            .overflow_hidden()
            .font_family(crate::theme::fonts::SANS)
            .text_size(px(12.0))
            .line_height(px(18.0))
            .text_color(colors.foreground)
            .cursor_default()
            .on_hover(cx.listener(|view, hovered: &bool, _, cx| view.card_hovered(*hovered, cx)))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .child(body);
        // The lower half opens it above the line.
        Some(if y > height * 0.55 {
            shell.bottom(px(height - y + 2.0)).into_any_element()
        } else {
            shell.top(px(y + LINE + 2.0)).into_any_element()
        })
    }

    fn footer(&self, cx: &mut Context<Self>) -> gpui::Div {
        let colors = cx.theme().colors.clone();
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .px(px(12.0))
            .pt(px(8.0))
            .pb(px(10.0))
            .border_t_1()
            .border_color(colors.border)
    }

    fn problem_card(&self, diagnostic: &Diagnostic, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let mono = cx.theme().fonts.mono.clone();
        let color = super::lsp_view::severity_color(diagnostic.severity, cx);
        let severity = cx.t(&format!(
            "fileView.lsp.severity.{}",
            match diagnostic.severity {
                dcc_infra::lsp::Severity::Error => "error",
                dcc_infra::lsp::Severity::Warning => "warning",
                _ => "info",
            }
        ));
        let source = self
            .lsp
            .as_ref()
            .map(|layer| layer.language.label().to_string())
            .unwrap_or_default();
        let header = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(12.0))
            .pt(px(9.0))
            .text_size(px(11.0))
            .text_color(colors.muted_foreground)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .text_color(color)
                    .font_weight(FontWeight::MEDIUM)
                    .child(div().size(px(7.0)).rounded_full().bg(color))
                    .child(severity),
            )
            .children(diagnostic.code_label().map(|code| {
                div()
                    .px(px(5.0))
                    .rounded(px(4.0))
                    .bg(colors.muted)
                    .font_family(mono.clone())
                    .text_size(px(10.5))
                    .child(code)
            }))
            .child(format!("· {source}"));
        let message = diagnostic.message.trim().to_string();
        let runs = quoted(&message);
        let text = StyledText::new(SharedString::from(message.clone())).with_highlights(runs);
        let fix = diagnostic.clone();
        let footer = self
            .footer(cx)
            .child(
                Button::new("lsp-card-fix")
                    .variant(Variant::Default)
                    .size(Size::Xs)
                    .child(Icon::new("sparkles").size(12.0).stroke(2.0))
                    .child(cx.t("fileView.lsp.fixWithAgent"))
                    .on_click(cx.listener(move |view, _, _, cx| view.fix_with_agent(&fix, cx))),
            )
            .child(
                Button::new("lsp-card-copy")
                    .variant(Variant::Outline)
                    .size(Size::Xs)
                    .child(cx.t("fileView.lsp.copy"))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(message.clone()));
                        view.hide_card(cx);
                    })),
            )
            .child(
                Button::new("lsp-card-next")
                    .variant(Variant::Ghost)
                    .size(Size::Xs)
                    .child(cx.t("fileView.lsp.next"))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(colors.muted_foreground)
                            .child("F8"),
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.hide_card(cx);
                        view.go_to_problem(true, cx);
                    })),
            );
        div()
            .flex()
            .flex_col()
            .child(header)
            .child(div().px(px(12.0)).pt(px(6.0)).pb(px(10.0)).child(text))
            .child(footer)
            .into_any_element()
    }

    fn symbol_card(
        &self,
        hover: &Hover,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let code = hover.code.as_ref().map(|(_, code)| {
            let palette = DiffPalette::new(self.dark);
            let spans = highlight(code, &self.path, self.dark, usize::MAX);
            div()
                .debug_selector(|| "lsp-card-signature".into())
                .flex()
                .flex_col()
                .px(px(12.0))
                .py(px(8.0))
                .bg(colors.muted.opacity(0.6))
                .border_b_1()
                .border_color(colors.border)
                .font_family("Monaco")
                .text_size(px(12.0))
                .text_color(palette.foreground)
                .children(code.lines().enumerate().map(|(index, line)| {
                    let line_spans = spans.get(index).cloned().unwrap_or_default();
                    let runs = styled_runs(line.len(), &line_spans, &[], palette.added_word);
                    div().child(
                        StyledText::new(SharedString::from(line.to_string())).with_highlights(runs),
                    )
                }))
        });
        let doc = (!hover.doc.trim().is_empty()).then(|| {
            div()
                .id("lsp-card-doc")
                .max_h(px(220.0))
                .overflow_y_scroll()
                .px(px(12.0))
                .pt(px(4.0))
                .pb(px(8.0))
                .child(render_markdown(
                    &parse(&hover.doc),
                    MarkdownStyle::review(),
                    "lsp-card-doc",
                    window,
                    cx,
                ))
        });
        let footer = self.footer(cx).child(
            Button::new("lsp-card-definition")
                .variant(Variant::Outline)
                .size(Size::Xs)
                .child(cx.t("fileView.lsp.goToDefinition"))
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(colors.muted_foreground)
                        .child("F12"),
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    if let Some(at) = view
                        .lsp
                        .as_ref()
                        .and_then(|layer| layer.pointer.card.as_ref())
                        .map(|card| card.at.start)
                    {
                        view.go_to_definition(at, cx);
                    }
                })),
        )
        .child(
            Button::new("lsp-card-references")
                .variant(Variant::Outline)
                .size(Size::Xs)
                .child(cx.t("fileView.lsp.references"))
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(colors.muted_foreground)
                        .child("⇧F12"),
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    if let Some(at) = view
                        .lsp
                        .as_ref()
                        .and_then(|layer| layer.pointer.card.as_ref())
                        .map(|card| card.at.start)
                    {
                        view.find_references(at, cx);
                    }
                })),
        );
        div()
            .flex()
            .flex_col()
            .children(code)
            .children(doc)
            .child(footer)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_infra::lsp::{Position, Range as LspRange, Severity};

    #[test]
    fn quoted_names_are_bold_and_apostrophes_alone_are_not() {
        let runs = quoted("Property 'canManag' does not exist on type 'BillingResponse'.");
        let message = "Property 'canManag' does not exist on type 'BillingResponse'.";
        let words: Vec<&str> = runs
            .iter()
            .map(|(range, _)| &message[range.clone()])
            .collect();
        assert_eq!(words, ["'canManag'", "'BillingResponse'"]);
        assert_eq!(quoted("expected `u8`, found `&str`").len(), 2);
        assert!(quoted("it's fine").is_empty());
    }

    #[test]
    fn the_agent_gets_the_problem_and_the_lines_around_it() {
        let diagnostic = Diagnostic {
            range: LspRange {
                start: Position {
                    line: 3,
                    character: 4,
                },
                end: Position {
                    line: 3,
                    character: 9,
                },
            },
            severity: Severity::Error,
            message: "Cannot find name 'foo'.".into(),
            code: Some("2304".into()),
            source: Some("typescript".into()),
        };
        let lines = ["a", "b", "c", "foo()", "e", "f", "g"];
        let prompt = fix_prompt("src/x.ts", &diagnostic, &lines, false);
        assert_eq!(
            prompt,
            "Conserte este problema em `src/x.ts` linha 4 (ts2304):\n> Cannot find name 'foo'.\n```\nb\nc\nfoo()\ne\nf\n```\n"
        );
        assert!(fix_prompt("x.ts", &diagnostic, &lines, true).starts_with("Fix this problem"));
    }
}
