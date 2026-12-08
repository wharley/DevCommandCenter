//! "Problemas": what the checkout's language servers say is wrong, by file,
//! live as they report. "Consertar todos com o agente" on top and
//! "Consertar" on a row send the problems, with their lines, to the
//! composer. Servers only know the files the editor opened.

use std::collections::HashMap;

use dcc_infra::lsp::Severity;
use gpui::{
    AnyElement, Context, EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement, Render,
    ScrollHandle, SharedString, StyledText, Subscription, Window, div, prelude::*, px,
};

use super::code_lists::{CONTEXT, CodeListEvent, ListNext, ListOpen, ListPrevious};
use crate::data::lsp::Problem;
use crate::i18n::{Args, Translate};
use crate::screens::file_view::Place;
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon};

/// Problems sent with their lines; past that, only where they are.
const WITH_CODE: usize = 20;
/// Lines of code around each problem.
const AROUND: usize = 2;

/// What the agent gets: one problem as the editor's card sends it, several
/// as a list with their lines.
pub(crate) fn problems_prompt(
    problems: &[Problem],
    texts: &HashMap<String, String>,
    english: bool,
) -> String {
    let lines_of = |path: &str| -> Vec<&str> {
        texts
            .get(path)
            .map(|text| text.lines().collect())
            .unwrap_or_default()
    };
    if let [one] = problems {
        let lines = lines_of(&one.path);
        return crate::screens::file_view::fix_prompt(&one.path, &one.diagnostic, &lines, english);
    }
    let mut out = if english {
        format!("Fix these {} problems:\n", problems.len())
    } else {
        format!("Conserte estes {} problemas:\n", problems.len())
    };
    for (index, problem) in problems.iter().enumerate() {
        let diagnostic = &problem.diagnostic;
        let line = diagnostic.range.start.line as usize;
        let label = diagnostic
            .code_label()
            .map(|code| format!(" ({code})"))
            .unwrap_or_default();
        let word = if english { "line" } else { "linha" };
        out.push_str(&format!(
            "\n- `{}` {word} {}{label}: {}\n",
            problem.path,
            line + 1,
            diagnostic.message.trim()
        ));
        if index < WITH_CODE {
            let lines = lines_of(&problem.path);
            let first = line.saturating_sub(AROUND);
            let last = (line + AROUND).min(lines.len().saturating_sub(1));
            if let Some(code) = lines.get(first..=last) {
                out.push_str(&format!("```\n{}\n```\n", code.join("\n")));
            }
        }
    }
    out
}

pub struct ProblemsView {
    root: String,
    problems: Vec<Problem>,
    selected: usize,
    focus: FocusHandle,
    scroll: ScrollHandle,
    _hub: Subscription,
}

impl EventEmitter<CodeListEvent> for ProblemsView {}

impl Focusable for ProblemsView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ProblemsView {
    pub fn new(root: String, cx: &mut Context<Self>) -> Self {
        let hub = crate::data::lsp::hub(cx);
        let problems = hub.read(cx).problems(&root);
        let observe = cx.observe(&hub, |view, hub, cx| {
            view.problems = hub.read(cx).problems(&view.root);
            view.selected = view.selected.min(view.problems.len().saturating_sub(1));
            cx.notify();
        });
        Self {
            root,
            problems,
            selected: 0,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            _hub: observe,
        }
    }

    fn place(problem: &Problem) -> Place {
        let start = problem.diagnostic.range.start;
        Place {
            path: problem.path.clone(),
            line: start.line,
            column: start.character,
            encoding: problem.encoding,
        }
    }

    fn walk(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.selected = super::code_lists::step(self.selected, self.problems.len(), forward);
        self.scroll.scroll_to_item(self.row_of(self.selected));
        cx.notify();
    }

