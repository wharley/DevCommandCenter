//! Completing as you type (B6): after a `.` or two letters of a name (a
//! 50 ms pause), or on ⌃Space, the server lists what fits; the menu narrows
//! as typing goes on. ↑↓ choose, Tab or Enter take the item (with the
//! import the server adds), Esc closes. Moving off the name closes it too.

use std::time::Duration;

use dcc_infra::lsp::{CompletionItem, Encoding, Position, Trigger, byte_of};
use gpui::{App, Context, KeyBinding, ScrollStrategy, Task, UniformListScrollHandle, actions};

use super::FileView;
use super::complete_rank::{Shown, is_name_char, name_start, rank};
use super::lines::{Change, Edit};
use crate::i18n::Translate;

actions!(code_editor_complete, [ShowCompletions]);

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        "ctrl-space",
        ShowCompletions,
        Some(super::keys::CONTEXT),
    )]);
}

/// The pause in typing before the server is asked.
const ASK_AFTER: Duration = Duration::from_millis(50);
/// The pause on an item before its documentation is asked for.
const RESOLVE_AFTER: Duration = Duration::from_millis(40);

/// The open menu.
pub(crate) struct Menu {
    /// Where the name being completed starts (bytes).
    pub start: usize,
    pub items: Vec<CompletionItem>,
    pub incomplete: bool,
    pub encoding: Encoding,
    /// The items that fit what is typed, best first.
    pub shown: Vec<Shown>,
    /// Which of `shown`.
    pub selected: usize,
    /// What `shown` was worked out for.
    typed: String,
    pub scroll: UniformListScrollHandle,
}

impl Menu {
    pub fn selected_item(&self) -> Option<&CompletionItem> {
        self.shown
            .get(self.selected)
            .and_then(|shown| self.items.get(shown.index))
    }

    fn narrow(&mut self, typed: &str) {
        self.typed = typed.to_string();
        self.shown = rank(&self.items, typed);
        self.selected = if typed.is_empty() {
            self.shown
                .iter()
                .position(|shown| self.items[shown.index].preselect)
                .unwrap_or(0)
        } else {
            0
        };
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Nearest);
    }
}

#[derive(Default)]
pub(crate) struct Completing {
    pub menu: Option<Menu>,
    /// A question on its way, for the name starting here.
    pending: Option<usize>,
    ask: Option<Task<()>>,
    resolve: Option<Task<()>>,
}

/// The menu's keys, taken from the editor's while it is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuKey {
    Up,
    Down,
    Accept,
    Close,
}

/// The byte a server's position names in `text` as it is now.
fn offset_of(view: &FileView, at: Position, encoding: Encoding) -> usize {
    let lines = view.buffer.line_count();
    if at.line as usize >= lines {
        return view.buffer.text().len();
    }
    let line = at.line as usize;
    view.buffer.line_start(line) + byte_of(view.buffer.line(line), at.character, encoding)
}

impl FileView {
    fn completing(&mut self) -> Option<&mut Completing> {
        self.lsp.as_mut().map(|layer| &mut layer.completing)
    }

    pub(crate) fn completion_menu_open(&self) -> bool {
        self.lsp
            .as_ref()
            .is_some_and(|layer| layer.completing.menu.is_some())
    }

    /// Text came in from typing: maybe ask what could follow.
    pub(crate) fn completion_typed(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.lsp.is_none() || !self.buffer.selection.is_empty() {
            return;
        }
        let mut chars = text.chars();
        let (Some(ch), None) = (chars.next(), chars.next()) else {
            return;
        };
        let caret = self.buffer.cursor();
        let before = self.buffer.text()[..caret].chars().rev().nth(1);
        if ch == '.' || (ch == ':' && before == Some(':')) {
            return self.ask_completion(Trigger::Character(ch), caret, ASK_AFTER, false, cx);
        }
        if !is_name_char(ch) {
            return;
        }
        let start = name_start(self.buffer.text(), caret);
        let name = &self.buffer.text()[start..caret];
        let opened = self.lsp.as_ref().is_some_and(|layer| {
            layer.completing.menu.is_some() || layer.completing.pending == Some(start)
        });
        if opened || name.chars().count() < 2 || name.starts_with(|ch: char| ch.is_ascii_digit()) {
            return;
        }
        self.ask_completion(Trigger::Invoked, start, ASK_AFTER, false, cx);
    }

    /// ⌃Space: what fits at the caret, now.
    pub(crate) fn show_completions(&mut self, cx: &mut Context<Self>) {
        if self.lsp.is_none() || self.read_only {
            return;
        }
        self.close_completion(cx);
        let caret = self.buffer.cursor();
        self.buffer.go(caret, false);
        let start = name_start(self.buffer.text(), caret);
        self.ask_completion(Trigger::Invoked, start, Duration::ZERO, true, cx);
    }

