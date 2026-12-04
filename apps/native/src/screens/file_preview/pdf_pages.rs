//! A PDF's pages as pictures, drawn by the macOS PDF engine (CoreGraphics):
//! each page on white, at twice its size in points so it stays sharp on a
//! Retina screen. Elsewhere there is no engine and a PDF stays a binary.

use std::sync::Arc;

use gpui::RenderImage;

/// Whether this build can draw a PDF's pages.
pub const PDF_PAGES: bool = cfg!(target_os = "macos");

/// Pages drawn at most: each A4 page is ~8 MB of pixels, so a long PDF
/// shows its start and the rest opens in the default app.
pub const MAX_PAGES: usize = 30;

/// Pixels per point.
const SCALE: f64 = 2.0;

/// A page bigger than this (in pixels on a side) is drawn smaller.
const MAX_SIDE: f64 = 8192.0;

pub struct PdfPage {
    pub image: Arc<RenderImage>,
    /// Its size in points (1/72 inch), turned as it is read.
    pub width: f32,
    pub height: f32,
}

pub struct PdfPages {
    pub pages: Vec<PdfPage>,
    /// Every page of the document, drawn or not.
    pub total: usize,
}

/// A file that is a PDF, by its name or by its signature.
pub fn is_pdf(path: &str, bytes: &[u8]) -> bool {
    bytes.starts_with(b"%PDF-")
        || std::path::Path::new(path.trim())
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

/// `None` when it does not open as a PDF (damaged, or locked by a password).
#[cfg(target_os = "macos")]
pub fn draw_pages(bytes: &[u8]) -> Option<PdfPages> {
    use objc2_core_foundation::{CFData, CGPoint, CGRect, CGSize};
    use objc2_core_graphics::{
        CGBitmapContextCreate, CGColorSpace, CGContext, CGDataProvider, CGImageAlphaInfo,
        CGImageByteOrderInfo, CGPDFBox, CGPDFDocument, CGPDFPage,
    };

    let data = CFData::from_bytes(bytes);
    let provider = CGDataProvider::with_cf_data(Some(&data))?;
    let document = CGPDFDocument::with_provider(Some(&provider))?;
    if !CGPDFDocument::is_unlocked(Some(&document)) {
        return None;
    }
    let total = CGPDFDocument::number_of_pages(Some(&document));
    if total == 0 {
        return None;
    }
    let space = CGColorSpace::new_device_rgb()?;
    let mut pages = Vec::new();
    for number in 1..=total.min(MAX_PAGES) {
        let Some(page) = CGPDFDocument::page(Some(&document), number) else {
            continue;
        };
        let rect = CGPDFPage::box_rect(Some(&page), CGPDFBox::CropBox);
        let turned = CGPDFPage::rotation_angle(Some(&page)).rem_euclid(180) == 90;
        let (width, height) = if turned {
            (rect.size.height, rect.size.width)
        } else {
            (rect.size.width, rect.size.height)
        };
        if width < 1.0 || height < 1.0 {
            continue;
        }
        let scale = SCALE.min(MAX_SIDE / width).min(MAX_SIDE / height);
        let (pixels_wide, pixels_high) = (
            (width * scale).round() as usize,
            (height * scale).round() as usize,
        );
        let mut buffer = vec![0u8; pixels_wide * pixels_high * 4];
        // BGRA in memory, as GPUI's `RenderImage` keeps its frames.
        let info = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
        // SAFETY: `buffer` holds `pixels_high` rows of `pixels_wide * 4`
        // bytes and outlives `context`, dropped at the end of this block.
        let drawn = unsafe {
            CGBitmapContextCreate(
                buffer.as_mut_ptr().cast(),
                pixels_wide,
                pixels_high,
                8,
                pixels_wide * 4,
                Some(&space),
                info,
            )
        }
        .map(|context| {
            let full = CGRect::new(
                CGPoint::new(0.0, 0.0),
                CGSize::new(pixels_wide as f64, pixels_high as f64),
            );
            CGContext::set_rgb_fill_color(Some(&context), 1.0, 1.0, 1.0, 1.0);
            CGContext::fill_rect(Some(&context), full);
            CGContext::scale_ctm(Some(&context), scale, scale);
            // The page's box, turned by its /Rotate, onto the page's size.
            let transform = CGPDFPage::drawing_transform(
                Some(&page),
                CGPDFBox::CropBox,
                CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(width, height)),
                0,
                true,
            );
            CGContext::concat_ctm(Some(&context), transform);
            CGContext::draw_pdf_page(Some(&context), Some(&page));
        });
        if drawn.is_none() {
            continue;
        }
        let Some(frame) =
            image::RgbaImage::from_raw(pixels_wide as u32, pixels_high as u32, buffer)
        else {
            continue;
        };
        pages.push(PdfPage {
            image: Arc::new(RenderImage::new(vec![image::Frame::new(frame)])),
            width: width as f32,
            height: height as f32,
        });
    }
    (!pages.is_empty()).then_some(PdfPages { pages, total })
}

#[cfg(not(target_os = "macos"))]
pub fn draw_pages(_bytes: &[u8]) -> Option<PdfPages> {
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A two-page PDF (A4, then a landscape page turned by /Rotate): a red
    /// square in the corner of the first.
    pub(crate) fn two_pages() -> Vec<u8> {
        let content = "1 0 0 rg 0 742 100 100 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R >>".to_string(),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Rotate 90 >>".to_string(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{object}\nendobj\n", index + 1).bytes());
        }
        let xref = pdf.len();
        pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        for offset in offsets {
            pdf.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        pdf.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .bytes(),
        );
        pdf
    }

    #[test]
    fn a_pdf_is_told_by_its_name_or_its_signature() {
        assert!(is_pdf("docs/plano.PDF", b""));
        assert!(is_pdf("download", b"%PDF-1.7\n"));
        assert!(!is_pdf("notes.md", b"# PDF"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn its_pages_come_out_drawn_on_white_at_twice_their_size() {
        let drawn = draw_pages(&two_pages()).unwrap();
        assert_eq!(drawn.total, 2);
        let first = &drawn.pages[0];
        assert_eq!((first.width, first.height), (595.0, 842.0));
        let frame = first.image.as_bytes(0).unwrap();
        // 1190 px wide, BGRA: the top-left pixel is the red square, the
        // middle one the white page.
        assert_eq!(&frame[..4], &[0, 0, 255, 255]);
        let middle = (842 * 1190 + 595) * 4;
        assert_eq!(&frame[middle..middle + 4], &[255, 255, 255, 255]);
        // /Rotate 90 lays the second page down.
        assert_eq!(
            (drawn.pages[1].width, drawn.pages[1].height),
            (842.0, 595.0)
        );
        assert!(draw_pages(b"%PDF-1.4 broken").is_none());
    }
}
