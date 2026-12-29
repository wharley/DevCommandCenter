//! The shadow of a card that floats over the other apps on a see-through
//! window: the quick composer and a floating conversation.

use gpui::{BoxShadow, point, px};

use crate::theme::Appearance;

/// `box-shadow: 0 0 0 .5px, 0 18px 50px` of the mockup.
pub fn floating_shadow(appearance: Appearance) -> Vec<BoxShadow> {
    let (ring, drop) = match appearance {
        Appearance::Light => (gpui::black().opacity(0.16), 0.24),
        Appearance::Dark => (gpui::white().opacity(0.16), 0.6),
    };
    vec![
        BoxShadow {
            color: gpui::black().opacity(drop),
            offset: point(px(0.0), px(18.0)),
            blur_radius: px(50.0),
            spread_radius: px(0.0),
            inset: false,
        },
        BoxShadow {
            color: ring,
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(0.0),
            spread_radius: px(0.5),
            inset: false,
        },
    ]
}