    /// The caret moved or the text changed: the menu follows the name,
    /// or closes once the caret leaves it.
    pub(crate) fn completion_follow(&mut self, cx: &mut Context<Self>) {
        let Some(completing) = self.lsp.as_ref().map(|layer| &layer.completing) else {
            return;
        };
        let Some(start) = completing
            .menu
            .as_ref()
            .map(|menu| menu.start)
            .or(completing.pending)
        else {
            return;
        };
        let caret = self.buffer.cursor();
        let text = self.buffer.text();
        let off_the_name = !self.buffer.selection.is_empty()
            || caret < start
            || start > text.len()
            || !text[start..caret].chars().all(is_name_char);
        if off_the_name {
            return self.close_completion(cx);
        }
        let typed = text[start..caret].to_string();
        let Some(menu) = self.completing().and_then(|c| c.menu.as_mut()) else {
            return;
        };
        if menu.typed == typed {
            return;
        }
        menu.narrow(&typed);
        let (incomplete, empty) = (menu.incomplete, menu.shown.is_empty());
        if incomplete {
            self.ask_completion(Trigger::Incomplete, start, ASK_AFTER, false, cx);
        } else if empty {
            return self.close_completion(cx);
        }
        self.resolve_selected(cx);
        cx.notify();
    }

    pub(crate) fn close_completion(&mut self, cx: &mut Context<Self>) {
        let Some(completing) = self.completing() else {
            return;
        };
        completing.pending = None;
        completing.ask = None;
        completing.resolve = None;
        if completing.menu.take().is_some() {
            cx.notify();
        }
    }

    /// A key while the menu is open; `false` leaves it to the editor.
    pub(crate) fn menu_key(&mut self, key: MenuKey, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.completing().and_then(|c| c.menu.as_mut()) else {
            return false;
        };
        let count = menu.shown.len().max(1);
        match key {
            MenuKey::Up | MenuKey::Down => {
                menu.selected = if key == MenuKey::Up {
                    (menu.selected + count - 1) % count
                } else {
                    (menu.selected + 1) % count
                };
                menu.scroll
                    .scroll_to_item(menu.selected, ScrollStrategy::Nearest);
                self.resolve_selected(cx);
                cx.notify();
            }
            MenuKey::Accept => {
                let selected = menu.selected;
                self.accept_completion(selected, cx);
            }
            MenuKey::Close => self.close_completion(cx),
        }
        true
    }

    /// Asks after `after`, for the name starting at `start`; asked by hand
    /// (⌃Space), an empty answer says so.
    fn ask_completion(
        &mut self,
        trigger: Trigger,
        start: usize,
        after: Duration,
        manual: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(completing) = self.completing() else {
            return;
        };
        completing.pending = Some(start);
        completing.ask = Some(cx.spawn(async move |this, cx| {
            if !after.is_zero() {
                cx.background_executor().timer(after).await;
            }
            let Ok(Some((asking, at))) = this.update(cx, |view, cx| {
                let layer = view.lsp.as_ref()?;
                let (root, path, hub) = (layer.root.clone(), view.path.clone(), layer.hub.clone());
                let text = view.buffer.text().to_string();
                let asking = hub.update(cx, |hub, _| hub.asking(&root, &path, &text))?;
                let at = view.position_of(view.buffer.cursor(), asking.encoding);
                Some((asking, at))
            }) else {
                let _ = this.update(cx, |view, _| {
                    if let Some(completing) = view.completing() {
                        completing.pending = None;
                    }
                });
                return;
            };
            let encoding = asking.encoding;
            let answer = cx
                .background_executor()
                .spawn(async move { asking.connection.completion(&asking.uri, at, trigger) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.completions_came(start, answer, encoding, manual, cx)
            });
        }));
    }

    fn completions_came(
        &mut self,
        start: usize,
        answer: Result<dcc_infra::lsp::Completions, String>,
        encoding: Encoding,
        manual: bool,
        cx: &mut Context<Self>,
    ) {
        let (list, failed) = match answer {
            Ok(list) => (list, None),
            Err(error) => (Default::default(), Some(error)),
        };
        let caret = self.buffer.cursor();
        let Some(completing) = self.completing() else {
            return;
        };
        if completing.pending != Some(start) {
            return;
        }
        completing.pending = None;
        let scroll = completing
            .menu
            .take()
            .map(|menu| menu.scroll)
            .unwrap_or_default();
        let mut menu = Menu {
            start,
            items: list.items,
            incomplete: list.incomplete,
            encoding,
            shown: Vec::new(),
            selected: 0,
            typed: String::new(),
            scroll,
        };
        let typed = self.buffer.text()[start..caret.max(start)].to_string();
        menu.narrow(&typed);
        if !menu.shown.is_empty() {
            if let Some(completing) = self.completing() {
                completing.menu = Some(menu);
            }
            self.resolve_selected(cx);
        } else if manual {
            // By hand, the server's own error is worth showing.
            match failed {
                Some(error) => crate::ui::Toaster::info(error, cx),
                None => crate::ui::Toaster::info(cx.t("fileView.lsp.complete.nothing"), cx),
            }
        }
        cx.notify();
    }

