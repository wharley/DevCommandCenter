//! The pointer over the text (B6): resting on a problem opens its card,
//! resting on a symbol asks the server what it is (300 ms in, gone 150 ms
//! after the pointer leaves); with ⌘ held the symbol reads as a link that
//! opens its definition.

use std::ops::Range;
use std::time::Duration;

use dcc_infra::lsp::{Diagnostic, Hover};
use gpui::{Context, Pixels, Point, Task};

use super::buffer::display_columns;
use super::{FileView, LINE};

const SHOW_AFTER: Duration = Duration::from_millis(300);
const HIDE_AFTER: Duration = Duration::from_millis(150);

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CardBody {
    Problem(Diagnostic),
    Symbol(Hover),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Card {
    /// The stretch of text it is about (bytes).
    pub at: Range<usize>,
    pub body: CardBody,
}

#[derive(Default)]
pub(crate) struct Pointer {
    pub card: Option<Card>,
    /// The pointer is over the card (it stays).
    pub in_card: bool,
    /// The symbol under the pointer while ⌘ is held.
    pub link: Option<Range<usize>>,
    /// Where the pointer was last, for ⌘ pressed without moving.
    pub last: Option<Point<Pixels>>,
    /// What the wait (or the server's answer) is for.
    target: Option<Range<usize>>,
    wait: Option<Task<()>>,
    hide: Option<Task<()>>,
    pub definition: Option<Task<()>>,
}

/// A name to ask about: letters, digits, `_` or `$`, not starting with a digit.
fn is_symbol(word: &str) -> bool {
    let mut chars = word.chars();
    chars
        .next()
        .is_some_and(|first| first.is_alphabetic() || first == '_' || first == '$')
        && chars.all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '$')
}

impl FileView {
    /// The byte under a window point, only over drawn text.
    pub(crate) fn char_under(&self, position: Point<Pixels>) -> Option<usize> {
        let geometry = self.geometry.get();
        let top = self.list.logical_scroll_top();
        let y = f32::from(position.y - geometry.bounds.top()) - super::view::TOP
            + f32::from(top.offset_in_item);
        if y < 0.0 {
            return None;
        }
        let line = super::bands::line_at_row(&self.ghosts, top.item_ix, y / LINE);
        if line >= self.buffer.line_count() {
            return None;
        }
        let x = f32::from(position.x - geometry.bounds.left()) - geometry.text_left + self.scroll_x;
        if x < 0.0 {
            return None;
        }
        let column = (x / geometry.cell.max(1.0)).floor() as usize;
        let columns = display_columns(self.buffer.line(line), self.indentation.size);
        columns
            .windows(2)
            .find(|pair| pair[0].1 <= column && column < pair[1].1)
            .map(|pair| self.buffer.line_start(line) + pair[0].0)
    }

    /// The symbol around a byte.
    pub(crate) fn symbol_at(&self, offset: usize) -> Option<Range<usize>> {
        let word = self.buffer.word_at(offset);
        is_symbol(&self.buffer.text()[word.clone()]).then_some(word)
    }

    /// The worst problem over a byte: its stretch and which it is.
    pub(crate) fn problem_at(&self, offset: usize) -> Option<(Range<usize>, Diagnostic)> {
        let layer = self.lsp.as_ref()?;
        let line = self.buffer.line_of(offset);
        let start = self.buffer.line_start(line);
        let inside = offset - start;
        let mark = layer
            .marks
            .on_line(line)
            .iter()
            .filter(|mark| mark.start <= inside && inside < mark.end)
            .min_by_key(|mark| mark.severity)?;
        let diagnostic = layer.marks.diagnostics.get(mark.index)?.clone();
        Some((start + mark.start..start + mark.end, diagnostic))
    }

