//! The language server's view of the file (B6): the text goes to it after
//! each pause in typing, and what it says is wrong comes back as marks on
//! the lines. Only a file of the task's checkout has it (`with_lsp`); the
//! server itself is the hub's (`data::lsp`).

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dcc_infra::lsp::{Diagnostic, Encoding, Language, Severity, byte_of};
use gpui::{App, Context, Entity, KeyBinding, Subscription, Task, actions};

use super::FileView;
use super::buffer::EditBuffer;
use crate::data::lsp::{LspHub, MAX_TEXT};

actions!(code_editor_lsp, [NextProblem, PreviousProblem]);

pub(crate) fn bind_keys(cx: &mut App) {
    let context = Some(super::keys::CONTEXT);
    cx.bind_keys([
        KeyBinding::new("f8", NextProblem, context),
        KeyBinding::new("shift-f8", PreviousProblem, context),
    ]);
}

/// The pause in typing before the server gets the text.
const SYNC_AFTER: Duration = Duration::from_millis(150);

/// One diagnostic's stretch on one line, in the line's bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mark {
    pub start: usize,
    pub end: usize,
    pub severity: Severity,
    /// Which of the file's diagnostics.
    pub index: usize,
}

#[derive(Default)]
pub(crate) struct Marks {
    pub diagnostics: Arc<Vec<Diagnostic>>,
    pub by_line: BTreeMap<usize, Vec<Mark>>,
}

impl Marks {
    pub fn on_line(&self, line: usize) -> &[Mark] {
        self.by_line.get(&line).map_or(&[], Vec::as_slice)
    }

    pub fn worst(&self, line: usize) -> Option<Severity> {
        self.on_line(line).iter().map(|mark| mark.severity).min()
    }

    /// The worst diagnostic that starts or sits on `line`.
    pub fn first_on(&self, line: usize) -> Option<&Diagnostic> {
        self.on_line(line)
            .iter()
            .min_by_key(|mark| (mark.severity, mark.start))
            .and_then(|mark| self.diagnostics.get(mark.index))
    }

    /// Errors and warnings in the file.
    pub fn counts(&self) -> (usize, usize) {
        self.diagnostics
            .iter()
            .fold((0, 0), |(errors, warnings), d| match d.severity {
                Severity::Error => (errors + 1, warnings),
                Severity::Warning => (errors, warnings + 1),
                _ => (errors, warnings),
            })
    }
}

/// Where each diagnostic falls on the text as it is now. Hints (faded code
/// in other editors) are left out.
pub(crate) fn marks(
    buffer: &EditBuffer,
    diagnostics: Arc<Vec<Diagnostic>>,
    encoding: Encoding,
) -> Marks {
    let mut by_line: BTreeMap<usize, Vec<Mark>> = BTreeMap::new();
    let lines = buffer.line_count();
    for (index, diagnostic) in diagnostics.iter().enumerate() {
        if diagnostic.severity == Severity::Hint || lines == 0 {
            continue;
        }
        let first = (diagnostic.range.start.line as usize).min(lines - 1);
        let last = (diagnostic.range.end.line as usize).clamp(first, lines - 1);
        for line in first..=last {
            let text = buffer.line(line);
            let mut start = if line == first {
                byte_of(text, diagnostic.range.start.character, encoding)
            } else {
                0
            };
            let mut end = if line == last && diagnostic.range.end.line as usize == line {
                byte_of(text, diagnostic.range.end.character, encoding)
            } else {
                text.len()
            };
            end = end.max(start);
            // An empty stretch (a missing `;`) still marks one character.
            if start == end && first == last {
                if let Some(ch) = text[end..].chars().next() {
                    end += ch.len_utf8();
                } else if let Some(ch) = text[..start].chars().next_back() {
                    start -= ch.len_utf8();
                }
            }
            by_line.entry(line).or_default().push(Mark {
                start,
                end,
                severity: diagnostic.severity,
                index,
            });
        }
    }
    Marks {
        diagnostics,
        by_line,
    }
}

pub(crate) struct LspLayer {
    pub root: String,
    pub language: Language,
    pub hub: Entity<LspHub>,
    /// Worked out at each frame from the server's latest word.
    pub marks: Rc<Marks>,
    /// The crashed server's log, open over the strip.
    pub log_open: bool,
    /// The pointer's card and ⌘ link.
    pub pointer: super::lsp_hover::Pointer,
    /// The completion menu and its questions.
    pub completing: super::lsp_complete::Completing,
    /// The hub's re-reads from disk seen so far.
    disk_reads: u64,
    _observe: Subscription,
    _release: Subscription,
    _sync: Option<Task<()>>,
}

