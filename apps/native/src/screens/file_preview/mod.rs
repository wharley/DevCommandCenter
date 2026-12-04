//! What a changed or opened file is to the eye: text for the editor and the
//! diff, a picture to look at, or another binary that only says what it is
//! (its bytes read as text would be noise). Shared by the stage's diff and
//! file tabs and by the cards in "Mudanças".

mod binary_card;
mod image_pair;
pub mod pdf_pages;

use std::path::Path;
use std::sync::Arc;

use gpui::{Image, ImageFormat};

pub use binary_card::binary_card;
pub use image_pair::image_pair;

/// The pictures GPUI draws, by extension. SVG stays text: it is code a
/// person reviews and edits.
pub fn image_format(path: &str) -> Option<ImageFormat> {
    let extension = Path::new(path.trim())
        .extension()?
        .to_str()?
        .to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "bmp" => ImageFormat::Bmp,
        "ico" => ImageFormat::Ico,
        "tif" | "tiff" => ImageFormat::Tiff,
        _ => return None,
    })
}

/// The two sides of a change, as they are best shown.
pub enum ChangePreview {
    Text {
        original: String,
        modified: String,
        inline: bool,
    },
    /// A side is `None` where the file did not exist (added or deleted).
    Image {
        before: Option<Arc<Image>>,
        after: Option<Arc<Image>>,
    },
    /// A PDF where this build draws its pages: each side's bytes.
    Pdf {
        before: Option<Arc<[u8]>>,
        after: Option<Arc<[u8]>>,
    },
    /// Each side's size in bytes.
    Binary {
        before: Option<u64>,
        after: Option<u64>,
    },
}

fn side<T>(bytes: Vec<u8>, keep: impl FnOnce(Vec<u8>) -> T) -> Option<T> {
    (!bytes.is_empty()).then(|| keep(bytes))
}

/// A known image shows as pictures; anything git would call binary says
/// so; the rest is the text diff it always was.
pub fn classify(path: &str, original: Vec<u8>, modified: Vec<u8>, inline: bool) -> ChangePreview {
    use dcc_infra::workspace_file_preview::looks_binary;
    if let Some(format) = image_format(path) {
        let picture = |bytes| Arc::new(Image::from_bytes(format, bytes));
        return ChangePreview::Image {
            before: side(original, picture),
            after: side(modified, picture),
        };
    }
    if pdf_pages::PDF_PAGES
        && (pdf_pages::is_pdf(path, &original) || pdf_pages::is_pdf(path, &modified))
    {
        let held = |bytes: Vec<u8>| Arc::<[u8]>::from(bytes);
        return ChangePreview::Pdf {
            before: side(original, held),
            after: side(modified, held),
        };
    }
    if looks_binary(&original) || looks_binary(&modified) {
        let size = |bytes: Vec<u8>| bytes.len() as u64;
        return ChangePreview::Binary {
            before: side(original, size),
            after: side(modified, size),
        };
    }
    ChangePreview::Text {
        original: String::from_utf8_lossy(&original).into_owned(),
        modified: String::from_utf8_lossy(&modified).into_owned(),
        inline,
    }
}

/// "12.0 KB → 14.5 KB", or the one side there is.
pub fn sizes_label(before: Option<u64>, after: Option<u64>) -> String {
    use crate::screens::stage::format_bytes;
    match (before, after) {
        (Some(before), Some(after)) => {
            format!("{} → {}", format_bytes(before), format_bytes(after))
        }
        (Some(size), None) | (None, Some(size)) => format_bytes(size),
        (None, None) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_binaries_and_text_are_told_apart() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        assert!(matches!(
            classify("evidence/lista.PNG", Vec::new(), png.clone(), true),
            ChangePreview::Image {
                before: None,
                after: Some(_)
            }
        ));
        assert!(matches!(
            classify("fonts/inter.woff2", png.clone(), png, false),
            ChangePreview::Binary {
                before: Some(16),
                after: Some(16)
            }
        ));
        assert!(matches!(
            classify("logo.svg", Vec::new(), b"<svg/>".to_vec(), true),
            ChangePreview::Text { inline: true, .. }
        ));
        assert!(image_format("Makefile").is_none());
        assert_eq!(sizes_label(Some(512), Some(2048)), "512 B → 2.0 KB");
        assert_eq!(sizes_label(None, Some(512)), "512 B");
    }
}
