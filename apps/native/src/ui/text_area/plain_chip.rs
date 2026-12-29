//! The chips of a field that reads as plain writing (the quick composer's,
//! `TextArea::set_plain_chips`): a file is its `@path` in the calm accent,
//! and an image takes only a hair of the line, being shown whole under the
//! text. A long paste stays the usual badge.

use gpui::{App, FontWeight, Pixels, ShapedLine, SharedString, TextRun, Window, point, px};

use super::chip::{Chip, ChipLayout};
use crate::theme::{ActiveTheme, Appearance};

/// About one line of the field: a longer path loses its first folders.
const MAX: f32 = 560.0;

/// `path` without its first folders, as short as `keep` asks: the file's
/// name is what is read.
fn cut(path: &str, keep: usize) -> String {
    let segments: Vec<&str> = path.split('/').collect();
    if keep >= segments.len() {
        return format!("@{path}");
    }
    format!("@…/{}", segments[segments.len() - keep..].join("/"))
}

fn shape(text: String, window: &Window, cx: &App) -> ShapedLine {
    let style = window.text_style();
    let color = match cx.theme().appearance {
        Appearance::Dark => gpui::rgb(0x83cbb7),
        Appearance::Light => gpui::rgb(0x31816d),
    };
    let run = TextRun {
        len: text.len(),
        font: gpui::Font {
            weight: FontWeight::MEDIUM,
            ..style.font()
        },
        color: color.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let size = style.font_size.to_pixels(window.rem_size());
    window
        .text_system()
        .shape_line(SharedString::from(text), size, &[run], None)
}

/// What the chip takes in the line; none for one that stays a badge.
pub fn layout(chip: &Chip, window: &Window, cx: &App) -> Option<ChipLayout> {
    let label = match chip {
        Chip::File(path) => {
            let path = path.replace('\\', "/");
            let mut keep = path.split('/').count();
            loop {
                let label = shape(cut(&path, keep), window, cx);
                if label.width <= px(MAX) || keep <= 1 {
                    break label;
                }
                keep -= 1;
            }
        }
        Chip::Image(_) => shape(String::new(), window, cx),
        Chip::Snippet(_) => return None,
    };
    let width = label.width;
    Some(ChipLayout { label, width })
}

pub fn paint(
    laid: &ChipLayout,
    origin: gpui::Point<Pixels>,
    line_height: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    let at = point(origin.x, origin.y);
    let align = gpui::TextAlign::Left;
    let _ = laid.label.paint(at, line_height, align, None, window, cx);
}

#[cfg(test)]
mod tests {
    use super::cut;

    #[test]
    fn a_long_path_loses_its_first_folders_and_keeps_the_name() {
        assert_eq!(
            cut("src/checkout/Resumo.tsx", 3),
            "@src/checkout/Resumo.tsx"
        );
        assert_eq!(cut("src/checkout/Resumo.tsx", 1), "@…/Resumo.tsx");
        assert_eq!(cut("Resumo.tsx", 1), "@Resumo.tsx");
    }
}
