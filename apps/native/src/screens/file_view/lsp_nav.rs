//! "Ir para definição" (F12, ⌘-clique) and the way back (⌃-) and forward
//! (⌃⇧-). The editor asks its server where the symbol is defined; the
//! stage opens the place and keeps the trail (a definition can be in
//! another file).

use dcc_infra::lsp::{Encoding, Location, Position, byte_of, column_of};
use gpui::{App, Context, KeyBinding, actions};

use super::{FileView, FileViewEvent};
use crate::data::lsp::path_in;
use crate::i18n::{Args, Translate};

actions!(code_editor_lsp_nav, [GoToDefinition, GoBack, GoForward]);

pub(crate) fn bind_keys(cx: &mut App) {
    let context = Some(super::keys::CONTEXT);
    cx.bind_keys([
        KeyBinding::new("f12", GoToDefinition, context),
        KeyBinding::new("ctrl--", GoBack, context),
        KeyBinding::new("ctrl-shift--", GoForward, context),
        KeyBinding::new("ctrl-_", GoForward, context),
    ]);
}

/// A place in a file of the checkout: its line (zero-based) and column, in
/// the units `encoding` counts.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub path: String,
    pub line: u32,
    pub column: u32,
    pub encoding: Encoding,
}

impl Place {
    /// "billing.ts:39", as the way back reads.
    pub fn label(&self) -> String {
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        format!("{name}:{}", self.line + 1)
    }
}

/// What the editor's server asks of the stage.
#[derive(Clone, Debug, PartialEq)]
pub enum LspEvent {
    /// A definition: `to` opens, `from` goes on the way back.
    Jump { from: Place, to: Place },
    /// ⌃- from `here`.
    Back(Place),
    /// ⌃⇧- from `here`.
    Forward(Place),
    /// "Consertar com o agente": the request for the composer.
    AskAgent(String),
    /// ⇧F12: the places that name `symbol`, asked from `from`.
    References {
        from: Place,
        symbol: String,
        found: Vec<super::lsp_refs::Reference>,
        /// Places outside the checkout, only counted.
        outside: usize,
    },
    /// The strip's counts (⌘⇧M): the checkout's problems.
    ShowProblems,
}

impl FileView {
    /// Where the caret is (bytes).
    pub(crate) fn here(&self) -> Place {
        let cursor = self.buffer.cursor();
        let line = self.buffer.line_of(cursor);
        Place {
            path: self.path.clone(),
            line: line as u32,
            column: (cursor - self.buffer.line_start(line)) as u32,
            encoding: Encoding::Utf8,
        }
    }

    /// The server's position of a byte of the text.
    pub(crate) fn position_of(&self, offset: usize, encoding: Encoding) -> Position {
        let line = self.buffer.line_of(offset);
        let text = self.buffer.line(line);
        Position {
            line: line as u32,
            character: column_of(text, offset - self.buffer.line_start(line), encoding),
        }
    }

    /// The caret to `column` (in `encoding`'s units) of its line.
    pub fn caret_to_column(&mut self, column: u32, encoding: Encoding, cx: &mut Context<Self>) {
        let line = self.buffer.line_of(self.buffer.cursor());
        let at = byte_of(self.buffer.line(line), column, encoding);
        self.buffer.go(self.buffer.line_start(line) + at, false);
        self.goal_column = None;
        self.moved(cx);
    }

    /// F12 at the caret, ⌘-clique at `offset`.
    pub(crate) fn go_to_definition(&mut self, offset: usize, cx: &mut Context<Self>) {
        let Some(layer) = self.lsp.as_ref() else {
            return;
        };
        let (root, path, hub) = (layer.root.clone(), self.path.clone(), layer.hub.clone());
        let text = self.buffer.text().to_string();
        let Some(asking) = hub.update(cx, |hub, _| hub.asking(&root, &path, &text)) else {
            crate::ui::Toaster::info(cx.t("fileView.lsp.notReady"), cx);
            return;
        };
        let at = self.position_of(offset, asking.encoding);
        let from = self.here();
        let version = self.buffer.version;
        let task = cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { asking.connection.definition(&asking.uri, at) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.buffer.version == version {
                    view.definition_found(&root, from, found, asking.encoding, cx);
                }
            });
        });
        if let Some(layer) = self.lsp.as_mut() {
            layer.pointer.definition = Some(task);
        }
    }

    fn definition_found(
        &mut self,
        root: &str,
        from: Place,
        found: Result<Vec<Location>, String>,
        encoding: Encoding,
        cx: &mut Context<Self>,
    ) {
        let Some(location) = found.ok().and_then(|found| found.into_iter().next()) else {
            crate::ui::Toaster::info(cx.t("fileView.lsp.noDefinition"), cx);
            return;
        };
        let Some(path) = path_in(root, &location.uri) else {
            let shown = dcc_infra::lsp::uri_to_path(&location.uri)
                .map(|path| path.display().to_string())
                .unwrap_or(location.uri);
            crate::ui::Toaster::info(
                cx.t_with(
                    "fileView.lsp.outsideProject",
                    &Args::default().with("path", shown),
                ),
                cx,
            );
            return;
        };
        let to = Place {
            path,
            line: location.range.start.line,
            column: location.range.start.character,
            encoding,
        };
        self.hide_card(cx);
        cx.emit(FileViewEvent::Lsp(LspEvent::Jump { from, to }));
    }

    pub(crate) fn go_back(&mut self, cx: &mut Context<Self>) {
        cx.emit(FileViewEvent::Lsp(LspEvent::Back(self.here())));
    }

    pub(crate) fn go_forward(&mut self, cx: &mut Context<Self>) {
        cx.emit(FileViewEvent::Lsp(LspEvent::Forward(self.here())));
    }
}