    fn row_of(&self, at: usize) -> usize {
        let mut row = 0;
        let mut last: Option<&str> = None;
        for (index, problem) in self.problems.iter().enumerate() {
            if last != Some(problem.path.as_str()) {
                last = Some(problem.path.as_str());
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
        let Some(problem) = self.problems.get(at) else {
            return;
        };
        self.selected = at;
        cx.emit(CodeListEvent::Open(Self::place(problem)));
    }

    fn fix(&mut self, problems: Vec<Problem>, cx: &mut Context<Self>) {
        if !problems.is_empty() {
            cx.emit(CodeListEvent::Fix(problems));
        }
    }

    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let count = |severity: Severity| {
            self.problems
                .iter()
                .filter(|problem| problem.diagnostic.severity == severity)
                .count()
        };
        let (errors, warnings) = (count(Severity::Error), count(Severity::Warning));
        let infos = count(Severity::Information);
        let mut languages: Vec<&str> = self
            .problems
            .iter()
            .map(|problem| problem.language.label())
            .collect();
        languages.sort_unstable();
        languages.dedup();
        let tally = |severity: Severity, n: usize, key: &str, cx: &mut Context<Self>| {
            (n > 0).then(|| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(
                        div()
                            .size(px(8.0))
                            .rounded_full()
                            .bg(crate::screens::file_view::severity_color(severity, cx)),
                    )
                    .child(cx.t_with(key, &Args::count(n as i64)))
            })
        };
        div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(16.0))
            .py(px(10.0))
            .border_b_1()
            .border_color(colors.border)
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(cx.t("codeList.problemsTitle")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .text_size(px(11.5))
                    .text_color(colors.muted_foreground)
                    .children(tally(Severity::Error, errors, "fileView.lsp.errors", cx))
                    .children(tally(
                        Severity::Warning,
                        warnings,
                        "fileView.lsp.warnings",
                        cx,
                    ))
                    .children(tally(Severity::Information, infos, "codeList.infos", cx))
                    .when(!languages.is_empty(), |row| {
                        row.child(SharedString::from(languages.join(" · ")))
                    }),
            )
            .child(div().flex_1())
            .child(
                div().debug_selector(|| "problems-fix-all".into()).child(
                    Button::new("problems-fix-all")
                        .variant(ButtonVariant::Default)
                        .size(ButtonSize::Sm)
                        .disabled(self.problems.is_empty())
                        .child(Icon::new("sparkles").size(13.0).stroke(1.8))
                        .child(cx.t("codeList.fixAll"))
                        .on_click(cx.listener(|view, _, _, cx| {
                            let all = view.problems.clone();
                            view.fix(all, cx)
                        })),
                ),
            )
            .into_any_element()
    }

    fn problem_row(&self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let mono = cx.theme().fonts.mono.clone();
        let problem = &self.problems[at];
        let diagnostic = &problem.diagnostic;
        let selected = at == self.selected;
        let group = SharedString::from(format!("problem-{at}"));
        let message = diagnostic.message.trim().to_string();
        let runs = crate::screens::file_view::quoted(&message);
        let start = diagnostic.range.start;
        div()
            .id(("problem", at))
            .debug_selector(move || format!("problem-{at}"))
            .group(group.clone())
            .flex()
            .items_start()
            .gap(px(10.0))
            .py(px(5.0))
            .pl(px(32.0))
            .pr(px(16.0))
            .text_size(px(12.0))
            .cursor_pointer()
            .when(selected, |row| row.bg(colors.muted.opacity(0.7)))
            .hover(|row| row.bg(colors.muted.opacity(0.4)))
            .on_click(cx.listener(move |view, _, _, cx| view.open(at, cx)))
            .child(
                div()
                    .mt(px(5.0))
                    .size(px(8.0))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(crate::screens::file_view::severity_color(
                        diagnostic.severity,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(2.0))
                    .flex_1()
                    .min_w_0()
                    .child(StyledText::new(SharedString::from(message)).with_highlights(runs))
                    .children(diagnostic.code_label().map(|code| {
                        div()
                            .px(px(5.0))
                            .rounded(px(4.0))
                            .bg(colors.muted)
                            .font_family(mono.clone())
                            .text_size(px(10.5))
                            .text_color(colors.muted_foreground)
                            .child(code)
                    })),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .mt(px(1.0))
                    .font_family(mono)
                    .text_size(px(11.0))
                    .text_color(colors.muted_foreground)
                    .child(format!("{}:{}", start.line + 1, start.character + 1)),
            )
            .child(
                div()
                    .debug_selector(move || format!("problem-fix-{at}"))
                    .flex_shrink_0()
                    .when(!selected, |fix| {
                        fix.invisible().group_hover(group, |style| style.visible())
                    })
                    .child(
                        Button::new(("problem-fix", at))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Xs)
                            .child(Icon::new("sparkles").size(12.0).stroke(1.8))
                            .child(cx.t("codeList.fix"))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                cx.stop_propagation();
                                let one = view.problems.get(at).cloned().into_iter().collect();
                                view.fix(one, cx)
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Render for ProblemsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut index = 0;
        while index < self.problems.len() {
            let path = self.problems[index].path.clone();
            let count = self.problems[index..]
                .iter()
                .take_while(|problem| problem.path == path)
                .count();
            rows.push(super::code_lists::file_row(&path, count, cx));
            for at in index..index + count {
                rows.push(self.problem_row(at, cx));
            }
            index += count;
        }
        let empty = self.problems.is_empty().then(|| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .pt(px(48.0))
                .text_size(px(12.5))
                .text_color(colors.muted_foreground)
                .child(cx.t("codeList.noProblems"))
                .child(
                    div()
                        .text_size(px(11.5))
                        .child(cx.t("codeList.noProblemsHint")),
                )
        });
        div()
            .id("stage-problems")
            .debug_selector(|| "stage-problems".into())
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
            .children(empty)
            .child(
                div()
                    .id("stage-problems-list")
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
    use dcc_infra::lsp::{Diagnostic, Encoding, Language, Position, Range};

    fn problem(path: &str, line: u32, message: &str) -> Problem {
        let at = Position { line, character: 2 };
        Problem {
            path: path.into(),
            language: Language::TypeScript,
            encoding: Encoding::Utf16,
            diagnostic: Diagnostic {
                range: Range { start: at, end: at },
                severity: Severity::Error,
                message: message.into(),
                code: Some("2304".into()),
                source: Some("ts".into()),
            },
        }
    }

    #[test]
    fn several_problems_go_as_a_list_with_their_lines() {
        let texts = HashMap::from([
            ("a.ts".to_string(), "one\ntwo\nthree\nfour\n".to_string()),
            ("b.ts".to_string(), "x\n".to_string()),
        ]);
        let prompt = problems_prompt(
            &[
                problem("a.ts", 2, "Cannot find name 'x'."),
                problem("b.ts", 0, "Bad."),
            ],
            &texts,
            false,
        );
        assert!(
            prompt.starts_with("Conserte estes 2 problemas:\n"),
            "{prompt}"
        );
        assert!(prompt.contains("- `a.ts` linha 3"), "{prompt}");
        assert!(
            prompt.contains("```\none\ntwo\nthree\nfour\n```"),
            "{prompt}"
        );
        assert!(prompt.contains("- `b.ts` linha 1"), "{prompt}");
        // One alone reads as the editor's card sends it.
        let one = problems_prompt(&[problem("b.ts", 0, "Bad.")], &texts, true);
        assert!(
            one.starts_with("Fix this problem in `b.ts` line 1"),
            "{one}"
        );
    }
}
