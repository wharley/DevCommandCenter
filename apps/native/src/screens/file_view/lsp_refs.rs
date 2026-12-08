//! "Referências" (⇧F12): the editor asks its server where the symbol under
//! the caret is named and the stage lists the places in a tab. Places
//! outside the checkout are only counted.

use dcc_infra::lsp::{Encoding, Location};
use gpui::{App, Context, KeyBinding, actions};

use super::lsp_nav::{LspEvent, Place};
use super::{FileView, FileViewEvent};
use crate::data::lsp::path_in;
use crate::i18n::Translate;

actions!(code_editor_lsp_refs, [FindReferences]);

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        "shift-f12",
        FindReferences,
        Some(super::keys::CONTEXT),
    )]);
}

/// One place that names the symbol: where it starts, and the column it
/// ends at on that line.
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub at: Place,
    pub end: u32,
}

/// The places inside the checkout, and how many fell outside it.
pub(crate) fn references_in(
    root: &str,
    found: Vec<Location>,
    encoding: Encoding,
) -> (Vec<Reference>, usize) {
    let mut inside = Vec::new();
    let mut outside = 0;
    for location in found {
        let Some(path) = path_in(root, &location.uri) else {
            outside += 1;
            continue;
        };
        let start = location.range.start;
        let end = if location.range.end.line == start.line {
            location.range.end.character
        } else {
            u32::MAX
        };
        inside.push(Reference {
            at: Place {
                path,
                line: start.line,
                column: start.character,
                encoding,
            },
            end,
        });
    }
    inside.sort_by(|a, b| {
        (&a.at.path, a.at.line, a.at.column).cmp(&(&b.at.path, b.at.line, b.at.column))
    });
    inside.dedup();
    (inside, outside)
}

impl FileView {
    /// ⇧F12 at `offset` (the caret, or the symbol a card is about).
    pub(crate) fn find_references(&mut self, offset: usize, cx: &mut Context<Self>) {
        let Some(layer) = self.lsp.as_ref() else {
            return;
        };
        let Some(word) = self.symbol_at(offset) else {
            crate::ui::Toaster::info(cx.t("fileView.lsp.noSymbol"), cx);
            return;
        };
        let symbol = self.buffer.text()[word].to_string();
        let (root, path, hub) = (layer.root.clone(), self.path.clone(), layer.hub.clone());
        let text = self.buffer.text().to_string();
        let Some(asking) = hub.update(cx, |hub, _| hub.asking(&root, &path, &text)) else {
            crate::ui::Toaster::info(cx.t("fileView.lsp.notReady"), cx);
            return;
        };
        let at = self.position_of(offset, asking.encoding);
        let from = self.here();
        let task = cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { asking.connection.references(&asking.uri, at) })
                .await;
            let _ = this.update(cx, |view, cx| {
                let found = found.unwrap_or_default();
                let (found, outside) = references_in(&root, found, asking.encoding);
                if found.is_empty() {
                    crate::ui::Toaster::info(cx.t("fileView.lsp.noReferences"), cx);
                    return;
                }
                view.hide_card(cx);
                cx.emit(FileViewEvent::Lsp(LspEvent::References {
                    from,
                    symbol,
                    found,
                    outside,
                }));
            });
        });
        if let Some(layer) = self.lsp.as_mut() {
            layer.pointer.definition = Some(task);
        }
    }

    /// The counts in the strip: the checkout's problems in a tab.
    pub(crate) fn show_problems(&mut self, cx: &mut Context<Self>) {
        cx.emit(FileViewEvent::Lsp(LspEvent::ShowProblems));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_infra::lsp::{Position, Range};

    fn location(uri: &str, line: u32, from: u32, to: u32) -> Location {
        Location {
            uri: uri.into(),
            range: Range {
                start: Position {
                    line,
                    character: from,
                },
                end: Position {
                    line,
                    character: to,
                },
            },
        }
    }

    #[test]
    fn places_outside_the_checkout_are_counted_and_the_rest_sorted() {
        let (found, outside) = references_in(
            "/repo",
            vec![
                location("file:///repo/b.ts", 3, 2, 8),
                location("file:///repo/a.ts", 9, 0, 6),
                location("file:///lib/node_modules/x.d.ts", 1, 0, 6),
                location("file:///repo/a.ts", 9, 0, 6),
            ],
            Encoding::Utf16,
        );
        assert_eq!(outside, 1);
        let at: Vec<(&str, u32, u32)> = found
            .iter()
            .map(|reference| (reference.at.path.as_str(), reference.at.line, reference.end))
            .collect();
        assert_eq!(at, vec![("a.ts", 9, 6), ("b.ts", 3, 8)]);
    }
}
