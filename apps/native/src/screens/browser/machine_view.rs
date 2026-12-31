//! A machine task's Browser (`docs/mockups/browser-vps-imagem.html`,
//! local): the same bar, and below it the live picture of the page in the
//! machine's browser. What the person does on it goes back there; the
//! machine's name shows in the strip; the states it can be in (opening,
//! not ready, away, nothing answering) are drawn where the page goes.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::unbounded;
use gpui::{
    AnyElement, Bounds, Context, FocusHandle, Pixels, RenderImage, Task, canvas, div, prelude::*,
    px, size,
};

use super::machine::MachinePage;
use super::page::{Page, PageEvent};
use super::surface::{BrowserEvent, BrowserSurface};
use crate::data::machine_page::{Scope, ViewEvent};
use crate::data::machine_ssh::local_port;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, spinner};

/// A dropped stream is opened again after this.
const RETRY: Duration = Duration::from_secs(2);
/// A browser that is not ready is asked again after this.
const NOT_READY_RETRY: Duration = Duration::from_secs(10);

/// What the panel knows of a machine task's page.
pub struct MachineState {
    pub machine: String,
    pub(super) page: Rc<MachinePage>,
    /// The stream is up.
    pub connected: bool,
    /// Something of the page came at least once (before: "Abrindo…").
    pub shown_once: bool,
    pub(super) picture: Option<(Arc<RenderImage>, (u32, u32))>,
    /// Pictures drawn before: their textures go at the next paint.
    pub(super) retired: Vec<Arc<RenderImage>>,
    /// Why the machine's browser cannot open (its step, its words).
    pub unavailable: Option<(String, String)>,
    /// A task's local address that nothing answers.
    pub failed: Option<String>,
    pub(super) select: Option<super::machine_overlays::SelectList>,
    pub(super) chooser: Option<super::machine_overlays::Chooser>,
    pub(super) download: Option<super::machine_overlays::Offer>,
    /// Where the picture is, in the window.
    pub(super) bounds: Option<Bounds<Pixels>>,
    pub(super) focus: FocusHandle,
    /// The button held down, for the moves of a drag.
    pub(super) pressed: Option<&'static str>,
    /// What an input method is composing (sent once composed).
    pub(super) composing: Option<String>,
    pub(super) control_read: bool,
    _events: Task<()>,
    pub(super) _retry: Option<Task<()>>,
    pub(super) _work: Option<Task<()>>,
}

