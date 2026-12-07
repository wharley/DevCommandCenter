//! `ImageAnnotator`: the image in the field opened to draw on before it
//! goes (T3's annotation overlay): Seta, Caixa, Número and Texto (A, B, N,
//! T), Desfazer (⌘Z), one color. Each number gets an optional note under the
//! image; "Pronto" saves a flattened copy and hands back the notes, "Cancelar"
//! (or Esc) changes nothing. The marks drawn so far are shown as the same SVG
//! the copy is made from, so what is seen is what goes.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Bounds, Context, EventEmitter, FocusHandle, Focusable, FontWeight, Hsla,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels,
    RenderImage, SharedString, Subscription, Task, Window, canvas, div, img, point, prelude::*, px,
};

use super::flatten;
use super::marks::{self, At, MIN_DRAG, Mark, Sizes, Tool};
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::text_input::{TextInput, TextInputEvent};
use crate::ui::{Button, ButtonSize, ButtonVariant, Dialog, Icon};

pub enum AnnotatorEvent {
    /// The flattened copy, the marks on it and each number's note.
    Done {
        path: PathBuf,
        marks: Vec<Mark>,
        notes: Vec<(usize, String)>,
    },
    Cancel,
}

struct Note {
    n: usize,
    input: gpui::Entity<TextInput>,
    _events: Subscription,
}

struct TextDraft {
    at: At,
    input: gpui::Entity<TextInput>,
    _events: Subscription,
}

/// The marks drawn so far, rendered at the size shown.
struct Layer {
    key: (usize, u32, u32),
    image: Arc<RenderImage>,
}

pub struct ImageAnnotator {
    path: PathBuf,
    natural: (f32, f32),
    tool: Tool,
    marks: Vec<Mark>,
    /// A drag in progress, in image pixels.
    drag: Option<(At, At)>,
    notes: Vec<Note>,
    draft: Option<TextDraft>,
    /// Where the image is on screen, from the last paint.
    frame: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Image pixels per screen pixel, from the last layout.
    unit: f32,
    /// Bumped on every change to `marks`, so the layer redraws.
    version: usize,
    layer: Option<Layer>,
    focus: FocusHandle,
    saving: bool,
    failed: bool,
    _saving: Option<Task<()>>,
}

impl EventEmitter<AnnotatorEvent> for ImageAnnotator {}

impl Focusable for ImageAnnotator {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// `#rrggbb` for an SVG fill.
pub(super) fn hex(color: Hsla) -> String {
    let rgba = gpui::Rgba::from(color);
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(rgba.r),
        channel(rgba.g),
        channel(rgba.b)
    )
}

impl ImageAnnotator {
    /// The image's size in pixels, when it can be read.
    pub fn readable(path: &std::path::Path) -> Option<(f32, f32)> {
        let (width, height) = image::image_dimensions(path).ok()?;
        (width > 0 && height > 0).then_some((width as f32, height as f32))
    }

    pub fn new(path: PathBuf, natural: (f32, f32), cx: &mut Context<Self>) -> Self {
        Self {
            path,
            natural,
            tool: Tool::Arrow,
            marks: Vec::new(),
            drag: None,
            notes: Vec::new(),
            draft: None,
            frame: Rc::new(Cell::new(None)),
            unit: 1.0,
            version: 0,
            layer: None,
            focus: cx.focus_handle(),
            saving: false,
            failed: false,
            _saving: None,
        }
    }

    #[cfg(test)]
    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    #[cfg(test)]
    pub fn tool(&self) -> Tool {
        self.tool
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.version += 1;
        self.failed = false;
        cx.notify();
    }

