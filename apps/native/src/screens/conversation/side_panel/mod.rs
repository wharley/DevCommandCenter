//! "À parte" (`/btw`, ⌘⇧B): questions about the conversation asked on the
//! side while the agent keeps working. Each is a read-only conversation of
//! its own, a tab here; the task's conversation never sees it unless the
//! person brings an answer in ("Trazer para a conversa"). The desktop opens
//! and asks them; this panel reads them back (`side_questions::Reader`).

mod host;
pub(crate) use host::CMD;
pub(crate) use view::shortcut_tip;
#[cfg(test)]
mod tests;
mod view;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Task, Window,
    prelude::*,
};

use crate::data::desktop_api::{ApiError, DesktopApi};
use crate::data::loader;
use crate::data::side_questions::{self, SideQuestion};
use crate::i18n::Translate;
use crate::markdown::{Block, parse};
use crate::ui::{TextArea, TextAreaEvent, Toaster};

/// An answer's text and its parsed markdown.
type Parsed = (String, Rc<Vec<Block>>);

/// Between two reads while a side question answers, while the panel is
/// open, and while it is closed (only the header's count needs it then).
const BEAT_ANSWERING: Duration = Duration::from_millis(800);
const BEAT_OPEN: Duration = Duration::from_millis(2500);
const BEAT_CLOSED: Duration = Duration::from_secs(5);

/// The key context the panel's own shortcuts live in.
pub(crate) const CONTEXT: &str = "SidePanel";

