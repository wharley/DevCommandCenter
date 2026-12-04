//! A PDF on the stage: its pages one under another, fit to the width (never
//! past 150% of their size), zoomed in steps or with ⌘ and the wheel. A bar
//! under them tells the pages and the size and opens the file in the
//! default app; a long PDF shows its first pages and says so.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AnyElement, ClickEvent, Context, Render, ScrollHandle, ScrollWheelEvent, SharedString, Task,
    Window, div, img, prelude::*, px,
};

use super::image::{Zoom, clamp_zoom, format_bytes, step_zoom};
use crate::i18n::{Args, Translate};
use crate::screens::file_preview::pdf_pages::{PdfPages, draw_pages};
use crate::theme::ActiveTheme;
use crate::ui::{Icon, spinner};

const PADDING: f32 = 24.0;
const GAP: f32 = 16.0;
/// Room under the last page so the bar never covers it.
const BOTTOM_PADDING: f32 = 64.0;
/// The fit never enlarges a page past this.
const MAX_FIT: f32 = 1.5;

pub(crate) enum Document {
    Loading(#[allow(dead_code)] Task<()>),
    Ready(PdfPages),
    Unavailable,
}

pub struct PdfView {
    pub(crate) document: Document,
    pub(crate) zoom: Zoom,
    scroll: ScrollHandle,
    /// The scroller's width at the last frame (the fit follows it).
    width: f32,
    bytes: u64,
    /// The file in the checkout, to open in the default app.
    on_disk: Option<PathBuf>,
}

/// The scale that fits the widest page in `width` points.
fn fit_scale(pages: &PdfPages, width: f32) -> f32 {
    let widest = pages
        .pages
        .iter()
        .map(|page| page.width)
        .fold(0.0, f32::max);
    if widest <= 0.0 || width <= 0.0 {
        return 1.0;
    }
    clamp_zoom(((width - PADDING * 2.0) / widest).min(MAX_FIT))
}

impl PdfView {
    pub fn new(bytes: Arc<[u8]>, on_disk: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let size = bytes.len() as u64;
        let task = cx.spawn(async move |this, cx| {
            let drawn = cx
                .background_executor()
                .spawn(async move { draw_pages(&bytes) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.document = drawn.map_or(Document::Unavailable, Document::Ready);
                cx.notify();
            });
        });
        Self {
            document: Document::Loading(task),
            zoom: Zoom::Fit,
            scroll: ScrollHandle::new(),
            width: 0.0,
            bytes: size,
            on_disk,
        }
    }

    pub(crate) fn scale(&self) -> f32 {
        match (&self.zoom, &self.document) {
            (Zoom::Manual(value), _) => *value,
            (Zoom::Fit, Document::Ready(pages)) => fit_scale(pages, self.width),
            (Zoom::Fit, _) => 1.0,
        }
    }

    fn zoom_to(&mut self, next: f32, cx: &mut Context<Self>) {
        self.zoom = Zoom::Manual(clamp_zoom(next));
        cx.notify();
    }
}

fn bar_button(
    id: &'static str,
    icon: &'static str,
    active: bool,
    on_click: impl Fn(&mut PdfView, &mut Context<PdfView>) + 'static,
    cx: &mut Context<PdfView>,
) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let hover = colors.muted.opacity(0.6);
    let foreground = colors.foreground;
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .rounded(px(4.0))
        .p(px(4.0))
        .cursor_pointer()
        .when(active, |button| button.bg(hover).text_color(foreground))
        .hover(move |style| style.bg(hover).text_color(foreground))
        .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| on_click(view, cx)))
        .child(Icon::new(icon).size(14.0).stroke(1.8))
        .into_any_element()
}

fn open_button(path: PathBuf, cx: &mut Context<PdfView>) -> AnyElement {
    bar_button(
        "pdf-open",
        "external-link",
        false,
        move |_, cx| cx.open_with_system(&path),
        cx,
    )
}

impl PdfView {
    fn pages(&self, pages: &PdfPages, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let scale = self.scale();
        let widest = pages
            .pages
            .iter()
            .map(|page| page.width)
            .fold(0.0, f32::max);
        let more = (pages.total > pages.pages.len()).then(|| {
            let args = Args::count(pages.total as i64).with("shown", pages.pages.len().to_string());
            div()
                .debug_selector(|| "pdf-view-more".into())
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(cx.t_with("pdfView.firstPages", &args))
        });
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(GAP))
            .min_w(px(self.width))
            .w(px(widest * scale + PADDING * 2.0))
            .pt(px(PADDING))
            .px(px(PADDING))
            .pb(px(BOTTOM_PADDING))
            .children(pages.pages.iter().enumerate().map(|(index, page)| {
                div()
                    .debug_selector(move || format!("pdf-view-page-{}", index + 1))
                    .flex_shrink_0()
                    .w(px(page.width * scale))
                    .h(px(page.height * scale))
                    .bg(gpui::white())
                    .border_1()
                    .border_color(colors.border.opacity(0.6))
                    .shadow_sm()
                    .child(img(page.image.clone()).size_full())
            }))
            .children(more)
            .into_any_element()
    }
}

