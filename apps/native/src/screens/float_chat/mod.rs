//! A task's conversation floating over the other apps
//! (`docs/mockups/quick-composer.html`, local): what the quick composer
//! becomes once its task is on its way. The conversation is the app's own,
//! drawn compact; this is the card around it, saying which task it is and
//! how it goes. Closing it never stops the agent.

mod header;
#[cfg(test)]
mod tests;

use gpui::{
    AppContext, Context, Entity, FocusHandle, IntoElement, KeyDownEvent, Render, SharedString,
    Subscription, Window, div, prelude::*, px,
};

use crate::data::foreground;
use crate::data::quick_composer::Launch;
use crate::data::task_place::TaskPlace;
use crate::screens::conversation::{ConversationEvent, ConversationView};
use crate::theme::ActiveTheme;
use crate::ui::Toaster;
use crate::ui::text_area::{Cancel, SubmitNow};

const CARD: (f32, f32) = (440.0, 560.0);
/// The see-through window around the card holds its shadow; the same as
/// the quick composer's, whose top edge it keeps.
const SIDE: f32 = 48.0;
const TOP: f32 = 32.0;
const BOTTOM: f32 = 68.0;

pub const WIDTH: f32 = CARD.0 + 2.0 * SIDE;
pub const HEIGHT: f32 = TOP + CARD.1 + BOTTOM;

/// The task it opens on, and what is known of it before the first reading.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seed {
    pub task: String,
    pub session: Option<String>,
    /// The paired machine it runs on; none for this computer.
    pub machine: Option<String>,
    pub title: String,
    pub project: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub prompt: Option<String>,
}

impl Seed {
    /// The task a launch just started, in `project` (its shown name).
    pub fn of(launch: &Launch, project: String) -> Self {
        Self {
            task: launch.workspace_id.clone().unwrap_or_default(),
            session: launch.session_id.clone(),
            machine: launch.request.machine.clone(),
            title: launch.request.task_name(),
            project,
            provider: Some(launch.request.provider_id.clone()),
            model: Some(launch.request.model_id.clone()),
            prompt: Some(launch.request.turn.raw_prompt.clone()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FloatChatEvent {
    Close,
    /// The main window, on this task; on its changes when asked.
    OpenMain {
        changes: bool,
    },
}

pub struct FloatChat {
    pub seed: Seed,
    pub(crate) conversation: Entity<ConversationView>,
    focus: FocusHandle,
    _events: Subscription,
    _changes: Subscription,
    _released: Subscription,
}

impl gpui::EventEmitter<FloatChatEvent> for FloatChat {}

impl FloatChat {
    pub fn new(seed: Seed, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Its machine is known here before the task list reads the task.
        if let Some(machine) = &seed.machine {
            TaskPlace::learn(&seed.task, seed.session.as_deref(), machine);
        }
        let id = window.window_handle().window_id();
        foreground::float(id, seed.task.clone(), cx);
        let released = cx.on_release(move |_, cx| foreground::unfloat(id, cx));
        let conversation = cx.new(|cx| {
            let mut view = ConversationView::new(window, cx);
            view.float(seed.prompt.clone().map(SharedString::from), cx);
            if !cfg!(test) {
                view.open(&seed.task, seed.session.clone(), cx);
            }
            view.focus_composer_soon(cx);
            view
        });
        let events = cx.subscribe(&conversation, |_, _, event, cx| {
            cx.emit(FloatChatEvent::OpenMain {
                changes: matches!(
                    event,
                    ConversationEvent::SeeChanges | ConversationEvent::ReviewDelegation { .. }
                ),
            });
        });
        // The header tells the conversation's state.
        let changes = cx.observe(&conversation, |_, _, cx| cx.notify());
        Self {
            seed,
            conversation,
            focus: cx.focus_handle(),
            _events: events,
            _changes: changes,
            _released: released,
        }
    }

    /// The conversation on screen, for the main window to open.
    pub fn shown_session(&self, cx: &gpui::App) -> Option<String> {
        self.conversation
            .read(cx)
            .shown_session()
            .or_else(|| self.seed.session.clone())
    }

    /// Brought forward again: ready to write.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let composer = self.conversation.read(cx).composer.clone();
        composer.update(cx, |composer, cx| composer.focus(window, cx));
    }

    /// Esc: what is open first, the window last (the draft stays).
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let composer = self.conversation.read(cx).composer.clone();
        if !composer.update(cx, |composer, cx| composer.escape(window, cx)) {
            cx.emit(FloatChatEvent::Close);
        }
    }

    /// ⌘⏎ on a permission; false leaves the key to the message.
    fn allow(&mut self, cx: &mut Context<Self>) -> bool {
        self.conversation
            .update(cx, |conversation, cx| conversation.allow_waiting(cx))
    }
}

impl Render for FloatChat {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (colors, appearance) = (theme.colors.clone(), theme.appearance);
        let card = div()
            .debug_selector(|| "float-card".into())
            .relative()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(CARD.0))
            .h(px(CARD.1))
            .rounded(px(18.0))
            .bg(colors.background)
            .text_color(colors.foreground)
            .shadow(crate::ui::floating_shadow(appearance))
            .child(self.header(cx))
            .child(self.conversation.clone());
        div()
            .id("float-chat")
            .track_focus(&self.focus)
            // Ahead of the field, which takes both keys for itself.
            .capture_action(cx.listener(|chat, _: &Cancel, window, cx| {
                cx.stop_propagation();
                chat.escape(window, cx);
            }))
            .capture_action(cx.listener(|chat, _: &SubmitNow, _, cx| {
                if chat.allow(cx) {
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|chat, event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                match key.key.as_str() {
                    "escape" => chat.escape(window, cx),
                    "enter" if key.modifiers.platform => {
                        chat.allow(cx);
                    }
                    "w" if key.modifiers.platform => cx.emit(FloatChatEvent::Close),
                    _ => {}
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(TOP))
            .child(card)
            .children(Toaster::handle(cx))
    }
}