impl FileView {
    /// The file is the task's (at `root`): its language's server checks it.
    pub fn with_lsp(mut self, root: String, cx: &mut Context<Self>) -> Self {
        let Some(language) = Language::of_path(&self.path) else {
            return self;
        };
        if self.buffer.text().len() > MAX_TEXT {
            return self;
        }
        let hub = crate::data::lsp::hub(cx);
        let path = self.path.clone();
        hub.update(cx, |hub, cx| hub.open(&root, &path, self.buffer.text(), cx));
        let disk_reads = hub.read(cx).disk_reads();
        let observe = cx.observe(&hub, |view, hub, cx| {
            view.follow_disk(&hub, cx);
            cx.notify()
        });
        let release = {
            let (root, hub) = (root.clone(), hub.downgrade());
            cx.on_release(move |view: &mut FileView, cx: &mut App| {
                let path = view.path.clone();
                let _ = hub.update(cx, |hub, cx| hub.close(&root, &path, cx));
            })
        };
        self.lsp = Some(LspLayer {
            root,
            language,
            hub,
            marks: Rc::default(),
            log_open: false,
            pointer: Default::default(),
            completing: Default::default(),
            disk_reads,
            _observe: observe,
            _release: release,
            _sync: None,
        });
        self
    }

    /// An agent changed the file on disk and the hub re-read it: a tab with
    /// no unsaved edit shows the new text.
    fn follow_disk(&mut self, hub: &Entity<LspHub>, cx: &mut Context<Self>) {
        let reads = hub.read(cx).disk_reads();
        let Some(layer) = self.lsp.as_mut().filter(|layer| layer.disk_reads != reads) else {
            return;
        };
        layer.disk_reads = reads;
        let root = layer.root.clone();
        if self.is_dirty() {
            return;
        }
        let disk = hub
            .read(cx)
            .disk_text(&root, &self.path)
            .map(str::to_string);
        if let Some(disk) = disk.filter(|disk| disk != self.buffer.text()) {
            self.take_disk(disk, cx);
        }
    }

    /// After an edit: the server gets the text once typing pauses.
    pub(crate) fn lsp_edited(&mut self, cx: &mut Context<Self>) {
        self.hide_card(cx);
        let Some(layer) = self.lsp.as_mut() else {
            return;
        };
        layer._sync = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SYNC_AFTER).await;
            let _ = this.update(cx, |view, cx| view.lsp_sync(cx));
        }));
    }

    /// Sends the text now (a pause, or a save).
    pub(crate) fn lsp_sync(&mut self, cx: &mut Context<Self>) {
        let Some(layer) = self.lsp.as_mut() else {
            return;
        };
        layer._sync = None;
        let (root, path, hub) = (layer.root.clone(), self.path.clone(), layer.hub.clone());
        let text = self.buffer.text().to_string();
        hub.update(cx, |hub, _| hub.change(&root, &path, &text));
    }

    pub(crate) fn lsp_saved(&mut self, cx: &mut Context<Self>) {
        self.lsp_sync(cx);
        if let Some(layer) = self.lsp.as_ref() {
            let (root, path, hub) = (layer.root.clone(), self.path.clone(), layer.hub.clone());
            hub.update(cx, |hub, _| hub.saved(&root, &path));
        }
    }

    /// The marks for this frame.
    pub(crate) fn refresh_marks(&mut self, cx: &App) {
        let Some(layer) = self.lsp.as_ref() else {
            return;
        };
        let found = layer.hub.read(cx).diagnostics(&layer.root, &self.path);
        let marks = match found {
            Some((diagnostics, encoding)) => marks(&self.buffer, diagnostics, encoding),
            None => Marks::default(),
        };
        if let Some(layer) = self.lsp.as_mut() {
            layer.marks = Rc::new(marks);
        }
    }

    /// F8 / ⇧F8: the caret to the next (previous) problem, round the file.
    pub(crate) fn go_to_problem(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(layer) = self.lsp.as_ref() else {
            return;
        };
        let starts: Vec<usize> = layer
            .marks
            .by_line
            .iter()
            .flat_map(|(line, marks)| {
                let base = self.buffer.line_start(*line);
                marks.iter().map(move |mark| base + mark.start)
            })
            .collect();
        let cursor = self.buffer.cursor();
        let target = if forward {
            starts
                .iter()
                .copied()
                .filter(|at| *at > cursor)
                .min()
                .or_else(|| starts.iter().copied().min())
        } else {
            starts
                .iter()
                .copied()
                .filter(|at| *at < cursor)
                .max()
                .or_else(|| starts.iter().copied().max())
        };
        if let Some(at) = target {
            self.buffer.go(at, false);
            self.goal_column = None;
            self.moved(cx);
        }
    }

    /// A mark on the scroll bar: its line.
    pub(crate) fn go_to_line(&mut self, line: usize, cx: &mut Context<Self>) {
        let first = self
            .lsp
            .as_ref()
            .and_then(|layer| layer.marks.on_line(line).first().map(|mark| mark.start))
            .unwrap_or(0);
        let at = self.buffer.line_start(line) + first;
        self.buffer.go(at, false);
        self.goal_column = None;
        self.moved(cx);
    }
}
