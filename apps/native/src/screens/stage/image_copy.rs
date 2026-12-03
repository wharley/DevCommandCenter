//! "Copiar" in the image's bar: the picture itself goes to the clipboard,
//! to paste in a chat or a document, and the button shows a check for a
//! moment.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::{ClipboardItem, Context, Image};

use super::image::ImageView;
use crate::screens::file_preview::image_format;

const CHECK_FOR: Duration = Duration::from_millis(1500);

/// A file of the checkout, or a version of a change git keeps.
pub(crate) enum Origin {
    Path(PathBuf),
    Held(Arc<Image>),
}

/// The picture as the clipboard takes it (its format and bytes).
pub(crate) fn clipboard_image(origin: &Origin) -> Option<Image> {
    match origin {
        Origin::Held(image) => Some((**image).clone()),
        Origin::Path(path) => {
            let format = image_format(&path.to_string_lossy())?;
            let bytes = std::fs::read(path).ok()?;
            Some(Image::from_bytes(format, bytes))
        }
    }
}

impl ImageView {
    pub(crate) fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(image) = clipboard_image(&self.origin) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_image(&image));
        self.copied = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CHECK_FOR).await;
            let _ = this.update(cx, |view, cx| {
                view.copied = None;
                cx.notify();
            });
        }));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_or_a_held_version_goes_as_its_own_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.PNG");
        std::fs::write(&path, b"\x89PNG").unwrap();
        let image = clipboard_image(&Origin::Path(path)).unwrap();
        assert_eq!(image.format(), gpui::ImageFormat::Png);
        assert_eq!(image.bytes(), b"\x89PNG");
        let held = Arc::new(Image::from_bytes(gpui::ImageFormat::Jpeg, vec![1, 2]));
        assert_eq!(
            clipboard_image(&Origin::Held(held)).unwrap().bytes(),
            &[1, 2]
        );
        assert!(clipboard_image(&Origin::Path(dir.path().join("gone.png"))).is_none());
    }
}