gpui::actions!(
    side_panel,
    [
        /// ⌘⇧B: the panel opens on a new question, or closes.
        ToggleSideQuestions,
        /// ⌃Tab in the panel: the next side question.
        NextSideQuestion,
        /// ⌘↩ in the panel: the open answer goes to the conversation.
        BringSideAnswer
    ]
);

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        gpui::KeyBinding::new("cmd-shift-b", ToggleSideQuestions, None),
        gpui::KeyBinding::new("ctrl-tab", NextSideQuestion, Some(CONTEXT)),
        gpui::KeyBinding::new("cmd-enter", BringSideAnswer, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SidePanelEvent {
    /// An answer for the conversation's composer, quoted.
    Bring(String),
    /// The list or the panel changed (the header's pill).
    Changed,
}

pub struct SidePanel {
    /// The conversation the questions are about.
    parent: Option<String>,
    pub(crate) open: bool,
    /// The last frame drew it beside the thread (not over it).
    pub(crate) beside: std::cell::Cell<bool>,
    pub(crate) list: Rc<Vec<SideQuestion>>,
    /// The tab on screen; `None` is a new question.
    pub(crate) selected: Option<String>,
    /// A passage (a reply, a selection) the next question is about.
    pub(crate) quote: Option<String>,
    pub(crate) input: Entity<TextArea>,
    /// A question or a close on its way to the desktop.
    pub(crate) busy: bool,
    /// The question on its way, shown until its tab reads it back.
    pub(crate) sending: Option<String>,
    /// A side question just opened, not read back yet.
    fresh: Option<String>,
    /// The first read for this conversation has not come back yet.
    pub(crate) loading: bool,
    /// Where the calls go instead of this Mac's own API: the machine the
    /// conversation runs on.
    pub(crate) endpoint: Option<DesktopApi>,
    focus: FocusHandle,
    pub(crate) scroll: gpui::ScrollHandle,
    markdown: RefCell<HashMap<String, Parsed>>,
    wake: Option<UnboundedSender<()>>,
    _refresh: Option<Task<()>>,
    _input_events: Subscription,
}

impl EventEmitter<SidePanelEvent> for SidePanel {}

impl Focusable for SidePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SidePanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = cx.t("sideQuestion.placeholder");
        let input = cx.new(|cx| {
            TextArea::new(window, cx)
                .with_placeholder(placeholder)
                .with_max_height(160.0)
        });
        let input_events = cx.subscribe_in(
            &input,
            window,
            |panel, _, event: &TextAreaEvent, window, cx| match event {
                TextAreaEvent::Submitted => panel.ask(cx),
                TextAreaEvent::Cancelled => panel.close(window, cx),
                TextAreaEvent::Changed => cx.notify(),
                _ => {}
            },
        );
        Self {
            parent: None,
            open: false,
            beside: std::cell::Cell::new(false),
            list: Rc::default(),
            selected: None,
            quote: None,
            input,
            busy: false,
            sending: None,
            fresh: None,
            loading: false,
            endpoint: None,
            focus: cx.focus_handle(),
            scroll: gpui::ScrollHandle::new(),
            markdown: RefCell::default(),
            wake: None,
            _refresh: None,
            _input_events: input_events,
        }
    }

    /// There is a conversation to ask about.
    pub fn available(&self) -> bool {
        self.parent.is_some()
    }

    /// How many side questions the conversation has (the header's pill).
    pub fn count(&self) -> usize {
        self.list.len()
    }

    pub fn answering(&self) -> bool {
        self.list.iter().any(SideQuestion::answering)
    }

    /// Follows the conversation on screen: another one starts empty.
    pub fn set_parent(&mut self, parent: Option<String>, cx: &mut Context<Self>) {
        if parent == self.parent {
            return;
        }
        self.parent = parent;
        self.list = Rc::default();
        self.selected = None;
        self.quote = None;
        self.markdown.borrow_mut().clear();
        self.loading = self.parent.is_some();
        self.input.update(cx, |input, cx| input.set_text("", cx));
        if self.parent.is_none() {
            self.open = false;
            self.wake = None;
            self._refresh = None;
        } else if !cfg!(test) {
            // Tests feed the list themselves (`apply`): no database there.
            let (wake, woken) = unbounded();
            self.wake = Some(wake);
            self._refresh = Some(self.refresh_loop(woken, cx));
        }
        cx.emit(SidePanelEvent::Changed);
        cx.notify();
    }

    /// ⌘⇧B and the header's pill: opens on the question last looked at
    /// (a new one when there is none), or closes.
    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.close(window, cx);
        } else {
            self.show(window, cx);
        }
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.parent.is_none() {
            return;
        }
        self.open = true;
        self.focus_input(window, cx);
        self.refresh_now();
        cx.emit(SidePanelEvent::Changed);
        cx.notify();
    }

    /// Esc and ✕: the panel hides, its tabs stay.
    pub fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.open = false;
        cx.emit(SidePanelEvent::Changed);
        cx.notify();
    }

    /// Opens on a new question about `quote` (a reply, a selection); with a
    /// `prompt` (`/btw …`) it is asked at once.
    pub fn ask_about(
        &mut self,
        quote: Option<String>,
        prompt: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.parent.is_none() {
            return;
        }
        self.selected = None;
        self.quote = quote.filter(|quote| !quote.trim().is_empty());
        self.show(window, cx);
        if let Some(prompt) = prompt.filter(|prompt| !prompt.trim().is_empty()) {
            self.send(prompt, None, cx);
        }
    }

    pub(crate) fn focus_input(&self, window: &mut Window, cx: &mut App) {
        let handle = self.input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    pub(crate) fn select(
        &mut self,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = id;
        self.quote = None;
        self.scroll.scroll_to_bottom();
        self.focus_input(window, cx);
        cx.notify();
    }

    /// ⌃Tab: the next tab, the new question after the last.
    pub(crate) fn next_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.list.iter().map(|q| q.session_id.clone()).collect();
        let next = match self.selected.as_ref() {
            None => ids.first().cloned(),
            Some(id) => {
                let at = ids.iter().position(|known| known == id);
                at.and_then(|at| ids.get(at + 1)).cloned()
            }
        };
        self.select(next, window, cx);
    }

    pub(crate) fn current(&self) -> Option<&SideQuestion> {
        let id = self.selected.as_ref()?;
        self.list.iter().find(|question| &question.session_id == id)
    }

    /// Enter in the field: a new side question, or more on the open one.
    pub(crate) fn ask(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text().trim().to_string();
        if text.is_empty() || self.busy {
            return;
        }
        let side = self.current().map(|question| question.session_id.clone());
        self.send(text, side, cx);
    }

    fn send(&mut self, question: String, side: Option<String>, cx: &mut Context<Self>) {
        let Some(parent) = self.parent.clone() else {
            return;
        };
        let prompt = side_questions::with_quote(&question, self.quote.as_deref());
        let endpoint = self.endpoint.clone();
        let failure = cx.t("sideQuestion.askFailed");
        self.busy = true;
        self.sending = Some(prompt.clone());
        self.quote = None;
        self.input.update(cx, |input, cx| input.set_text("", cx));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let api = api(endpoint)?;
                    match side {
                        Some(side) => api.ask_side_question(&side, &prompt).map(|_| side),
                        None => api.start_side_question(&parent, &prompt),
                    }
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.busy = false;
                match result {
                    Ok(side) => {
                        if !side.is_empty() {
                            panel.fresh = Some(side.clone());
                            panel.selected = Some(side);
                        }
                        panel.refresh_now();
                    }
                    Err(error) => {
                        panel.sending = None;
                        panel.input.update(cx, |input, cx| {
                            if input.text().trim().is_empty() {
                                input.set_text(&question, cx)
                            }
                        });
                        report(error, failure, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// "Parar esta pergunta".
    pub(crate) fn stop(&mut self, side: String, cx: &mut Context<Self>) {
        let endpoint = self.endpoint.clone();
        let failure = cx.t("native.stopFailed");
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api(endpoint)?.abort(&side) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                if let Err(error) = result {
                    report(error, failure, cx);
                }
                panel.refresh_now();
            });
        })
        .detach();
    }

    /// "Tentar de novo": the stopped question asked again.
    pub(crate) fn retry(&mut self, side: String, prompt: String, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.quote = None;
        let endpoint = self.endpoint.clone();
        let failure = cx.t("sideQuestion.askFailed");
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api(endpoint)?.ask_side_question(&side, &prompt) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.busy = false;
                if let Err(error) = result {
                    report(error, failure, cx);
                }
                panel.refresh_now();
                cx.notify();
            });
        })
        .detach();
    }

    /// A tab's ✕: the side question and its history go.
    pub(crate) fn close_tab(&mut self, side: String, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<&String> = self.list.iter().map(|q| &q.session_id).collect();
        if self.selected.as_ref() == Some(&side) {
            let at = ids.iter().position(|id| **id == side).unwrap_or(0);
            let next = ids
                .get(at + 1)
                .or_else(|| at.checked_sub(1).and_then(|before| ids.get(before)))
                .map(|id| (*id).clone());
            self.select(next, window, cx);
        }
        let mut list = (*self.list).clone();
        list.retain(|question| question.session_id != side);
        self.list = Rc::new(list);
        cx.emit(SidePanelEvent::Changed);
        let endpoint = self.endpoint.clone();
        let failure = cx.t("sideQuestion.closeFailed");
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api(endpoint)?.close_side_question(&side) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                if let Err(error) = result {
                    report(error, failure, cx);
                }
                panel.refresh_now();
            });
        })
        .detach();
        cx.notify();
    }

    /// ⌘↩ and "Trazer para a conversa": the open answer goes to the
    /// conversation's composer.
    pub(crate) fn bring_current(&mut self, cx: &mut Context<Self>) {
        let answer = self
            .current()
            .and_then(|question| {
                question
                    .exchanges
                    .iter()
                    .rev()
                    .find(|e| !e.answer.is_empty())
            })
            .map(|exchange| exchange.answer.clone());
        if let Some(answer) = answer {
            cx.emit(SidePanelEvent::Bring(answer));
        }
    }

    pub(crate) fn bring(&mut self, answer: String, cx: &mut Context<Self>) {
        cx.emit(SidePanelEvent::Bring(answer));
    }

    /// An answer's parsed markdown, parsed again only when it changed.
    pub(crate) fn markdown(&self, id: &str, text: &str) -> Rc<Vec<Block>> {
        let mut cache = self.markdown.borrow_mut();
        if let Some((known, blocks)) = cache.get(id)
            && known == text
        {
            return blocks.clone();
        }
        let blocks = Rc::new(parse(text));
        cache.insert(id.to_string(), (text.to_string(), blocks.clone()));
        blocks
    }

    fn refresh_now(&self) {
        if let Some(wake) = &self.wake {
            let _ = wake.unbounded_send(());
        }
    }

    fn refresh_loop(&self, mut woken: UnboundedReceiver<()>, cx: &mut Context<Self>) -> Task<()> {
        let parent = self.parent.clone().unwrap_or_default();
        let mut reader = side_questions::Reader::new(&loader::database_path(), &parent);
        cx.spawn(async move |this, cx| {
            loop {
                let (back, loaded) = cx
                    .background_executor()
                    .spawn(async move {
                        let loaded = reader.read();
                        (reader, loaded)
                    })
                    .await;
                reader = back;
                let Ok(beat) = this.update(cx, |panel, cx| {
                    match loaded {
                        Ok(list) => panel.apply(list, cx),
                        Err(error) => eprintln!("[dcc-native] side questions: {error:#}"),
                    }
                    if panel.open && panel.answering() {
                        BEAT_ANSWERING
                    } else if panel.open {
                        BEAT_OPEN
                    } else {
                        BEAT_CLOSED
                    }
                }) else {
                    return;
                };
                let timer = cx.background_executor().timer(beat);
                futures::future::select(Box::pin(timer), futures::StreamExt::next(&mut woken))
                    .await;
            }
        })
    }

    pub(crate) fn apply(&mut self, list: Vec<SideQuestion>, cx: &mut Context<Self>) {
        self.loading = false;
        if *self.list == list {
            return;
        }
        let count_changed = self.list.len() != list.len()
            || self.answering() != list.iter().any(SideQuestion::answering);
        self.list = Rc::new(list);
        if self.current().is_some() && self.selected == self.fresh {
            self.fresh = None;
        }
        if self.current().is_none() && self.selected.is_some() && self.selected != self.fresh {
            self.selected = None;
        }
        // The question sent shows in its tab now.
        if let (Some(sent), Some(current)) = (&self.sending, self.current())
            && current
                .exchanges
                .iter()
                .any(|exchange| exchange.question == sent.trim())
        {
            self.sending = None;
        }
        if count_changed {
            cx.emit(SidePanelEvent::Changed);
        }
        self.scroll.scroll_to_bottom();
        cx.notify();
    }
}

fn api(endpoint: Option<DesktopApi>) -> Result<DesktopApi, ApiError> {
    endpoint
        .or_else(DesktopApi::load)
        .ok_or(ApiError::DesktopClosed)
}

fn report(error: ApiError, failure: gpui::SharedString, cx: &mut App) {
    match error {
        ApiError::DesktopClosed => Toaster::error(cx.t("native.desktopClosed"), cx),
        error => Toaster::error_with(failure, error.to_string(), cx),
    }
}