    pub fn pick(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_draft(cx);
        self.tool = tool;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// A screen point as image pixels, kept inside the image.
    fn to_image(&self, position: gpui::Point<Pixels>) -> Option<At> {
        let frame = self.frame.get()?;
        let (width, height) = (f32::from(frame.size.width), f32::from(frame.size.height));
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let x = f32::from(position.x - frame.origin.x) / width * self.natural.0;
        let y = f32::from(position.y - frame.origin.y) / height * self.natural.1;
        Some((x.clamp(0.0, self.natural.0), y.clamp(0.0, self.natural.1)))
    }

    /// A press on the image, at `at` in image pixels.
    pub fn press_at(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.commit_draft(cx);
        match self.tool {
            Tool::Arrow | Tool::Box => self.drag = Some((at, at)),
            Tool::Number => self.place_number(at, window, cx),
            Tool::Text => self.open_draft(at, window, cx),
        }
        cx.notify();
    }

    pub fn drag_to(&mut self, at: At, cx: &mut Context<Self>) {
        if let Some((_, to)) = self.drag.as_mut() {
            *to = at;
            cx.notify();
        }
    }

    pub fn release(&mut self, cx: &mut Context<Self>) {
        let Some((from, to)) = self.drag.take() else {
            return;
        };
        let length = (to.0 - from.0).hypot(to.1 - from.1) / self.unit.max(f32::EPSILON);
        if length >= MIN_DRAG {
            self.marks.push(match self.tool {
                Tool::Box => Mark::Box { from, to },
                _ => Mark::Arrow { from, to },
            });
            self.changed(cx);
        } else {
            cx.notify();
        }
    }

    /// Opens with the marks of an earlier round, each number with its note.
    pub fn with_marks(
        mut self,
        marks: Vec<Mark>,
        notes: &[(usize, String)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        for mark in &marks {
            if let Mark::Number { n, .. } = mark {
                let text = notes
                    .iter()
                    .find(|(each, _)| each == n)
                    .map(|(_, text)| text.clone())
                    .unwrap_or_default();
                let note = self.note_for(*n, window, cx);
                note.input.update(cx, |input, cx| input.set_text(text, cx));
                self.notes.push(note);
            }
        }
        self.marks = marks;
        self.version += 1;
        self
    }

    fn place_number(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        let n = marks::next_number(&self.marks);
        self.marks.push(Mark::Number { at, n });
        let note = self.note_for(n, window, cx);
        note.input
            .update(cx, |input, cx| input.focus_and_select_all(window, cx));
        self.notes.push(note);
        self.changed(cx);
    }

    fn note_for(&self, n: usize, window: &mut Window, cx: &mut Context<Self>) -> Note {
        let placeholder = cx.t_with(
            "annotate.notePlaceholder",
            &Args::default().with("n", n.to_string()),
        );
        let input = cx.new(|cx| TextInput::new(window, cx).with_placeholder(placeholder));
        let events = cx.subscribe_in(&input, window, |editor, _, event, window, cx| {
            if matches!(event, TextInputEvent::Submitted) {
                window.focus(&editor.focus, cx);
            }
        });
        Note {
            n,
            input,
            _events: events,
        }
    }

    fn open_draft(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = cx.t("annotate.textPlaceholder");
        let input = cx.new(|cx| TextInput::new(window, cx).with_placeholder(placeholder));
        let events = cx.subscribe_in(&input, window, |editor, _, event, window, cx| match event {
            TextInputEvent::Submitted => {
                editor.commit_draft(cx);
                window.focus(&editor.focus, cx);
            }
            TextInputEvent::Cancelled => {
                editor.draft = None;
                window.focus(&editor.focus, cx);
                cx.notify();
            }
            _ => {}
        });
        input.update(cx, |input, cx| input.focus_and_select_all(window, cx));
        self.draft = Some(TextDraft {
            at,
            input,
            _events: events,
        });
    }

    /// The label being typed becomes a mark (an empty one goes away).
    fn commit_draft(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.draft.take() else {
            return;
        };
        let text = draft.input.read(cx).text().trim().to_string();
        if !text.is_empty() {
            self.marks.push(Mark::Text { at: draft.at, text });
            self.changed(cx);
        }
    }

    /// Types into the label being placed (tests).
    #[cfg(test)]
    pub fn type_label(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(draft) = &self.draft {
            draft
                .input
                .update(cx, |input, cx| input.set_text(text.to_string(), cx));
        }
    }

    /// Writes number `n`'s note (tests).
    #[cfg(test)]
    pub fn write_note(&mut self, n: usize, text: &str, cx: &mut Context<Self>) {
        if let Some(note) = self.notes.iter().find(|note| note.n == n) {
            note.input
                .update(cx, |input, cx| input.set_text(text.to_string(), cx));
        }
    }

    pub fn can_undo(&self) -> bool {
        self.draft.is_some() || !self.marks.is_empty()
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        if self.draft.take().is_some() {
            cx.notify();
            return;
        }
        if let Some(Mark::Number { n, .. }) = self.marks.pop() {
            self.notes.retain(|note| note.n != n);
        }
        self.changed(cx);
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if !self.saving {
            cx.emit(AnnotatorEvent::Cancel);
        }
    }

    /// "Pronto": with nothing drawn it is a cancel; otherwise the copy is
    /// made off the main thread.
    pub fn done(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.commit_draft(cx);
        if self.marks.is_empty() {
            cx.emit(AnnotatorEvent::Cancel);
            return;
        }
        let notes: Vec<(usize, String)> = self
            .notes
            .iter()
            .map(|note| (note.n, note.input.read(cx).text().to_string()))
            .collect();
        let (path, marks) = (self.path.clone(), self.marks.clone());
        let sizes = Sizes::at(self.unit);
        let color = hex(cx.theme().colors.accent_calm);
        self.saving = true;
        self.failed = false;
        cx.notify();
        self._saving = Some(cx.spawn(async move |this, cx| {
            let saved = cx
                .background_executor()
                .spawn(async move { flatten::save(&path, &marks, sizes, &color, "#ffffff") })
                .await;
            let _ = this.update(cx, |editor, cx| {
                editor.saving = false;
                match saved {
                    Ok(path) => cx.emit(AnnotatorEvent::Done {
                        path,
                        marks: editor.marks.clone(),
                        notes,
                    }),
                    Err(_) => {
                        editor.failed = true;
                        cx.notify();
                    }
                }
            });
        }));
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if key == "escape" {
            cx.stop_propagation();
            if self.draft.is_some() {
                self.draft = None;
                window.focus(&self.focus, cx);
                cx.notify();
            } else {
                self.cancel(cx);
            }
            return;
        }
        if key == "z" && modifiers.platform && !modifiers.shift {
            cx.stop_propagation();
            self.undo(cx);
            return;
        }
        // Single letters pick a tool only while no field takes the typing.
        if !self.focus.is_focused(window) || modifiers.modified() {
            return;
        }
        if let Some(tool) = Tool::ALL.into_iter().find(|tool| tool.key() == key) {
            cx.stop_propagation();
            self.pick(tool, window, cx);
        }
    }

    /// The marks layer, drawn again only when the marks or the size change.
    fn layer(&mut self, shown: (f32, f32), color: &str) -> Option<Arc<RenderImage>> {
        if self.marks.is_empty() {
            return None;
        }
        let key = (self.version, shown.0 as u32, shown.1 as u32);
        if let Some(layer) = self.layer.as_ref().filter(|layer| layer.key == key) {
            return Some(layer.image.clone());
        }
        let image = render_layer(&self.marks, self.natural, shown, self.unit, color)?;
        self.layer = Some(Layer {
            key,
            image: image.clone(),
        });
        Some(image)
    }
}

/// The marks at the size shown, as a frame GPUI draws (BGRA, premultiplied).
/// Room for the whole toolbar (tools, undo, cancel and done) in one row,
/// whatever the image's width.
const TOOLBAR_WIDTH: f32 = 720.0;

fn render_layer(
    marks: &[Mark],
    natural: (f32, f32),
    shown: (f32, f32),
    unit: f32,
    color: &str,
) -> Option<Arc<RenderImage>> {
    let (width, height) = (
        shown.0.round().max(1.0) as u32,
        shown.1.round().max(1.0) as u32,
    );
    let svg = marks::svg(
        marks,
        (natural.0 as u32, natural.1 as u32),
        Sizes::at(unit),
        color,
        "#ffffff",
    );
    let mut options = resvg::usvg::Options::default();
    options
        .fontdb_mut()
        .load_font_data(crate::theme::fonts::SANS_BOLD.to_vec());
    let tree = resvg::usvg::Tree::from_str(&svg, &options).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(
            width as f32 / natural.0,
            height as f32 / natural.1,
        ),
        &mut pixmap.as_mut(),
    );
    let mut pixels = pixmap.take();
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let frame = image::RgbaImage::from_raw(width, height, pixels)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(frame)])))
}

