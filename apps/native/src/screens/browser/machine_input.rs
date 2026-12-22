//! What the person does on a machine page's picture, sent there as acts:
//! the pointer and the wheel at the page's own coordinates, keys by their
//! DOM names, text as the input method composes it (accents too), and the
//! clipboard's shortcuts with this Mac's clipboard.

use std::ops::Range;

use gpui::{
    Bounds, ClipboardItem, Context, Div, EntityInputHandler, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollWheelEvent, Stateful,
    UTF16Selection, Window, prelude::*,
};
use serde_json::{Value, json};

use super::surface::BrowserSurface;

/// DevTools' modifier bits: Alt 1, Ctrl 2, Meta 4, Shift 8.
pub fn modifier_bits(modifiers: &Modifiers) -> u32 {
    (modifiers.alt as u32)
        | ((modifiers.control as u32) << 1)
        | ((modifiers.platform as u32) << 2)
        | ((modifiers.shift as u32) << 3)
}

/// A GPUI key as the DOM names it; text keys come through the input method.
pub fn named_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "enter" => "Enter",
        "tab" => "Tab",
        "escape" => "Escape",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        _ => return None,
    })
}

/// What a keystroke on the page is.
#[derive(Debug, PartialEq)]
pub enum KeyAct {
    /// ⌘V: this Mac's clipboard goes in as text.
    Paste,
    /// ⌘C / ⌘X: what is selected comes to this Mac's clipboard (⌘X also
    /// cuts it there).
    Copy {
        cut: bool,
    },
    Key {
        key: String,
        modifiers: u32,
    },
    /// The app's own (⌘W, ⌘L…), or text for the input method.
    None,
}

pub fn key_act(keystroke: &Keystroke) -> KeyAct {
    let modifiers = &keystroke.modifiers;
    let bits = modifier_bits(modifiers);
    if let Some(key) = named_key(&keystroke.key) {
        return KeyAct::Key {
            key: key.into(),
            modifiers: bits,
        };
    }
    if modifiers.platform {
        return match keystroke.key.as_str() {
            "v" if !modifiers.shift => KeyAct::Paste,
            "c" => KeyAct::Copy { cut: false },
            "x" => KeyAct::Copy { cut: true },
            "a" | "z" => KeyAct::Key {
                key: keystroke.key.clone(),
                modifiers: bits,
            },
            _ => KeyAct::None,
        };
    }
    // ⌃ and ⌥ shortcuts of the page itself (⌃A in a field).
    if (modifiers.control || modifiers.alt) && keystroke.key.chars().count() == 1 {
        return KeyAct::Key {
            key: keystroke.key.clone(),
            modifiers: bits,
        };
    }
    KeyAct::None
}

fn mouse(action: &str, x: f64, y: f64, button: &str, clicks: usize, modifiers: u32) -> Value {
    json!({
        "type": "mouse", "action": action, "x": x, "y": y,
        "button": button, "clicks": clicks, "modifiers": modifiers,
    })
}

fn button_name(button: MouseButton) -> Option<&'static str> {
    match button {
        MouseButton::Left => Some("left"),
        MouseButton::Right => Some("right"),
        MouseButton::Middle => Some("middle"),
        _ => None,
    }
}

impl BrowserSurface {
    fn machine_act(&self, acts: Vec<Value>) {
        if let Some(state) = &self.machine {
            state.page.act(acts, None);
        }
    }