    /// The pointer moved over the text (no button down).
    pub(crate) fn lsp_pointer(
        &mut self,
        position: Point<Pixels>,
        cmd: bool,
        cx: &mut Context<Self>,
    ) {
        if self.lsp.is_none() {
            return;
        }
        let under = self.char_under(position);
        let problem = under.and_then(|at| self.problem_at(at));
        let symbol = under.and_then(|at| self.symbol_at(at));
        let Some(layer) = self.lsp.as_mut() else {
            return;
        };
        let pointer = &mut layer.pointer;
        pointer.last = Some(position);
        let link = if cmd { symbol.clone() } else { None };
        if pointer.link != link {
            pointer.link = link;
            cx.notify();
        }
        // Still on what the card is about: it stays.
        if let Some(card) = &pointer.card
            && under.is_some_and(|at| card.at.contains(&at))
        {
            pointer.hide = None;
            return;
        }
        let target = problem.map(|(at, _)| at).or(symbol);
        if pointer.card.is_some() {
            self.hide_card_soon(cx);
        }
        let Some(layer) = self.lsp.as_mut() else {
            return;
        };
        let pointer = &mut layer.pointer;
        if pointer.target == target {
            return;
        }
        pointer.target = target.clone();
        pointer.wait = None;
        let Some(target) = target.filter(|_| !cmd) else {
            return;
        };
        pointer.wait = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOW_AFTER).await;
            let _ = this.update(cx, |view, cx| view.show_card(target, cx));
        }));
    }

    /// ⌘ pressed or let go with the pointer still.
    pub(crate) fn lsp_modifiers(&mut self, cmd: bool, cx: &mut Context<Self>) {
        let Some(last) = self.lsp.as_ref().and_then(|layer| layer.pointer.last) else {
            return;
        };
        let link = cmd
            .then(|| self.char_under(last).and_then(|at| self.symbol_at(at)))
            .flatten();
        if let Some(layer) = self.lsp.as_mut()
            && layer.pointer.link != link
        {
            layer.pointer.link = link;
            if cmd {
                layer.pointer.wait = None;
            }
            cx.notify();
        }
    }

    /// The card for `target`: its problem, or what the server says.
    pub(crate) fn show_card(&mut self, target: Range<usize>, cx: &mut Context<Self>) {
        if let Some((at, diagnostic)) = self.problem_at(target.start) {
            self.set_card(
                Card {
                    at,
                    body: CardBody::Problem(diagnostic),
                },
                cx,
            );
            return;
        }
        let Some(layer) = self.lsp.as_ref() else {
            return;
        };
        let (root, path, hub) = (layer.root.clone(), self.path.clone(), layer.hub.clone());
        let text = self.buffer.text().to_string();
        let Some(asking) = hub.update(cx, |hub, _| hub.asking(&root, &path, &text)) else {
            return;
        };
        let at = self.position_of(target.start, asking.encoding);
        let version = self.buffer.version;
        let task = cx.spawn(async move |this, cx| {
            let answer = cx
                .background_executor()
                .spawn(async move { asking.connection.hover(&asking.uri, at) })
                .await;
            let _ = this.update(cx, |view, cx| {
                let wanted = view
                    .lsp
                    .as_ref()
                    .is_some_and(|layer| layer.pointer.target.as_ref() == Some(&target));
                if let (true, Ok(Some(hover))) = (wanted && view.buffer.version == version, answer)
                {
                    view.set_card(
                        Card {
                            at: target,
                            body: CardBody::Symbol(hover),
                        },
                        cx,
                    );
                }
            });
        });
        if let Some(layer) = self.lsp.as_mut() {
            layer.pointer.wait = Some(task);
        }
    }

    pub(crate) fn set_card(&mut self, card: Card, cx: &mut Context<Self>) {
        if let Some(layer) = self.lsp.as_mut() {
            layer.pointer.target = Some(card.at.clone());
            layer.pointer.card = Some(card);
            layer.pointer.hide = None;
            cx.notify();
        }
    }

    /// Gone in a moment, unless the pointer comes back.
    pub(crate) fn hide_card_soon(&mut self, cx: &mut Context<Self>) {
        let Some(layer) = self.lsp.as_mut() else {
            return;
        };
        if layer.pointer.card.is_none() || layer.pointer.hide.is_some() {
            return;
        }
        layer.pointer.hide = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HIDE_AFTER).await;
            let _ = this.update(cx, |view, cx| {
                if view
                    .lsp
                    .as_ref()
                    .is_some_and(|layer| !layer.pointer.in_card)
                {
                    view.hide_card(cx);
                }
            });
        }));
    }

    /// Gone now (typing, a click, a scroll).
    pub(crate) fn hide_card(&mut self, cx: &mut Context<Self>) {
        let Some(layer) = self.lsp.as_mut() else {
            return;
        };
        let pointer = &mut layer.pointer;
        pointer.wait = None;
        pointer.hide = None;
        pointer.target = None;
        pointer.in_card = false;
        if pointer.card.take().is_some() {
            cx.notify();
        }
    }

    /// The pointer over the card (or off it).
    pub(crate) fn card_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if let Some(layer) = self.lsp.as_mut() {
            layer.pointer.in_card = hovered;
            if hovered {
                layer.pointer.hide = None;
            }
        }
        if !hovered {
            self.hide_card_soon(cx);
        }
    }

    /// The pointer left the editor.
    pub(crate) fn pointer_left(&mut self, cx: &mut Context<Self>) {
        if let Some(layer) = self.lsp.as_mut() {
            layer.pointer.last = None;
            layer.pointer.wait = None;
            layer.pointer.target = None;
            if layer.pointer.link.take().is_some() {
                cx.notify();
            }
        }
        self.hide_card_soon(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::is_symbol;

    #[test]
    fn only_names_are_asked_about() {
        assert!(is_symbol("useBillingStatus"));
        assert!(is_symbol("_private"));
        assert!(is_symbol("$store"));
        assert!(!is_symbol("42"));
        assert!(!is_symbol("("));
        assert!(!is_symbol(" "));
        assert!(!is_symbol(""));
    }
}