/// The drag in progress, white under the color like the finished marks.
fn paint_drag(
    tool: Tool,
    from: gpui::Point<Pixels>,
    to: gpui::Point<Pixels>,
    color: Hsla,
    window: &mut Window,
) {
    let segments: Vec<(gpui::Point<Pixels>, gpui::Point<Pixels>)> = match tool {
        Tool::Box => {
            let (a, b) = (point(to.x, from.y), point(from.x, to.y));
            vec![(from, a), (a, to), (to, b), (b, from)]
        }
        _ => {
            let mut lines = vec![(from, to)];
            let head = marks::arrow_head(
                (f32::from(from.x), f32::from(from.y)),
                (f32::from(to.x), f32::from(to.y)),
                3.5,
            );
            if let Some([left, tip, right]) = head {
                let at = |(x, y): At| point(px(x), px(y));
                lines.push((at(left), at(tip)));
                lines.push((at(right), at(tip)));
            }
            lines
        }
    };
    for (width, paint) in [(7.0, gpui::white().opacity(0.9)), (3.5, color)] {
        for (start, end) in &segments {
            let mut line = PathBuilder::stroke(px(width));
            line.move_to(*start);
            line.line_to(*end);
            if let Ok(path) = line.build() {
                window.paint_path(path, paint);
            }
        }
    }
}

