//! The language server on screen: wavy underlines in the text, a dot by
//! the line number, ticks on the right edge (a click goes to the line),
//! the caret line's message at its end, and the strip at the editor's foot
//! with the counts or what the server is doing.

use std::ops::Range;

use dcc_infra::lsp::Severity;
use gpui::{
    AnyElement, App, ClipboardItem, Context, HighlightStyle, Hsla, MouseButton, SharedString,
    UnderlineStyle, div, prelude::*, px, relative,
};

use super::lsp::{NextProblem, PreviousProblem};
use super::{FileView, LINE};
use crate::data::lsp::{Install, ServerState};
use crate::i18n::{Args, Translate};
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::{Button, ButtonSize as Size, ButtonVariant as Variant};

pub(crate) const STRIP: f32 = 26.0;

pub(crate) fn severity_color(severity: Severity, cx: &App) -> Hsla {
    let theme = cx.theme();
    match severity {
        Severity::Error => StateTone::Failed.text(theme),
        Severity::Warning => StateTone::NeedsYou.text(theme),
        Severity::Information | Severity::Hint => StateTone::Waiting.text(theme),
    }
}

/// An underline: its stretch, its color, wavy (a problem) or straight (the
/// ⌘ link).
pub(crate) type Squiggle = (Range<usize>, Hsla, bool);