    /// The chosen item's documentation, once the choice rests.
    fn resolve_selected(&mut self, cx: &mut Context<Self>) {
        let Some(layer) = self.lsp.as_ref() else {
            return;
        };
        let Some(item) = layer
            .completing
            .menu
            .as_ref()
            .and_then(Menu::selected_item)
            .filter(|item| item.needs_resolve())
            .cloned()
        else {
            return;
        };
        let (root, path, hub) = (layer.root.clone(), self.path.clone(), layer.hub.clone());
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RESOLVE_AFTER).await;
            let Ok(Some(asking)) = this.update(cx, |view, cx| {
                let text = view.buffer.text().to_string();
                hub.update(cx, |hub, _| hub.asking(&root, &path, &text))
            }) else {
                return;
            };
            let asked = item.clone();
            let answer = cx
                .background_executor()
                .spawn(async move { asking.connection.resolve_completion(&asked) })
                .await;
            let Ok(resolved) = answer else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                let Some(menu) = view.completing().and_then(|c| c.menu.as_mut()) else {
                    return;
                };
                if let Some(found) = menu
                    .items
                    .iter_mut()
                    .find(|found| found.raw == item.raw && !found.resolved)
                {
                    found.merge(resolved);
                    cx.notify();
                }
            });
        });
        if let Some(completing) = self.completing() {
            completing.resolve = Some(task);
        }
    }

    /// Puts the item in: its text over the typed name, the caret after it
    /// (or where a snippet puts it), and what else the server adds.
    pub(crate) fn accept_completion(&mut self, selected: usize, cx: &mut Context<Self>) {
        let Some(menu) = self.completing().and_then(|c| c.menu.take()) else {
            return;
        };
        self.close_completion(cx);
        let Some(item) = menu
            .shown
            .get(selected)
            .and_then(|shown| menu.items.get(shown.index))
            .cloned()
        else {
            return;
        };
        let caret = self.buffer.cursor();
        let start = item
            .range
            .map(|range| offset_of(self, range.start, menu.encoding))
            .filter(|at| *at <= caret && self.buffer.line_of(*at) == self.buffer.line_of(caret))
            .unwrap_or(menu.start);
        let main = Edit {
            range: start..caret,
            text: item.insert.clone(),
        };
        let inside = item.caret.unwrap_or(item.insert.len());
        let additional = self.extra_edits(&item.additional, menu.encoding, &main.range);
        let shift: isize = additional
            .iter()
            .filter(|edit| edit.range.end <= start)
            .map(|edit| edit.text.len() as isize - edit.range.len() as isize)
            .sum();
        let at = (start as isize + shift) as usize + inside;
        let mut edits = additional;
        edits.push(main);
        edits.sort_by_key(|edit| edit.range.start);
        self.apply_change(
            Change {
                edits,
                selection: at..at,
                reversed: false,
            },
            cx,
        );
        if item.needs_resolve() {
            self.late_imports(item, start, menu.encoding, cx);
        }
    }

    /// The server's other edits, those clear of the item's own.
    fn extra_edits(
        &self,
        additional: &[dcc_infra::lsp::TextEdit],
        encoding: Encoding,
        main: &std::ops::Range<usize>,
    ) -> Vec<Edit> {
        let mut edits: Vec<Edit> = additional
            .iter()
            .map(|edit| Edit {
                range: offset_of(self, edit.range.start, encoding)
                    ..offset_of(self, edit.range.end, encoding),
                text: edit.text.clone(),
            })
            .filter(|edit| edit.range.end <= main.start || edit.range.start >= main.end)
            .collect();
        edits.sort_by_key(|edit| edit.range.start);
        edits.dedup_by(|b, a| b.range.start < a.range.end);
        edits
    }

    /// Taken before its import was known: the import comes in when the
    /// server says it, if nothing was typed meanwhile.
    fn late_imports(
        &mut self,
        item: CompletionItem,
        start: usize,
        encoding: Encoding,
        cx: &mut Context<Self>,
    ) {
        let Some(layer) = self.lsp.as_ref() else {
            return;
        };
        let (root, path, hub) = (layer.root.clone(), self.path.clone(), layer.hub.clone());
        let version = self.buffer.version;
        let task = cx.spawn(async move |this, cx| {
            let Ok(Some(asking)) = this.update(cx, |view, cx| {
                let text = view.buffer.text().to_string();
                hub.update(cx, |hub, _| hub.asking(&root, &path, &text))
            }) else {
                return;
            };
            let answer = cx
                .background_executor()
                .spawn(async move { asking.connection.resolve_completion(&item) })
                .await;
            let Ok(resolved) = answer else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                if view.buffer.version != version || resolved.additional.is_empty() {
                    return;
                }
                // Only what sits before the item: its place is unchanged.
                let before = start..start;
                let edits: Vec<Edit> = view
                    .extra_edits(&resolved.additional, encoding, &before)
                    .into_iter()
                    .filter(|edit| edit.range.end <= start)
                    .collect();
                let shift: isize = edits
                    .iter()
                    .map(|edit| edit.text.len() as isize - edit.range.len() as isize)
                    .sum();
                let caret = (view.buffer.cursor() as isize + shift) as usize;
                view.apply_change(
                    Change {
                        edits,
                        selection: caret..caret,
                        reversed: false,
                    },
                    cx,
                );
            });
        });
        if let Some(completing) = self.completing() {
            completing.resolve = Some(task);
        }
    }
}