impl Render for ImageAnnotator {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = &theme.colors;
        let accent = colors.accent_calm;
        let viewport = window.viewport_size();
        let notes_height = self.notes.len() as f32 * 36.0;
        let max_width = (f32::from(viewport.width) * 0.9).min(1100.0) - 24.0;
        let max_height = (f32::from(viewport.height) * 0.9 - 150.0 - notes_height).max(160.0);
        let shown = crate::screens::conversation::image::fit(self.natural, max_width, max_height);
        self.unit = self.natural.0 / shown.0;
        let layer = self.layer(shown, &hex(accent));
        let frame = self.frame.clone();
        let drag = self.drag.map(|(from, to)| {
            let scale = 1.0 / self.unit;
            (
                (from.0 * scale, from.1 * scale),
                (to.0 * scale, to.1 * scale),
            )
        });
        let tool = self.tool;

        let tools = Tool::ALL.into_iter().map(|each| {
            let chosen = each == self.tool;
            div()
                .id(SharedString::from(format!("annotate-tool-{}", each.key())))
                .debug_selector(move || format!("annotate-tool-{}", each.key()))
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(7.0))
                .text_size(px(12.5))
                .cursor_pointer()
                .map(|button| {
                    if chosen {
                        button
                            .bg(colors.popover)
                            .shadow_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.foreground)
                    } else {
                        button
                            .text_color(colors.muted_foreground)
                            .hover(|style| style.text_color(colors.foreground))
                    }
                })
                .on_click(cx.listener(move |editor, _, window, cx| editor.pick(each, window, cx)))
                .child(Icon::new(each.icon()).size(14.0))
                .child(cx.t(each.label_key()))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(colors.muted_foreground)
                        .child(each.key().to_uppercase()),
                )
        });
        let toolbar = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .gap(px(2.0))
                    .p(px(2.0))
                    .rounded(px(9.0))
                    .bg(colors.muted)
                    .children(tools),
            )
            .child(
                Button::new("annotate-undo")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .disabled(!self.can_undo() || self.saving)
                    .on_click(cx.listener(|editor, _, _, cx| editor.undo(cx)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(Icon::new("undo-2").size(14.0))
                            .child(cx.t("annotate.undo"))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(colors.muted_foreground)
                                    .child(if cfg!(target_os = "macos") {
                                        "⌘Z"
                                    } else {
                                        "Ctrl+Z"
                                    }),
                            ),
                    ),
            )
            .child(div().flex_1())
            .child(
                Button::new("annotate-cancel")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .disabled(self.saving)
                    .on_click(cx.listener(|editor, _, _, cx| editor.cancel(cx)))
                    .child(cx.t("annotate.cancel")),
            )
            .child(
                Button::new("annotate-done")
                    .size(ButtonSize::Sm)
                    .disabled(self.saving)
                    .on_click(cx.listener(|editor, _, _, cx| editor.done(cx)))
                    .child(if self.saving {
                        cx.t("annotate.saving")
                    } else {
                        cx.t("annotate.done")
                    }),
            );

        let draft = self.draft.as_ref().map(|draft| {
            let (x, y) = (draft.at.0 / self.unit, draft.at.1 / self.unit);
            let left = x.min(shown.0 - 196.0).max(0.0);
            let top = if y + 34.0 > shown.1 {
                (y - 34.0).max(0.0)
            } else {
                y
            };
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(192.0))
                .h(px(30.0))
                .px(px(8.0))
                .flex()
                .items_center()
                .rounded(px(6.0))
                .border_1()
                .border_color(accent)
                .bg(colors.popover)
                .text_size(px(13.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(draft.input.clone())
        });
        let cursor = if tool == Tool::Text {
            gpui::CursorStyle::IBeam
        } else {
            gpui::CursorStyle::Crosshair
        };
        let picture = div()
            .id("annotate-image")
            .debug_selector(|| "annotate-image".into())
            .relative()
            .flex_none()
            .w(px(shown.0))
            .h(px(shown.1))
            .rounded(theme.radius.md)
            .overflow_hidden()
            .border_1()
            .border_color(colors.border)
            .cursor(cursor)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|editor, event: &MouseDownEvent, window, cx| {
                    if let Some(at) = editor.to_image(event.position) {
                        let before = window.focused(cx);
                        editor.press_at(at, window, cx);
                        // A label or a number's note took the focus: the
                        // editor's own focus tracking must not take it back.
                        if window.focused(cx) != before {
                            window.prevent_default();
                        }
                    }
                }),
            )
            .on_mouse_move(cx.listener(|editor, event: &MouseMoveEvent, _, cx| {
                if editor.drag.is_some()
                    && let Some(at) = editor.to_image(event.position)
                {
                    editor.drag_to(at, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|editor, _: &MouseUpEvent, _, cx| editor.release(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|editor, _: &MouseUpEvent, _, cx| editor.release(cx)),
            )
            .child(img(self.path.clone()).size_full())
            .children(layer.map(|layer| div().absolute().inset_0().child(img(layer).size_full())))
            .child(
                canvas(
                    move |bounds, _, _| frame.set(Some(bounds)),
                    move |bounds, _, window, _| {
                        if let Some((from, to)) = drag {
                            let at = |(x, y): At| bounds.origin + point(px(x), px(y));
                            paint_drag(tool, at(from), at(to), accent, window);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .children(draft);

        let notes = self.notes.iter().map(|note| {
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_none()
                        .size(px(20.0))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(accent)
                        .text_color(gpui::white())
                        .text_size(px(11.0))
                        .font_weight(FontWeight::BOLD)
                        .child(note.n.to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .h(px(28.0))
                        .px(px(10.0))
                        .flex()
                        .items_center()
                        .rounded(px(7.0))
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.background)
                        .text_size(px(12.5))
                        .child(note.input.clone()),
                )
        });
        let footer = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(notes)
            .children(self.failed.then(|| {
                div()
                    .text_size(px(12.0))
                    .text_color(colors.destructive)
                    .child(cx.t("annotate.failed"))
            }))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(colors.muted_foreground)
                    .child(cx.t("annotate.hint")),
            );

        let body: AnyElement = div()
            .debug_selector(|| "annotate".into())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(toolbar)
            .child(div().flex().justify_center().child(picture))
            .child(footer)
            .into_any_element();
        Dialog::new("annotate-dialog", |_, _| {})
            .max_width(shown.0.max(TOOLBAR_WIDTH) + 24.0)
            .padding(12.0)
            .gap(0.0)
            .close_button(false)
            .initial_focus(self.focus.clone())
            .child(body)
    }
}