/// The colors' runs cut again where an underline starts or ends, the
/// underlined stretches in their color.
pub(crate) fn squiggled(
    runs: Vec<(Range<usize>, HighlightStyle)>,
    len: usize,
    squiggles: &[Squiggle],
) -> Vec<(Range<usize>, HighlightStyle)> {
    if squiggles.is_empty() {
        return runs;
    }
    let mut cuts = vec![0, len];
    for range in runs
        .iter()
        .map(|run| &run.0)
        .chain(squiggles.iter().map(|s| &s.0))
    {
        cuts.extend([range.start.min(len), range.end.min(len)]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .filter_map(|cut| {
            let inside = |range: &Range<usize>| range.start <= cut[0] && cut[1] <= range.end;
            let style = runs.iter().find(|run| inside(&run.0)).map(|run| run.1);
            let underline = squiggles
                .iter()
                .find(|s| inside(&s.0))
                .map(|s| UnderlineStyle {
                    color: Some(s.1),
                    thickness: px(1.0),
                    wavy: s.2,
                });
            if style.is_none() && underline.is_none() {
                return None;
            }
            let mut style = style.unwrap_or_default();
            if underline.is_some() {
                style.underline = underline;
            }
            Some((cut[0]..cut[1], style))
        })
        .collect()
}

impl FileView {
    /// The line's underlines in display bytes (`map`: a byte of the line to
    /// where it lands once tabs are spelled out).
    pub(crate) fn squiggles(&self, line: usize, map: &[usize], cx: &App) -> Vec<Squiggle> {
        let Some(layer) = self.lsp.as_ref() else {
            return Vec::new();
        };
        let at = |byte: usize| map[byte.min(map.len() - 1)];
        let start = self.buffer.line_start(line);
        let end = start + self.buffer.line(line).len();
        // The ⌘ link first: over a problem, the link wins.
        let link = layer
            .pointer
            .link
            .clone()
            .filter(|link| start <= link.start && link.end <= end)
            .map(|link| {
                (
                    at(link.start - start)..at(link.end - start),
                    cx.theme().colors.primary,
                    false,
                )
            });
        link.into_iter()
            .chain(layer.marks.on_line(line).iter().map(|mark| {
                (
                    at(mark.start)..at(mark.end),
                    severity_color(mark.severity, cx),
                    true,
                )
            }))
            .filter(|(range, ..)| !range.is_empty())
            .collect()
    }

    /// The dot by the line number.
    pub(crate) fn problem_dot(&self, line: usize, left: f32, cx: &App) -> Option<AnyElement> {
        let worst = self.lsp.as_ref()?.marks.worst(line)?;
        Some(
            div()
                .debug_selector(|| "lsp-dot".into())
                .absolute()
                .top(px((LINE - 6.0) / 2.0))
                .left(px(left))
                .size(px(6.0))
                .rounded_full()
                .bg(severity_color(worst, cx))
                .into_any_element(),
        )
    }

    /// The caret line's problem, at its end (in place of the blame).
    pub(crate) fn problem_inline(&self, line: usize, left: f32, cx: &App) -> Option<AnyElement> {
        let diagnostic = self.lsp.as_ref()?.marks.first_on(line)?;
        if !self.buffer.selection.is_empty() {
            return None;
        }
        let message = diagnostic.message.lines().next().unwrap_or_default();
        let message: String = if message.chars().count() > 160 {
            message.chars().take(159).chain(['…']).collect()
        } else {
            message.to_string()
        };
        Some(
            div()
                .debug_selector(|| "lsp-inline".into())
                .absolute()
                .top_0()
                .h_full()
                .left(px(left))
                .flex()
                .items_center()
                .whitespace_nowrap()
                .font_family(crate::theme::fonts::SANS)
                .text_size(px(11.5))
                .text_color(severity_color(diagnostic.severity, cx))
                .child(message)
                .into_any_element(),
        )
    }

    /// Ticks on the right edge where the file has problems.
    pub(crate) fn problem_rail(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let layer = self.lsp.as_ref()?;
        if layer.marks.by_line.is_empty() {
            return None;
        }
        let lines = self.buffer.line_count().max(1) as f32;
        let ticks: Vec<(usize, Hsla)> = layer
            .marks
            .by_line
            .keys()
            .filter_map(|line| Some((*line, severity_color(layer.marks.worst(*line)?, cx))))
            .collect();
        Some(
            div()
                .absolute()
                .top(px(super::view::TOP))
                .bottom_0()
                .right_0()
                .w(px(8.0))
                .children(ticks.into_iter().map(|(line, color)| {
                    div()
                        .id(("lsp-tick", line))
                        .debug_selector(|| "lsp-tick".into())
                        .absolute()
                        .left(px(1.0))
                        .right(px(1.0))
                        .top(relative(line as f32 / lines))
                        .h(px(3.0))
                        .rounded(px(1.5))
                        .bg(color)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |view, _, _, cx| view.go_to_line(line, cx)))
                }))
                .into_any_element(),
        )
    }

    /// The strip at the editor's foot (none for a language without a
    /// server, or once "Agora não").
    pub(crate) fn lsp_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let layer = self.lsp.as_ref()?;
        let hub = layer.hub.read(cx);
        if hub.is_dismissed(layer.language) {
            return None;
        }
        let (state, name) = hub.state(&layer.root, layer.language)?;
        let language = layer.language;
        let label = language.label();
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let mono = theme.fonts.mono.clone();
        let small = |id: &'static str, text: SharedString, primary: bool| {
            Button::new(id)
                .variant(if primary {
                    Variant::Default
                } else {
                    Variant::Outline
                })
                .size(Size::Xs)
                .child(text)
        };
        let mut left = div().flex().items_center().gap(px(10.0)).min_w_0();
        let mut right = div().flex().items_center().gap(px(10.0)).flex_shrink_0();
        let crashed = state == ServerState::Crashed;
        right = right.children(self.completion_hint(cx));
        match state {
            ServerState::Starting => {
                left = left
                    .child(crate::ui::spinner("lsp-spinner", 11.0))
                    .child(cx.t_with(
                        "fileView.lsp.starting",
                        &Args::default().with("language", label),
                    ));
            }
            ServerState::Indexing { title, percentage } => {
                left = left
                    .child(crate::ui::spinner("lsp-spinner", 11.0))
                    .child(format!("{name} · {title}"))
                    .children(percentage.map(|pct| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .w(px(80.0))
                                    .h(px(4.0))
                                    .rounded(px(2.0))
                                    .bg(colors.muted)
                                    .child(
                                        div()
                                            .h_full()
                                            .rounded(px(2.0))
                                            .w(relative(pct as f32 / 100.0))
                                            .bg(colors.muted_foreground),
                                    ),
                            )
                            .child(format!("{pct}%"))
                    }));
            }
            ServerState::Ready => {
                let (errors, warnings) = layer.marks.counts();
                let count = |severity: Severity, n: usize, key: &str, cx: &App| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .child(
                            div()
                                .size(px(8.0))
                                .rounded_full()
                                .bg(severity_color(severity, cx)),
                        )
                        .child(cx.t_with(key, &Args::count(n as i64)))
                };
                left = if errors + warnings == 0 {
                    left.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .size(px(8.0))
                                    .rounded_full()
                                    .bg(StateTone::Done.text(cx.theme())),
                            )
                            .child(cx.t("fileView.lsp.clean")),
                    )
                } else {
                    let clickable = div()
                        .id("lsp-counts")
                        .debug_selector(|| "lsp-counts".into())
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .px(px(6.0))
                        .h(px(20.0))
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .hover(|style| style.bg(colors.muted))
                        .on_click(cx.listener(|view, _, _, cx| view.show_problems(cx)))
                        .when(errors > 0, |row| {
                            row.child(count(Severity::Error, errors, "fileView.lsp.errors", cx))
                        })
                        .when(warnings > 0, |row| {
                            row.child(count(
                                Severity::Warning,
                                warnings,
                                "fileView.lsp.warnings",
                                cx,
                            ))
                        });
                    left.child(clickable)
                };
                right = right.child(name.clone());
            }
            ServerState::Missing => {
                let install = hub.install_state_at(&layer.root, language).cloned();
                match (dcc_infra::lsp::npm_package(language), install) {
                    (Some(package), Some(Install::Running)) => {
                        left = left
                            .child(crate::ui::spinner("lsp-installing", 11.0))
                            .child(cx.t_with(
                                "fileView.lsp.installing",
                                &Args::default().with("package", package),
                            ));
                    }
                    // TypeScript and Python: one click installs it.
                    (Some(_), failed) => {
                        left = left.child(cx.t_with(
                            "fileView.lsp.activateHint",
                            &Args::default().with("language", label),
                        ));
                        let failed = matches!(failed, Some(Install::Failed(_)));
                        if failed {
                            left = left.child(
                                div()
                                    .text_color(severity_color(Severity::Error, cx))
                                    .child(cx.t("fileView.lsp.installFailed")),
                            );
                        }
                        right = right.child(cx.t("fileView.lsp.activateSize")).child(
                            small(
                                "lsp-activate",
                                cx.t_with(
                                    if failed {
                                        "fileView.lsp.retryActivate"
                                    } else {
                                        "fileView.lsp.activate"
                                    },
                                    &Args::default().with("language", label),
                                ),
                                true,
                            )
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    if let Some(layer) = view.lsp.as_ref() {
                                        let root = layer.root.clone();
                                        layer.hub.update(cx, |hub, cx| {
                                            hub.install_at(&root, language, cx)
                                        });
                                    }
                                },
                            )),
                        );
                    }
                    (None, _) => {
                        left = left.child(cx.t_with(
                            "fileView.lsp.missing",
                            &Args::default().with("language", label),
                        ));
                        if let Some(hint) = language.install_hint() {
                            left = left.child(
                                div()
                                    .font_family(mono.clone())
                                    .text_color(colors.foreground)
                                    .child(hint),
                            );
                            right = right.child(
                                small("lsp-copy-hint", cx.t("fileView.lsp.copy"), false).on_click(
                                    move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            hint.to_string(),
                                        ))
                                    },
                                ),
                            );
                        }
                    }
                }
                let installing =
                    hub.install_state_at(&layer.root, language) == Some(&Install::Running);
                right = right.when(!installing, |right| {
                    right.child(
                        small("lsp-dismiss", cx.t("fileView.lsp.notNow"), false)
                            .variant(Variant::Ghost)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if let Some(layer) = view.lsp.as_ref() {
                                    layer.hub.update(cx, |hub, cx| hub.dismiss(language, cx));
                                }
                            })),
                    )
                });
            }
            ServerState::Crashed => {
                left = left.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .text_color(severity_color(Severity::Error, cx))
                        .child(
                            div()
                                .size(px(8.0))
                                .rounded_full()
                                .bg(severity_color(Severity::Error, cx)),
                        )
                        .child(cx.t_with(
                            "fileView.lsp.crashed",
                            &Args::default().with(
                                "server",
                                if name.is_empty() {
                                    label.to_string()
                                } else {
                                    name.clone()
                                },
                            ),
                        )),
                );
                right = right
                    .child(
                        small("lsp-log", cx.t("fileView.lsp.showLog"), false).on_click(
                            cx.listener(|view, _, _, cx| {
                                if let Some(layer) = view.lsp.as_mut() {
                                    layer.log_open = !layer.log_open;
                                    cx.notify();
                                }
                            }),
                        ),
                    )
                    .child(
                        small("lsp-restart", cx.t("fileView.lsp.restart"), true).on_click(
                            cx.listener(move |view, _, _, cx| {
                                if let Some(layer) = view.lsp.as_mut() {
                                    layer.log_open = false;
                                    let root = layer.root.clone();
                                    layer
                                        .hub
                                        .update(cx, |hub, cx| hub.restart(&root, language, cx));
                                }
                            }),
                        ),
                    );
            }
            ServerState::Stopped => {
                left = left.child(cx.t_with(
                    "fileView.lsp.stopped",
                    &Args::default().with("language", label),
                ));
                right = right.child(
                    small("lsp-start", cx.t("fileView.lsp.start"), false).on_click(cx.listener(
                        move |view, _, _, cx| {
                            if let Some(layer) = view.lsp.as_ref() {
                                let root = layer.root.clone();
                                layer
                                    .hub
                                    .update(cx, |hub, cx| hub.restart(&root, language, cx));
                            }
                        },
                    )),
                );
            }
            ServerState::Limit => {
                left = left.child(cx.t("fileView.lsp.limit"));
            }
        }
        let line = self.buffer.line_of(self.buffer.cursor());
        let column = self.buffer.cursor() - self.buffer.line_start(line);
        right = right.child(cx.t_with(
            "fileView.lsp.position",
            &Args::default().with("line", (line + 1).to_string()).with(
                "column",
                (self.buffer.line(line)[..column].chars().count() + 1).to_string(),
            ),
        ));
        let log = (crashed && layer.log_open).then(|| {
            let text = hub.log(&layer.root, language);
            let tail: Vec<&str> = text.lines().rev().take(40).collect();
            let shown = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
            let copy = text.clone();
            div()
                .debug_selector(|| "lsp-log-panel".into())
                .flex()
                .flex_col()
                .max_h(px(220.0))
                .border_t_1()
                .border_color(colors.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(12.0))
                        .h(px(30.0))
                        .child(cx.t_with(
                            "fileView.lsp.logTitle",
                            &Args::default().with("server", name.clone()),
                        ))
                        .child(
                            small("lsp-log-copy", cx.t("fileView.lsp.copy"), false).on_click(
                                move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                                },
                            ),
                        ),
                )
                .child(
                    div()
                        .id("lsp-log-text")
                        .overflow_y_scroll()
                        .px(px(12.0))
                        .pb(px(8.0))
                        .font_family(mono.clone())
                        .text_size(px(11.0))
                        .whitespace_normal()
                        .child(if shown.is_empty() {
                            cx.t("fileView.lsp.logEmpty").to_string()
                        } else {
                            shown
                        }),
                )
        });
        Some(
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .bg(colors.background)
                .font_family(crate::theme::fonts::SANS)
                .text_size(px(11.5))
                .text_color(colors.muted_foreground)
                .children(log)
                .child(
                    div()
                        .debug_selector(|| "lsp-strip".into())
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .h(px(STRIP))
                        .px(px(12.0))
                        .border_t_1()
                        .border_color(colors.border)
                        .child(left)
                        .child(right),
                )
                .into_any_element(),
        )
    }

    pub(crate) fn register_lsp_actions(div: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        use super::lsp_complete::ShowCompletions;
        use super::lsp_nav::{GoBack, GoForward, GoToDefinition};
        use super::lsp_refs::FindReferences;
        div.on_action(cx.listener(|view, _: &ShowCompletions, _, cx| view.show_completions(cx)))
            .on_action(cx.listener(|view, _: &NextProblem, _, cx| view.go_to_problem(true, cx)))
            .on_action(
                cx.listener(|view, _: &PreviousProblem, _, cx| view.go_to_problem(false, cx)),
            )
            .on_action(cx.listener(|view, _: &GoToDefinition, _, cx| {
                let at = view.buffer.cursor();
                view.go_to_definition(at, cx)
            }))
            .on_action(cx.listener(|view, _: &FindReferences, _, cx| {
                let at = view.buffer.cursor();
                view.find_references(at, cx)
            }))
            .on_action(cx.listener(|view, _: &GoBack, _, cx| view.go_back(cx)))
            .on_action(cx.listener(|view, _: &GoForward, _, cx| view.go_forward(cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::hsla;

    #[test]
    fn an_underline_cuts_the_colors_and_keeps_them() {
        let red = hsla(0.0, 1.0, 0.5, 1.0);
        let blue = HighlightStyle {
            color: Some(hsla(0.6, 1.0, 0.5, 1.0)),
            ..Default::default()
        };
        let runs = vec![(0..5, blue)];
        let out = squiggled(runs, 10, &[(3..8, red, true)]);
        let ranges: Vec<_> = out.iter().map(|run| run.0.clone()).collect();
        assert_eq!(ranges, vec![0..3, 3..5, 5..8]);
        assert!(out[0].1.underline.is_none());
        assert_eq!(out[1].1.color, blue.color);
        assert!(out[1].1.underline.is_some_and(|u| u.wavy));
        assert!(out[2].1.color.is_none() && out[2].1.underline.is_some());
    }
}