    fn machine_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some((x, y)), Some(button)) =
            (self.on_page(event.position), button_name(event.button))
        else {
            return;
        };
        let Some(state) = self.machine.as_mut() else {
            return;
        };
        window.focus(&state.focus, cx);
        state.select = None;
        state.pressed = Some(button);
        let act = mouse(
            "down",
            x,
            y,
            button,
            event.click_count,
            modifier_bits(&event.modifiers),
        );
        // A select answers with its options, drawn here.
        let (reply, answer) = futures::channel::oneshot::channel();
        state.page.act(vec![act], Some(reply));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(answer)) = answer.await
                && let Some(list) = super::machine_overlays::SelectList::read(&answer["select"])
            {
                let _ = this.update(cx, |surface, cx| {
                    if let Some(state) = surface.machine.as_mut() {
                        state.pressed = None;
                        state.select = Some(list);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn machine_up(&mut self, event: &MouseUpEvent) {
        let Some(state) = self.machine.as_mut() else {
            return;
        };
        let Some(button) = state.pressed.take() else {
            return;
        };
        let Some(bounds) = state.bounds else {
            return;
        };
        // Let go outside: at the nearest point of the page.
        let local = event.position - bounds.origin;
        let x = f32::from(local.x).clamp(0.0, f32::from(bounds.size.width)) as f64;
        let y = f32::from(local.y).clamp(0.0, f32::from(bounds.size.height)) as f64;
        let act = mouse("up", x, y, button, 1, modifier_bits(&event.modifiers));
        self.machine_act(vec![act]);
    }

    fn machine_move(&mut self, event: &MouseMoveEvent) {
        let Some((x, y)) = self.on_page(event.position) else {
            return;
        };
        let button = self
            .machine
            .as_ref()
            .and_then(|state| state.pressed)
            .unwrap_or("none");
        let act = mouse("move", x, y, button, 0, modifier_bits(&event.modifiers));
        self.machine_act(vec![act]);
    }

    fn machine_wheel(&mut self, event: &ScrollWheelEvent, window: &Window, cx: &mut Context<Self>) {
        let Some((x, y)) = self.on_page(event.position) else {
            return;
        };
        let delta = event.delta.pixel_delta(window.line_height());
        if let Some(state) = self.machine.as_mut()
            && state.select.take().is_some()
        {
            cx.notify();
        }
        self.machine_act(vec![json!({
            "type": "wheel", "x": x, "y": y,
            "dx": -f32::from(delta.x), "dy": -f32::from(delta.y),
            "modifiers": modifier_bits(&event.modifiers),
        })]);
    }

    /// A key that is not text; true when the page took it.
    fn machine_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let composing = self
            .machine
            .as_ref()
            .is_some_and(|state| state.composing.is_some());
        if composing {
            return false;
        }
        match key_act(keystroke) {
            KeyAct::None => false,
            KeyAct::Key { key, modifiers } => {
                if key == "Escape"
                    && let Some(state) = self.machine.as_mut()
                    && state.select.take().is_some()
                {
                    cx.notify();
                    return true;
                }
                self.machine_act(vec![
                    json!({ "type": "key", "key": key, "modifiers": modifiers }),
                ]);
                true
            }
            KeyAct::Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.machine_act(vec![json!({ "type": "text", "text": text })]);
                }
                true
            }
            KeyAct::Copy { cut } => {
                let Some(state) = &self.machine else {
                    return false;
                };
                let mut acts = vec![json!({ "type": "copy" })];
                if cut {
                    acts.push(json!({ "type": "key", "key": "x", "modifiers": 4 }));
                }
                let (reply, answer) = futures::channel::oneshot::channel();
                state.page.act(acts, Some(reply));
                cx.spawn(async move |_, cx| {
                    if let Ok(Ok(answer)) = answer.await
                        && let Some(copied) =
                            answer["copied"].as_str().filter(|text| !text.is_empty())
                    {
                        let copied = copied.to_string();
                        let _ = cx
                            .update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(copied)));
                    }
                })
                .detach();
                true
            }
        }
    }

    pub(super) fn with_machine_input(
        &self,
        base: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut base = base;
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            base = base
                .on_mouse_down(
                    button,
                    cx.listener(|surface, event: &MouseDownEvent, window, cx| {
                        surface.machine_down(event, window, cx)
                    }),
                )
                .on_mouse_up(
                    button,
                    cx.listener(|surface, event: &MouseUpEvent, _, _| surface.machine_up(event)),
                )
                .on_mouse_up_out(
                    button,
                    cx.listener(|surface, event: &MouseUpEvent, _, _| surface.machine_up(event)),
                );
        }
        base.on_mouse_move(
            cx.listener(|surface, event: &MouseMoveEvent, _, _| surface.machine_move(event)),
        )
        .on_scroll_wheel(
            cx.listener(|surface, event: &ScrollWheelEvent, window, cx| {
                surface.machine_wheel(event, window, cx)
            }),
        )
        .on_key_down(cx.listener(|surface, event: &gpui::KeyDownEvent, _, cx| {
            if surface.machine_key(&event.keystroke, cx) {
                cx.stop_propagation();
            }
        }))
    }
}

/// Text from the input method: one character is a key press on the page
/// (its keydown handlers hear it); a composition goes in at once.
impl EntityInputHandler for BrowserSurface {
    fn text_for_range(
        &mut self,
        _range: Range<usize>,
        _actual: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let marked = self.machine.as_ref()?.composing.as_ref()?;
        let end = marked.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let marked = self.machine.as_ref()?.composing.as_ref()?;
        Some(0..marked.encode_utf16().count())
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        if let Some(state) = self.machine.as_mut() {
            state.composing = None;
        }
    }

    fn replace_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        let Some(state) = self.machine.as_mut() else {
            return;
        };
        let composed = state.composing.take().is_some();
        if text.is_empty() {
            return;
        }
        let act = if !composed && text.chars().count() == 1 {
            json!({ "type": "key", "key": text, "modifiers": 0 })
        } else {
            json!({ "type": "text", "text": text })
        };
        state.page.act(vec![act], None);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _selected: Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        if let Some(state) = self.machine.as_mut() {
            state.composing = Some(text.to_string());
        }
    }

    fn bounds_for_range(
        &mut self,
        _range: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(text: &str) -> KeyAct {
        key_act(&Keystroke::parse(text).unwrap())
    }

    #[test]
    fn keys_go_by_their_dom_names_and_the_clipboard_stays_on_this_mac() {
        assert_eq!(
            act("enter"),
            KeyAct::Key {
                key: "Enter".into(),
                modifiers: 0
            }
        );
        assert_eq!(
            act("shift-tab"),
            KeyAct::Key {
                key: "Tab".into(),
                modifiers: 8
            }
        );
        assert_eq!(act("cmd-v"), KeyAct::Paste);
        assert_eq!(act("cmd-x"), KeyAct::Copy { cut: true });
        assert_eq!(
            act("cmd-a"),
            KeyAct::Key {
                key: "a".into(),
                modifiers: 4
            }
        );
        assert_eq!(act("cmd-w"), KeyAct::None, "the app's");
        assert_eq!(act("a"), KeyAct::None, "text comes as text");
        assert_eq!(
            act("ctrl-a"),
            KeyAct::Key {
                key: "a".into(),
                modifiers: 2
            }
        );
    }
}
