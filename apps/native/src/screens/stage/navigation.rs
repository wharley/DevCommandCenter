//! "Ir para definição" across the stage's file tabs (B6): the place it
//! came from goes on a trail; ⌃- goes back along it and ⌃⇧- forward, as in
//! VS Code and Zed. "Consertar com o agente" goes to the composer.

use gpui::{AnyElement, Context, div, prelude::*, px};

use super::files::FileLoad;
use super::{Stage, StageEvent};
use crate::i18n::{Args, Translate};
use crate::screens::file_view::{BlameEvent, LspEvent, Place};
use crate::theme::ActiveTheme;

/// The places kept on each side.
const KEEP: usize = 50;

#[derive(Clone, Debug, Default)]
pub(crate) struct Trail {
    pub back: Vec<Place>,
    pub forward: Vec<Place>,
}

impl Trail {
    fn jumped(&mut self, from: Place) {
        if self.back.last() != Some(&from) {
            self.back.push(from);
        }
        if self.back.len() > KEEP {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    fn back(&mut self, here: Place) -> Option<Place> {
        let to = self.back.pop()?;
        self.forward.push(here);
        Some(to)
    }

    fn forward(&mut self, here: Place) -> Option<Place> {
        let to = self.forward.pop()?;
        self.back.push(here);
        Some(to)
    }
}

impl Stage {
    pub(crate) fn on_lsp_event(&mut self, event: LspEvent, cx: &mut Context<Self>) {
        let event = match event {
            LspEvent::AskAgent(prompt) => {
                cx.emit(StageEvent::Blame(BlameEvent::AskAgent(prompt)));
                return;
            }
            LspEvent::References {
                from,
                symbol,
                found,
                outside,
            } => return self.show_references(from, symbol, found, outside, cx),
            LspEvent::ShowProblems => return self.toggle_problems(cx),
            event => event,
        };
        let Some(tabs) = self.files.as_mut() else {
            return;
        };
        let to = match event {
            LspEvent::Jump { from, to } => {
                tabs.trail.jumped(from);
                Some(to)
            }
            LspEvent::Back(here) => tabs.trail.back(here),
            LspEvent::Forward(here) => tabs.trail.forward(here),
            _ => None,
        };
        if let Some(to) = to {
            self.go_to_place(to, cx);
        }
    }

    pub(super) fn go_to_place(&mut self, place: Place, cx: &mut Context<Self>) {
        let Some(root) = self.files.as_ref().map(|tabs| tabs.root.clone()) else {
            return;
        };
        let column = Some((place.column, place.encoding));
        self.show_file(root, place.path, Some(place.line + 1), column, cx);
        self.focus_editor = true;
    }

    /// Where ⌃- goes, for the tab strip.
    pub(crate) fn way_back(&self) -> Option<&Place> {
        self.files.as_ref()?.trail.back.last()
    }
}

/// "⌃- voltar para billing.ts:39" beside the file actions; a click goes back.
pub(super) fn way_back_crumb(stage: &Stage, cx: &mut Context<Stage>) -> Option<AnyElement> {
    let place = stage.way_back()?;
    let colors = cx.theme().colors.clone();
    let mono = cx.theme().fonts.mono.clone();
    let label = cx.t_with(
        "fileView.lsp.back",
        &Args::default().with("place", place.label()),
    );
    Some(
        div()
            .id("stage-way-back")
            .debug_selector(|| "stage-way-back".into())
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(6.0))
            .h(px(24.0))
            .rounded(px(6.0))
            .text_size(px(11.5))
            .text_color(colors.muted_foreground)
            .cursor_pointer()
            .hover(|style| style.bg(colors.muted.opacity(0.6)))
            .on_click(cx.listener(|stage, _, _, cx| {
                let view = stage
                    .files
                    .as_ref()
                    .and_then(|tabs| tabs.active())
                    .and_then(|file| match &file.load {
                        Some(FileLoad::Text(view)) => Some(view.clone()),
                        _ => None,
                    });
                if let Some(view) = view {
                    view.update(cx, |view, cx| view.go_back(cx));
                }
            }))
            .child(
                div()
                    .px(px(4.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(colors.border)
                    .font_family(mono)
                    .text_size(px(10.5))
                    .child("⌃-"),
            )
            .child(label)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_infra::lsp::Encoding;

    fn place(path: &str, line: u32) -> Place {
        Place {
            path: path.into(),
            line,
            column: 0,
            encoding: Encoding::Utf8,
        }
    }

    #[test]
    fn back_and_forward_walk_the_trail() {
        let mut trail = Trail::default();
        trail.jumped(place("a.ts", 1));
        trail.jumped(place("b.ts", 5));
        assert_eq!(trail.back(place("c.ts", 9)), Some(place("b.ts", 5)));
        assert_eq!(trail.back(place("b.ts", 5)), Some(place("a.ts", 1)));
        assert_eq!(trail.back(place("a.ts", 1)), None);
        assert_eq!(trail.forward(place("a.ts", 1)), Some(place("b.ts", 5)));
        // A new jump drops what was ahead.
        trail.jumped(place("b.ts", 5));
        assert!(trail.forward.is_empty());
    }
}