impl Render for PdfView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        // The fit follows the scroller's width, known after a frame.
        let width = f32::from(self.scroll.bounds().size.width);
        if width != self.width && width > 0.0 {
            self.width = width;
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        let content = match &self.document {
            Document::Ready(pages) => self.pages(pages, cx),
            Document::Unavailable => div()
                .flex()
                .flex_col()
                .size_full()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .px(px(24.0))
                .text_center()
                .text_size(px(14.0))
                .text_color(colors.muted_foreground)
                .child(Icon::new("file-text").size(20.0).stroke(1.6))
                .child(cx.t("pdfView.unavailable"))
                .into_any_element(),
            Document::Loading(_) => div()
                .flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_color(colors.muted_foreground)
                .child(spinner("pdf-view-loading", 16.0))
                .into_any_element(),
        };
        let open = self
            .on_disk
            .clone()
            .filter(|path| path.is_file())
            .map(|path| open_button(path, cx));
        let bar = match &self.document {
            Document::Ready(pages) => {
                let percent: SharedString = format!("{}%", (self.scale() * 100.0).round()).into();
                let count = cx.t_with("pdfView.pages", &Args::count(pages.total as i64));
                let details = format!("{count} · {}", format_bytes(self.bytes));
                Some(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(12.0))
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .debug_selector(|| "pdf-view-bar".into())
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(colors.border)
                                .bg(colors.background.opacity(0.95))
                                .px(px(4.0))
                                .py(px(2.0))
                                .text_size(px(11.0))
                                .text_color(colors.muted_foreground)
                                .shadow_sm()
                                .child(bar_button(
                                    "pdf-zoom-out",
                                    "minus",
                                    false,
                                    |view, cx| view.zoom_to(step_zoom(view.scale(), false), cx),
                                    cx,
                                ))
                                .child(div().min_w(px(44.0)).text_center().child(percent))
                                .child(bar_button(
                                    "pdf-zoom-in",
                                    "plus",
                                    false,
                                    |view, cx| view.zoom_to(step_zoom(view.scale(), true), cx),
                                    cx,
                                ))
                                .child(bar_button(
                                    "pdf-zoom-fit",
                                    "maximize",
                                    self.zoom == Zoom::Fit,
                                    |view, cx| {
                                        view.zoom = Zoom::Fit;
                                        cx.notify()
                                    },
                                    cx,
                                ))
                                .children(open)
                                .child(
                                    div()
                                        .ml(px(4.0))
                                        .border_l_1()
                                        .border_color(colors.border)
                                        .pl(px(8.0))
                                        .pr(px(6.0))
                                        .child(details),
                                ),
                        ),
                )
            }
            _ => None,
        };
        let ready = matches!(self.document, Document::Ready(_));
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(colors.muted.opacity(0.4))
            .child(
                div()
                    .id("pdf-view")
                    .debug_selector(|| "pdf-view".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_scroll()
                    .track_scroll(&self.scroll)
                    // Pinch and ⌘ + wheel zoom.
                    .on_scroll_wheel(cx.listener(
                        move |view, event: &ScrollWheelEvent, window, cx| {
                            if !(event.modifiers.platform || event.modifiers.control) || !ready {
                                return;
                            }
                            let delta = f32::from(event.delta.pixel_delta(window.line_height()).y);
                            let factor = (delta.clamp(-50.0, 50.0) * 0.006).exp();
                            view.zoom_to(view.scale() * factor, cx);
                            cx.stop_propagation();
                        },
                    ))
                    .child(content),
            )
            .children(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::file_preview::pdf_pages::PdfPage;

    #[test]
    fn the_fit_takes_the_width_but_never_past_one_and_a_half() {
        let page = |width: f32| PdfPage {
            image: Arc::new(gpui::RenderImage::new(Vec::new())),
            width,
            height: width * 1.4,
        };
        let pages = PdfPages {
            pages: vec![page(400.0), page(600.0)],
            total: 2,
        };
        assert_eq!(fit_scale(&pages, 648.0), 1.0);
        assert_eq!(fit_scale(&pages, 348.0), 0.5);
        assert_eq!(fit_scale(&pages, 4000.0), MAX_FIT);
        assert_eq!(fit_scale(&pages, 0.0), 1.0);
    }
}
