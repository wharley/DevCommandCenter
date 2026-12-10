//! A reply that is still arriving gets one slot of parsed markdown, replaced
//! as it grows. In the per-text cache every partial version stayed parsed
//! until the task changed: a long answer left dozens of copies of itself.
//! Only the finished text goes to that cache.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use crate::markdown::Block;

#[derive(Default)]
pub(super) struct StreamingMarkdown(RefCell<HashMap<String, (u64, Rc<Vec<Block>>)>>);

impl StreamingMarkdown {
    /// `text` parsed, reused while the message keeps the same text.
    pub(super) fn blocks(
        &self,
        id: &str,
        text: &str,
        parse: impl FnOnce(&str) -> Vec<Block>,
    ) -> Rc<Vec<Block>> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut hasher);
        let key = hasher.finish();
        let mut slots = self.0.borrow_mut();
        if let Some((seen, blocks)) = slots.get(id)
            && *seen == key
        {
            return blocks.clone();
        }
        let blocks = Rc::new(parse(text));
        slots.insert(id.to_string(), (key, blocks.clone()));
        blocks
    }

    /// The message finished: its slot goes.
    pub(super) fn finish(&self, id: &str) {
        if !self.0.borrow().is_empty() {
            self.0.borrow_mut().remove(id);
        }
    }

    pub(super) fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.0.borrow().len()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn a_growing_reply_keeps_one_parse_and_parses_only_new_text() {
        let slots = StreamingMarkdown::default();
        let parses = Cell::new(0);
        let parse = |text: &str| {
            parses.set(parses.get() + 1);
            crate::markdown::parse(text)
        };
        let first = slots.blocks("a1", "Olá", parse);
        let again = slots.blocks("a1", "Olá", parse);
        assert!(Rc::ptr_eq(&first, &again));
        assert_eq!(parses.get(), 1);

        let grown = slots.blocks("a1", "Olá, **mundo**", parse);
        assert_eq!(parses.get(), 2);
        assert_eq!(*grown, crate::markdown::parse("Olá, **mundo**"));
        assert_eq!(slots.len(), 1);

        slots.blocks("a2", "outra", parse);
        assert_eq!(slots.len(), 2);
        slots.finish("a1");
        assert_eq!(slots.len(), 1);
        slots.clear();
        assert_eq!(slots.len(), 0);
    }
}