impl BrowserSurface {
    /// The page of a machine's task: its picture comes from there.
    /// `explicit`: the address was asked for; else it is only where a tab
    /// that shows nothing yet goes.
    pub(super) fn open_machine_page(
        &mut self,
        machine: String,
        url: String,
        explicit: bool,
        cx: &mut Context<Self>,
    ) {
        let scope = Scope {
            machine: machine.clone(),
            workspace: self.request.workspace_id.clone(),
            // A Browser without a conversation keeps a page of the task's.
            session: self
                .request
                .session_id
                .clone()
                .unwrap_or_else(|| self.request.workspace_id.clone()),
        };
        let (sender, mut receiver) = unbounded::<ViewEvent>();
        let (url, fallback) = if explicit {
            (Some(url), None)
        } else {
            (None, Some(url))
        };
        let page = Rc::new(MachinePage::new(scope, url, fallback, sender));
        self.page = Some(page.clone() as Rc<dyn Page>);
        let events = cx.spawn(async move |this, cx| {
            while let Some(first) = receiver.next().await {
                let mut batch = vec![first];
                while let Ok(more) = receiver.try_recv() {
                    batch.push(more);
                }
                if this
                    .update(cx, |surface, cx| surface.on_view_events(batch, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        self.machine = Some(MachineState {
            machine,
            page,
            connected: false,
            shown_once: false,
            picture: None,
            retired: Vec::new(),
            unavailable: None,
            failed: None,
            select: None,
            chooser: None,
            download: None,
            bounds: None,
            focus: cx.focus_handle(),
            pressed: None,
            composing: None,
            control_read: false,
            _events: events,
            _retry: None,
            _work: None,
        });
    }

    /// What came since the last look; of the pictures, the newest.
    fn on_view_events(&mut self, batch: Vec<ViewEvent>, cx: &mut Context<Self>) {
        let newest = batch
            .iter()
            .rposition(|event| matches!(event, ViewEvent::Picture { .. }));
        for (index, event) in batch.into_iter().enumerate() {
            if matches!(event, ViewEvent::Picture { .. }) && Some(index) != newest {
                continue;
            }
            self.on_view_event(event, cx);
        }
        cx.notify();
    }

    fn on_view_event(&mut self, event: ViewEvent, cx: &mut Context<Self>) {
        let Some(state) = self.machine.as_mut() else {
            return;
        };
        match event {
            ViewEvent::Connected => {
                state.connected = true;
                // Said again right after, when it still is.
                self.signing_in = None;
                // What loads from here comes as its own events.
                self.loading = false;
                state.unavailable = None;
                state._retry = None;
                if !state.control_read && self.request.session_id.is_some() {
                    state.control_read = true;
                    self.ask_control(None, cx);
                }
            }
            ViewEvent::Ended { not_ready } => {
                state.connected = false;
                state.select = None;
                let wait = if not_ready { NOT_READY_RETRY } else { RETRY };
                state._retry = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |surface, cx| surface.rewatch_machine(cx));
                }));
            }
            ViewEvent::Picture {
                image,
                width,
                height,
            } => {
                if let Some((old, _)) = state.picture.replace((image, (width, height))) {
                    state.retired.push(old);
                }
                state.shown_once = true;
            }
            ViewEvent::Page {
                url,
                loading,
                title,
            } => {
                state.shown_once = true;
                if let Some(url) = url {
                    *state.page.url.borrow_mut() = Some(url.clone());
                    match loading {
                        Some(true) => {
                            state.failed = None;
                            state.select = None;
                            state.chooser = None;
                            self.on_page_event(PageEvent::Loading(url), cx);
                        }
                        Some(false) => self.on_page_event(PageEvent::Loaded(url), cx),
                        None => {
                            self.url = Some(url.clone());
                            self.set_address(&url, cx);
                        }
                    }
                }
                if let Some(title) = title {
                    self.on_page_event(PageEvent::Title(title), cx);
                }
            }
            ViewEvent::Failed { url } => {
                if local_port(&url).is_some() {
                    state.failed = Some(url);
                }
                self.loading = false;
            }
            ViewEvent::FileChooser { id, multiple } => {
                state.chooser = Some(super::machine_overlays::Chooser {
                    id,
                    multiple,
                    sending: false,
                });
            }
            ViewEvent::SigningIn { name } => self.signing_in = name,
            ViewEvent::Download { id, name, size } => {
                state.download = Some(super::machine_overlays::Offer {
                    id,
                    name,
                    done: size.is_some(),
                    saving: false,
                });
            }
            ViewEvent::Unavailable { step, message } => {
                state.unavailable = Some((step, message));
                self.loading = false;
            }
        }
    }

    /// Watching again, on the page as the machine kept it (else the last
    /// one this panel showed).
    pub(super) fn rewatch_machine(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = self.machine.as_mut() {
            state._retry = None;
            let last = self.url.clone();
            state.page.rewatch(last);
            cx.notify();
        }
    }

    /// "Tentar de novo": the address that did not answer, again.
    fn retry_failed(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.machine.as_mut() else {
            return;
        };
        if let Some(url) = state.failed.take() {
            self.loading = true;
            state.page.load_url(&url);
            cx.notify();
        }
    }

    /// The agent may use the page once the machine shows it.
    pub(super) fn agent_ready(&self) -> bool {
        match &self.machine {
            Some(state) => state.connected,
            None => self
                .bridge
                .as_ref()
                .and_then(|bridge| bridge.token)
                .is_some(),
        }
    }

    pub(super) fn machine_name(&self) -> Option<String> {
        let state = self.machine.as_ref()?;
        Some(crate::data::machine_places::of_machine(&state.machine).name)
    }

    /// Where the page goes: its picture, what is drawn over it, or the
    /// state the machine's browser is in.
    pub(super) fn machine_viewport(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let name = self.machine_name().unwrap_or_default();
        let Some(state) = self.machine.as_ref() else {
            return div().into_any_element();
        };
        let blank = |content: AnyElement| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(3.0))
                .bg(colors.background)
                .text_color(colors.foreground)
                .text_size(px(13.0))
                // Nothing of the page is under it to press.
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(content)
                .into_any_element()
        };
        let notice = |title: gpui::SharedString, hint: gpui::SharedString, button: AnyElement| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(3.0))
                .px(px(16.0))
                .child(div().font_weight(gpui::FontWeight::MEDIUM).child(title))
                .child(
                    div()
                        .mb(px(11.0))
                        .text_size(px(12.5))
                        .text_color(colors.muted_foreground)
                        .child(hint),
                )
                .child(button)
                .into_any_element()
        };
        let over = if let Some((step, message)) = state.unavailable.clone() {
            let hint = match step.as_str() {
                "needsAdmin" => cx.t("browser.machine.needsAdmin"),
                "installing" => cx.t("browser.machine.installing"),
                "missing" => cx.t("browser.machine.missing"),
                _ => cx.t_with(
                    "browser.machine.failed",
                    &Args::default().with("error", message),
                ),
            };
            let machine = state.machine.clone();
            let prepare = Button::new("browser-machine-prepare")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(BrowserEvent::PrepareMachine(machine.clone()))
                }))
                .child(cx.t("browser.machine.prepare"))
                .into_any_element();
            Some(blank(notice(
                cx.t_with(
                    "browser.machine.notReady",
                    &Args::default().with("machine", name.clone()),
                ),
                hint,
                prepare,
            )))
        } else if let Some(port) = state.failed.as_deref().and_then(local_port) {
            let retry = Button::new("browser-machine-retry")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .on_click(cx.listener(|surface, _, _, cx| surface.retry_failed(cx)))
                .child(cx.t("browser.machine.retry"))
                .into_any_element();
            Some(blank(notice(
                cx.t_with(
                    "browser.machine.noAnswer",
                    &Args::default()
                        .with("port", port.to_string())
                        .with("machine", name.clone()),
                ),
                cx.t("browser.machine.noAnswerHint"),
                retry,
            )))
        } else if !state.shown_once {
            Some(blank(div().into_any_element()))
        } else {
            None
        };
        // Away, the page stays as last seen, faded.
        let faded = (state.shown_once && !state.connected && over.is_none()).then(|| {
            div()
                .absolute()
                .inset_0()
                .bg(gpui::white().opacity(0.55))
                .into_any_element()
        });
        let entity = cx.entity();
        let painter = entity.clone();
        let picture = canvas(
            move |bounds, _, cx| {
                entity.update(cx, |surface, _| surface.place_machine_page(bounds));
            },
            move |bounds, _, window, cx| {
                let (picture, retired, focus) = painter.update(cx, |surface, _| {
                    let Some(state) = surface.machine.as_mut() else {
                        return (None, Vec::new(), None);
                    };
                    (
                        state.picture.clone(),
                        std::mem::take(&mut state.retired),
                        Some(state.focus.clone()),
                    )
                });
                for old in retired {
                    cx.drop_image(old, Some(window));
                }
                if let Some(focus) = focus {
                    window.handle_input(
                        &focus,
                        gpui::ElementInputHandler::new(bounds, painter.clone()),
                        cx,
                    );
                }
                if let Some((image, (width, height))) = picture {
                    let at = Bounds::new(bounds.origin, size(px(width as f32), px(height as f32)));
                    let _ =
                        window.paint_image(bounds, at, gpui::Corners::default(), image, 0, false);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let base = div()
            .id("browser-machine-page")
            .debug_selector(|| "browser-machine-page".into())
            .relative()
            .size_full()
            .track_focus(&state.focus)
            .child(picture)
            .children(faded)
            .children(over)
            .children(self.select_menu(cx))
            .children(self.file_sheet(cx));
        self.with_machine_input(base, cx).into_any_element()
    }

    /// The panel's room, each layout: the page takes its size, and shows.
    fn place_machine_page(&mut self, bounds: Bounds<Pixels>) {
        let Some(state) = self.machine.as_mut() else {
            return;
        };
        state.bounds = Some(bounds);
        let visible = !self.force_hidden;
        if visible {
            state.page.set_bounds(bounds);
            self.last_bounds = Some(bounds);
        }
        self.show_page(visible);
    }

    /// A point of the window on the page, in its CSS pixels.
    pub(super) fn on_page(&self, position: gpui::Point<Pixels>) -> Option<(f64, f64)> {
        let bounds = self.machine.as_ref()?.bounds?;
        bounds.contains(&position).then(|| {
            let local = position - bounds.origin;
            (f32::from(local.x) as f64, f32::from(local.y) as f64)
        })
    }
}

impl BrowserSurface {
    /// The strip of a machine's page: opening, away, a download, else its
    /// title with the machine's name (`None` while a page loads).
    pub(super) fn machine_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.machine.as_ref()?;
        let colors = cx.theme().colors.clone();
        let name = self.machine_name().unwrap_or_default();
        let with_machine = Args::default().with("machine", name.clone());
        let line = |lead: AnyElement, text: gpui::SharedString| {
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(8.0))
                .child(lead)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(colors.muted_foreground)
                        .child(text),
                )
                .into_any_element()
        };
        let quiet = state.unavailable.is_some() || state.failed.is_some();
        if !state.shown_once && !quiet {
            return Some(line(
                div()
                    .text_color(crate::theme::tailwind::CYAN_500.hsla())
                    .child(spinner("browser-machine-opening", 12.0))
                    .into_any_element(),
                cx.t_with("browser.machine.opening", &with_machine),
            ));
        }
        if !state.connected && !quiet {
            return Some(line(
                div()
                    .size(px(7.0))
                    .flex_shrink_0()
                    .rounded_full()
                    .border(px(1.5))
                    .border_color(colors.muted_foreground)
                    .into_any_element(),
                cx.t_with("browser.machine.offline", &with_machine),
            ));
        }
        if let Some(download) = self.download_strip(cx) {
            return Some(download);
        }
        if self.loading && !quiet {
            return None;
        }
        let chip = div()
            .flex()
            .flex_shrink_0()
            .max_w(px(130.0))
            .min_w_0()
            .items_center()
            .gap(px(5.0))
            .text_color(colors.muted_foreground)
            .child(Icon::new("server").size(12.0).stroke(1.8))
            .child(div().min_w_0().truncate().child(name));
        let active =
            (!quiet && self.request.session_id.is_some() && self.control.armed).then(|| {
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(4.0))
                    .text_color(crate::theme::tailwind::EMERALD_500.hsla())
                    .child(Icon::new("shield-check").size(12.0))
                    .child(cx.t("browser.controlActiveShort"))
            });
        let title = (!quiet).then(|| self.title.clone()).flatten();
        Some(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(colors.muted_foreground)
                        .children(title),
                )
                .child(chip)
                .children(active)
                .into_any_element(),
        )
    }

    /// The agent's control of the machine's page, asked of the machine.
    pub(super) fn ask_machine_control(&mut self, armed: Option<bool>, cx: &mut Context<Self>) {
        let Some(scope) = self.machine.as_ref().map(|state| state.page.scope.clone()) else {
            return;
        };
        if armed.is_some() {
            self.control_busy = true;
            cx.notify();
        }
        self._control = Some(cx.spawn(async move |this, cx| {
            let status = cx
                .background_executor()
                .spawn(async move { scope.control(armed) })
                .await;
            let _ = this.update(cx, |surface, cx| match status {
                Ok(status) => surface.set_control(status, cx),
                Err(error) => {
                    surface.control_busy = false;
                    surface.error = Some(error.to_string());
                    surface.set_control(Default::default(), cx);
                }
            });
        }));
    }
}
