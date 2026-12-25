//! "Pronto": the marks drawn into a copy of the image, saved as a new PNG
//! next to the pasted ones (`dcc_img_<uuid>.png` in the attachments' folder); the
//! original file is never touched.

use std::path::{Path, PathBuf};

use image::{DynamicImage, RgbaImage};

use super::marks::{self, Mark, Sizes};

/// The marks over the image at `path`, as PNG bytes the image's size.
pub fn flatten(
    path: &Path,
    marks: &[Mark],
    sizes: Sizes,
    color: &str,
    on_color: &str,
) -> Result<Vec<u8>, String> {
    let base = image::open(path).map_err(|error| error.to_string())?;
    let mut base = base.to_rgba8();
    let (width, height) = base.dimensions();
    let svg = marks::svg(marks, (width, height), sizes, color, on_color);
    let mut options = resvg::usvg::Options::default();
    options
        .fontdb_mut()
        .load_font_data(crate::theme::fonts::SANS_BOLD.to_vec());
    let tree = resvg::usvg::Tree::from_str(&svg, &options).map_err(|error| error.to_string())?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| "the image is empty".to_string())?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::default(),
        &mut pixmap.as_mut(),
    );
    let overlay = straight(pixmap.take(), width, height)?;
    image::imageops::overlay(&mut base, &overlay, 0, 0);
    let mut bytes = Vec::new();
    DynamicImage::ImageRgba8(base)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

/// tiny-skia keeps premultiplied alpha; blending wants it straight.
fn straight(mut pixels: Vec<u8>, width: u32, height: u32) -> Result<RgbaImage, String> {
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = pixel[3];
        if alpha > 0 && alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel =
                    ((*channel as u32 * 255 + alpha as u32 / 2) / alpha as u32).min(255) as u8;
            }
        }
    }
    RgbaImage::from_raw(width, height, pixels).ok_or_else(|| "the overlay is empty".to_string())
}

/// Flattens and saves the copy; its path.
pub fn save(
    path: &Path,
    marks: &[Mark],
    sizes: Sizes,
    color: &str,
    on_color: &str,
) -> Result<PathBuf, String> {
    let bytes = flatten(path, marks, sizes, color, on_color)?;
    dcc_infra::prompt_attachments::save_image(&bytes, "png").map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_keeps_the_size_and_carries_the_marks() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("shot.jpg");
        image::RgbImage::from_pixel(120, 80, image::Rgb([240, 240, 240]))
            .save(&original)
            .unwrap();
        let before = std::fs::read(&original).unwrap();
        let marks = vec![
            Mark::Box {
                from: (10.0, 10.0),
                to: (60.0, 40.0),
            },
            Mark::Number {
                at: (90.0, 40.0),
                n: 1,
            },
            Mark::Text {
                at: (10.0, 55.0),
                text: "aqui".into(),
            },
        ];
        let saved = save(&original, &marks, Sizes::at(1.0), "#31816d", "#ffffff").unwrap();
        let copy = image::open(&saved).unwrap().to_rgba8();
        assert_eq!(copy.dimensions(), (120, 80));
        // The box's top edge took the color; an untouched corner did not.
        let edge = copy.get_pixel(35, 10);
        assert!(edge[1] > edge[0] && edge[0] < 120, "{edge:?}");
        assert_eq!(copy.get_pixel(118, 2).0, [240, 240, 240, 255]);
        // The badge sits on its number's spot.
        let badge = copy.get_pixel(90, 32);
        assert!(badge[0] < 200, "{badge:?}");
        assert_eq!(std::fs::read(&original).unwrap(), before, "original intact");
        assert!(
            saved
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("dcc_img_")
        );
        std::fs::remove_file(saved).ok();
    }
}
