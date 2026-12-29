//! Drawing on an image in the field before it goes: the pencil on its
//! thumbnail opens `ImageAnnotator`; "Pronto" puts the flattened copy where
//! the image was in the prompt and adds the numbers' notes at the end of the
//! field as a list ("Na imagem: 1. … 2. …"), still editable. The pencil on a
//! drawn copy opens the original again with its marks, and "Pronto" then
//! swaps the list instead of adding a second one. Only images not yet sent
//! can be drawn on.

mod editor;
mod flatten;
pub(crate) mod marks;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use gpui::{AppContext, Context, Window};

pub use editor::{AnnotatorEvent, ImageAnnotator};

use super::Composer;
use crate::i18n::Translate;
use crate::ui::text_area::Chip;
use marks::Mark;

/// What a drawn copy in the field came from.
#[derive(Clone)]
pub(crate) struct Annotated {
    original: PathBuf,
    marks: Vec<Mark>,
    notes: Vec<(usize, String)>,
    /// The list it added to the field, to swap on the next round.
    list: Option<String>,
}

impl Composer {
    /// The image whose chip holds `stored` (read from `file`) opens to draw on;
    /// a copy drawn here opens its original with the marks it got.
    pub(crate) fn open_annotator(
        &mut self,
        stored: String,
        file: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let earlier = self
            .annotated
            .get(&stored)
            .filter(|earlier| earlier.original.exists())
            .cloned();
        let source = earlier
            .as_ref()
            .map_or(file, |earlier| earlier.original.clone());
        let Some(natural) = ImageAnnotator::readable(&source) else {
            return;
        };
        let original = source.clone();
        let floating = self.quick || self.float;
        let editor = cx.new(|cx| {
            let mut editor = ImageAnnotator::new(source, natural, cx);
            editor.dimmed = !floating;
            match &earlier {
                Some(earlier) => {
                    editor.with_marks(earlier.marks.clone(), &earlier.notes, window, cx)
                }
                None => editor,
            }
        });
        let list = earlier.and_then(|earlier| earlier.list);
        let events = cx.subscribe_in(&editor, window, move |composer, _, event, window, cx| {
            if let AnnotatorEvent::Done { path, marks, notes } = event {
                let drawn = Annotated {
                    original: original.clone(),
                    marks: marks.clone(),
                    notes: notes.clone(),
                    list: list.clone(),
                };
                composer.finish_annotation(&stored, path.clone(), drawn, window, cx);
            }
            composer.annotator = None;
            cx.notify();
        });
        self.annotator = Some((editor, events));
        cx.notify();
    }

    fn finish_annotation(
        &mut self,
        stored: &str,
        copy: PathBuf,
        mut drawn: Annotated,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chip = self.chip_for(&copy);
        let offset = self
            .input
            .read(cx)
            .chips()
            .into_iter()
            .find(|(_, chip)| matches!(chip, Chip::Image(path) if path == stored))
            .map(|(offset, _)| offset);
        if let Chip::Image(path) = &chip {
            self.annotated.remove(stored);
            self.annotated.insert(path.clone(), drawn.clone());
        }
        let copy_key = match &chip {
            Chip::Image(path) => Some(path.clone()),
            _ => None,
        };
        match offset {
            Some(offset) => self
                .input
                .update(cx, |input, cx| input.replace_chip(offset, chip, cx)),
            None => self
                .input
                .update(cx, |input, cx| input.insert_chip(chip, None, cx)),
        }
        let heading = cx.t("annotate.notesHeading");
        let list = marks::notes_list(&heading, &drawn.notes);
        let swapped = drawn.list.take().and_then(|old| {
            self.input.update(cx, |input, cx| {
                let at = input.text().rfind(&old)?;
                let range = match &list {
                    Some(_) => at..at + old.len(),
                    // No numbers left: the list goes with the blank line before it.
                    None => {
                        let lead = input.text()[..at].len()
                            - input.text()[..at].trim_end_matches('\n').len();
                        at - lead..at + old.len()
                    }
                };
                input.replace_range(range, list.as_deref().unwrap_or(""), cx);
                Some(())
            })
        });
        match &list {
            Some(list) if swapped.is_none() => {
                self.append_text(list, window, cx);
            }
            _ => self.focus(window, cx),
        }
        if let Some(entry) = copy_key.and_then(|key| self.annotated.get_mut(&key)) {
            entry.list = list;
        }
    }
}
