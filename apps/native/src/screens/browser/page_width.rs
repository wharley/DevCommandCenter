//! The page at another width, as an agent tests it (`dcc_browser_resize`):
//! narrower than the panel, the page takes the middle of it; wider, it is
//! laid out at that width and drawn smaller to fit.

use gpui::{Bounds, Context, Pixels, point, px, size};

use super::surface::BrowserSurface;

/// Where the page goes in `panel` and how much it is drawn smaller.
pub(super) fn laid_out(panel: Bounds<Pixels>, width: Option<u32>) -> (Bounds<Pixels>, f64) {
    let room = f32::from(panel.size.width);
    let Some(width) = width.map(|width| width as f32).filter(|_| room > 1.0) else {
        return (panel, 1.0);
    };
    if width > room {
        return (panel, f64::from(room / width));
    }
    let left = ((room - width) / 2.0).floor();
    (
        Bounds {
            origin: point(panel.origin.x + px(left), panel.origin.y),
            size: size(px(width), panel.size.height),
        },
        1.0,
    )
}

impl BrowserSurface {
    /// Puts the page in `panel`, at the width it was asked for.
    pub(super) fn place_page(&mut self, panel: Bounds<Pixels>) {
        let Some(page) = &self.page else {
            return;
        };
        let (bounds, zoom) = laid_out(panel, self.page_width);
        page.set_bounds(bounds);
        if zoom != self.page_zoom {
            page.set_zoom(zoom);
            self.page_zoom = zoom;
        }
    }

    pub(super) fn set_page_width(&mut self, width: Option<u32>, cx: &mut Context<Self>) {
        self.page_width = width;
        if self.out_of_view {
            self.place_out_of_view();
        } else if let Some(panel) = self.last_bounds {
            self.place_page(panel);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_takes_the_middle_and_a_desktop_is_drawn_smaller() {
        let panel = Bounds {
            origin: point(px(100.), px(40.)),
            size: size(px(700.), px(800.)),
        };
        assert_eq!(laid_out(panel, None), (panel, 1.0));
        let (phone, zoom) = laid_out(panel, Some(390));
        assert_eq!((phone.origin.x, phone.size.width), (px(255.), px(390.)));
        assert_eq!((phone.origin.y, phone.size.height), (px(40.), px(800.)));
        assert_eq!(zoom, 1.0);
        let (desktop, zoom) = laid_out(panel, Some(1400));
        assert_eq!((desktop, zoom), (panel, 0.5));
    }
}
