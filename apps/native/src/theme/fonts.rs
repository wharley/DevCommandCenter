//! Geist and Geist Mono, the desktop's `--font-sans` and `--font-mono`.
//! Static weights are embedded so the app looks the same on every machine.

use std::borrow::Cow;

use gpui::{App, SharedString};

pub const SANS: &str = "Geist";
pub const MONO: &str = "Geist Mono";

const FILES: [&[u8]; 8] = [
    include_bytes!("../../assets/fonts/Geist-Regular.ttf"),
    include_bytes!("../../assets/fonts/Geist-Medium.ttf"),
    include_bytes!("../../assets/fonts/Geist-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/Geist-Bold.ttf"),
    include_bytes!("../../assets/fonts/GeistMono-Regular.ttf"),
    include_bytes!("../../assets/fonts/GeistMono-Medium.ttf"),
    include_bytes!("../../assets/fonts/GeistMono-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/GeistMono-Bold.ttf"),
];

/// Geist Regular, for text drawn into an image (a diagram).
pub const SANS_REGULAR: &[u8] = FILES[0];

/// Geist Bold, for what is drawn into an image (an annotated screenshot).
pub const SANS_BOLD: &[u8] = FILES[3];

#[derive(Clone, Debug, PartialEq)]
pub struct Fonts {
    pub sans: SharedString,
    pub mono: SharedString,
}

impl Default for Fonts {
    fn default() -> Self {
        Self {
            sans: SANS.into(),
            mono: MONO.into(),
        }
    }
}

pub fn register(cx: &App) -> anyhow::Result<()> {
    cx.text_system()
        .add_fonts(FILES.iter().map(|bytes| Cow::Borrowed(*bytes)).collect())
}
