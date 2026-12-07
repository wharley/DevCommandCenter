//! An HTML file of the project as its page, on the stage ("Visualização"):
//! the Browser's engine over the tab, apart from the Browser (see
//! `browser::preview_page`). It follows the tab's bounds, hides under the
//! app's overlays and whenever the stage shows something else, reloads by
//! itself when the file changes, and sends a followed web link to the
//! default browser.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{
    App, Bounds, Context, Element, ElementId, Entity, Global, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Render, Style, Task, Window, div, prelude::*, px,
};

use crate::screens::browser::block_page::BLOCKED;
use crate::screens::browser::page::{Page, PageEvent};
use crate::screens::browser::preview_page::{self, PreviewSource};
use crate::theme::ActiveTheme;

/// How often the file's change time is read again.
const WATCH: Duration = Duration::from_secs(1);

/// Builds the preview page: the engine's, or a fake in tests.
pub type PreviewFactory = Rc<
    dyn Fn(
        &Window,
        &PreviewSource,
        UnboundedSender<String>,
        UnboundedSender<PageEvent>,
    ) -> Result<Rc<dyn Page>, String>,
>;

/// Swaps the engine for tests (`cx.set_global`).
pub struct PreviewPages(pub PreviewFactory);

impl Global for PreviewPages {}

fn factory(cx: &App) -> PreviewFactory {
    match cx.try_global::<PreviewPages>() {
        Some(pages) => pages.0.clone(),
        None => Rc::new(|window, source, outside, events| {
            preview_page::open(window, source, outside, events)
                .map(|page| Rc::new(page) as Rc<dyn Page>)
        }),
    }
}

fn modified(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
}

pub struct HtmlView {
    source: PreviewSource,
    /// Web addresses a block page asked for and did not get (`block_page`).
    pub(crate) blocked: usize,
    /// "Ocultar" on the notice of them.
    blocked_hidden: bool,
    pub(crate) page: Option<Rc<dyn Page>>,
    pub(crate) error: Option<String>,
    pub(crate) loading: bool,
    /// Whether the page shows now.
    pub(crate) shown: bool,
    /// The stage draws it now (not the chat, the code or a diff).
    wanted: bool,
    _events: Option<Task<()>>,
    _outside: Option<Task<()>>,
    _watch: Option<Task<()>>,
}

impl HtmlView {
    pub fn new(root: PathBuf, relative: String, cx: &mut Context<Self>) -> Self {
        let file = root.join(&relative);
        let watch = cx.spawn(async move |this, cx| {
            let mut last = modified(&file);
            loop {
                cx.background_executor().timer(WATCH).await;
                let now = modified(&file);
                if now != last {
                    last = now;
                    if this.update(cx, |view, cx| view.reload(cx)).is_err() {
                        return;
                    }
                } else if this.update(cx, |_, _| ()).is_err() {
                    return;
                }
            }
        });
        Self::showing(PreviewSource::Folder { root, relative }, Some(watch), cx)
    }

    /// A reply's HTML block, held in memory and cut off from the network.
    pub fn block(html: std::sync::Arc<str>, cx: &mut Context<Self>) -> Self {
        Self::showing(PreviewSource::Block(html), None, cx)
    }

    fn showing(source: PreviewSource, watch: Option<Task<()>>, cx: &mut Context<Self>) -> Self {
        // A page left on the occlusion list would keep asking for frames.
        let owner = cx.entity_id();
        cx.on_release(move |_, cx| crate::ui::occlusion::page_closed(owner, cx))
            .detach();
        Self {
            source,
            blocked: 0,
            blocked_hidden: false,
            page: None,
            error: None,
            loading: true,
            shown: false,
            wanted: false,
            _events: None,
            _outside: None,
            _watch: watch,
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = &self.page {
            self.loading = true;
            self.blocked = 0;
            self.blocked_hidden = false;
            page.reload();
            cx.notify();
        }
    }

    /// The stage draws it (or not) this frame.
    pub fn set_wanted(&mut self, wanted: bool, cx: &mut Context<Self>) {
        if self.wanted == wanted {
            return;
        }
        self.wanted = wanted;
        if !wanted {
            self.show(false);
            crate::ui::occlusion::page_closed(cx.entity_id(), cx);
        }
    }

    fn show(&mut self, visible: bool) {
        if self.shown == visible {
            return;
        }
        self.shown = visible;
        if let Some(page) = &self.page {
            if !visible {
                page.blur();
            }
            page.set_visible(visible);
        }
    }

    fn ensure_page(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.page.is_some() || self.error.is_some() || !self.wanted {
            return;
        }
        if let Err(error) = preview_page::prepare(cx) {
            self.error = Some(error);
            return;
        }
        let (outside, mut links) = unbounded::<String>();
        let (events, mut loads) = unbounded::<PageEvent>();
        let made = factory(cx)(window, &self.source, outside, events);
        match made {
            Ok(page) => {
                self.page = Some(page);
                self._events = Some(cx.spawn(async move |this, cx| {
                    while let Some(event) = loads.next().await {
                        let alive = this.update(cx, |view, cx| {
                            match event {
                                PageEvent::Loading(_) => view.loading = true,
                                PageEvent::Loaded(_) => view.loading = false,
                                _ => {}
                            }
                            cx.notify();
                        });
                        if alive.is_err() {
                            return;
                        }
                    }
                }));
                self._outside = Some(cx.spawn(async move |this, cx| {
                    while let Some(url) = links.next().await {
                        let alive = this.update(cx, |view, cx| {
                            if url.starts_with(BLOCKED) {
                                view.blocked += 1;
                                cx.notify();
                            } else {
                                cx.open_url(&url);
                            }
                        });
                        if alive.is_err() {
                            return;
                        }
                    }
                }));
            }
            Err(error) => {
                self.loading = false;
                self.error = Some(error);
            }
        }
    }
}

/// Where the page goes: it follows this element's bounds and hides while
/// an overlay covers it.
struct Viewport {
    view: Entity<HtmlView>,
}

impl IntoElement for Viewport {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Viewport {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            size: gpui::Size::full(),
            flex_shrink: 1.0,
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        cx: &mut App,
    ) {
        let owner = self.view.entity_id();
        if !self.view.read(cx).wanted {
            return;
        }
        let covered = crate::ui::occlusion::page_covered(owner, bounds, cx);
        self.view.update(cx, |view, _| {
            if !covered && let Some(page) = &view.page {
                page.set_bounds(bounds);
            }
            view.show(!covered);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

impl Render for HtmlView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_page(window, cx);
        let colors = cx.theme().colors.clone();
        let notice = (self.blocked > 0 && !self.blocked_hidden)
            .then(|| super::html_block::blocked_notice(self.blocked, cx));
        let page = div()
            .debug_selector(|| "html-view".into())
            .relative()
            .flex()
            .flex_1()
            .w_full()
            .min_h_0()
            .bg(gpui::white())
            .map(|area| match &self.error {
                Some(error) => area
                    .items_center()
                    .justify_center()
                    .bg(colors.background)
                    .px(px(24.0))
                    .text_center()
                    .text_size(px(12.0))
                    .text_color(colors.destructive)
                    .child(error.clone()),
                None => area.child(Viewport { view: cx.entity() }),
            });
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .children(notice)
            .child(page)
    }
}

impl HtmlView {
    /// "Ocultar" on the notice of refused addresses.
    pub(crate) fn hide_blocked(&mut self, cx: &mut Context<Self>) {
        self.blocked_hidden = true;
        cx.notify();
    }
}
