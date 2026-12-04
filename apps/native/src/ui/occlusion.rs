//! A native view (the Browser's page, an HTML file's preview) sits above
//! everything GPUI draws, so the overlays that open over it say where they
//! are (the desktop's `data-dcc-browser-occluder`): a dialog, a menu, a
//! popover. The page hides while one covers it and comes back when it
//! closes.
//!
//! Overlays paint after the page has placed itself, so a page reads the
//! overlays of the frame before; one that newly covers it asks for another
//! frame.

use std::collections::HashMap;

use gpui::{App, Bounds, EntityId, Global, Pixels, Window};

/// One native page (the Browser's, a file's preview on the stage).
struct Page {
    bounds: Bounds<Pixels>,
    visible: bool,
    /// Overlays painted since it last placed itself.
    overlays: Vec<Bounds<Pixels>>,
}

/// The pages up now, by the entity that owns each.
#[derive(Default)]
struct Overlays {
    pages: HashMap<EntityId, Page>,
}

impl Global for Overlays {}

/// An overlay painted at `bounds`.
pub fn mark(bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let overlays = cx.default_global::<Overlays>();
    let mut covers_one = false;
    for page in overlays.pages.values_mut() {
        // A page that stopped drawing reads none; keep only the latest.
        if page.overlays.len() >= 64 {
            page.overlays.remove(0);
        }
        page.overlays.push(bounds);
        covers_one |= page.visible && page.bounds.intersects(&bounds);
    }
    if covers_one {
        window.refresh();
    }
}

/// An empty layer over its parent (positioned) that marks it as an overlay.
pub fn marker() -> impl gpui::IntoElement {
    use gpui::Styled;
    gpui::canvas(mark, |_, _, _, _| {}).absolute().inset_0()
}

/// Called by a page (`owner`'s) as it places itself: whether the overlays
/// of the frame before cover it.
pub fn page_covered(owner: EntityId, bounds: Bounds<Pixels>, cx: &mut App) -> bool {
    let overlays = cx.default_global::<Overlays>();
    let page = overlays.pages.entry(owner).or_insert(Page {
        bounds,
        visible: true,
        overlays: Vec::new(),
    });
    let covered = page
        .overlays
        .drain(..)
        .any(|overlay| overlay.intersects(&bounds));
    page.bounds = bounds;
    page.visible = !covered;
    covered
}

/// Whether a native page is up: cached views draw fresh meanwhile, so
/// their overlays keep saying where they are.
pub fn page_open(cx: &App) -> bool {
    cx.try_global::<Overlays>()
        .is_some_and(|overlays| !overlays.pages.is_empty())
}

/// `owner`'s page is gone (or hidden away).
pub fn page_closed(owner: EntityId, cx: &mut App) {
    cx.default_global::<Overlays>().pages.remove(&owner);
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, TestAppContext, point, px, size};

    use super::*;

    #[gpui::test]
    fn a_covering_overlay_hides_the_page_on_the_next_frame(cx: &mut TestAppContext) {
        let page = Bounds::new(point(px(100.0), px(100.0)), size(px(400.0), px(300.0)));
        let menu = Bounds::new(point(px(450.0), px(120.0)), size(px(200.0), px(100.0)));
        let aside = Bounds::new(point(px(0.0), px(0.0)), size(px(50.0), px(50.0)));
        let preview = Bounds::new(point(px(600.0), px(100.0)), size(px(300.0), px(300.0)));
        let window = cx.add_empty_window();
        let (browser, file) =
            window.update(|_, cx| (cx.new(|_| ()).entity_id(), cx.new(|_| ()).entity_id()));
        window.update(|window, cx| {
            assert!(!page_covered(browser, page, cx));
            assert!(!page_covered(file, preview, cx));
            mark(aside, window, cx);
            assert!(!page_covered(browser, page, cx), "an overlay elsewhere");
            mark(menu, window, cx);
            // Each page reads the overlays for itself.
            assert!(page_covered(browser, page, cx), "the menu over the page");
            assert!(page_covered(file, preview, cx), "and over the preview");
            assert!(!page_covered(browser, page, cx), "the menu closed");
            page_closed(browser, cx);
            page_closed(file, cx);
            assert!(!page_open(cx));
            mark(menu, window, cx);
            assert!(
                !page_covered(browser, page, cx),
                "nothing kept without a page"
            );
        });
    }
}
