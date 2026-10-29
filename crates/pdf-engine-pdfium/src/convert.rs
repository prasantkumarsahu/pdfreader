//! Small conversions between pdf-core and PDFium types.

use pdf_core::{Color, PdfError, Rotation, StdFont};
use pdfium_render::prelude::*;

use crate::{RenderMode, RgbaImage};

pub fn map_err(e: PdfiumError) -> PdfError {
    match e {
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
            PdfError::PasswordRequired
        }
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::FormatError) => {
            PdfError::Corrupt
        }
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::FileError) => {
            PdfError::Io("the file could not be opened".into())
        }
        other => PdfError::Other(other.to_string()),
    }
}

pub fn color(c: Color) -> PdfColor {
    PdfColor::new(c.r, c.g, c.b, c.a)
}

pub fn from_color(c: PdfColor) -> Color {
    Color::rgba(c.red(), c.green(), c.blue(), c.alpha())
}

pub fn rotation(r: Rotation) -> PdfPageRenderRotation {
    match r {
        Rotation::R0 => PdfPageRenderRotation::None,
        Rotation::R90 => PdfPageRenderRotation::Degrees90,
        Rotation::R180 => PdfPageRenderRotation::Degrees180,
        Rotation::R270 => PdfPageRenderRotation::Degrees270,
    }
}

pub fn from_rotation(r: PdfPageRenderRotation) -> Rotation {
    match r {
        PdfPageRenderRotation::None => Rotation::R0,
        PdfPageRenderRotation::Degrees90 => Rotation::R90,
        PdfPageRenderRotation::Degrees180 => Rotation::R180,
        PdfPageRenderRotation::Degrees270 => Rotation::R270,
    }
}

pub fn font_token(doc: &mut PdfDocument<'_>, f: StdFont) -> PdfFontToken {
    let fonts = doc.fonts_mut();
    match f {
        StdFont::Helvetica => fonts.helvetica(),
        StdFont::HelveticaBold => fonts.helvetica_bold(),
        StdFont::HelveticaOblique => fonts.helvetica_oblique(),
        StdFont::TimesRoman => fonts.times_roman(),
        StdFont::TimesBold => fonts.times_bold(),
        StdFont::TimesItalic => fonts.times_italic(),
        StdFont::Courier => fonts.courier(),
        StdFont::CourierBold => fonts.courier_bold(),
    }
}

/// Converts a PDFium bitmap to RGBA and applies the reading mode.
pub fn bitmap_to_rgba(bitmap: &PdfBitmap<'_>, mode: RenderMode) -> RgbaImage {
    let width = bitmap.width() as u32;
    let height = bitmap.height() as u32;
    let mut pixels = bitmap.as_rgba_bytes();
    apply_mode(&mut pixels, mode);
    RgbaImage {
        width,
        height,
        pixels,
    }
}

pub fn apply_mode(pixels: &mut [u8], mode: RenderMode) {
    match mode {
        RenderMode::Normal => {}
        RenderMode::Night => {
            // Invert lightness but keep a soft dark background instead of pure black.
            for px in pixels.as_chunks_mut::<4>().0 {
                for c in &mut px[..3] {
                    let inv = 255 - *c as u16;
                    *c = (24 + inv * (226 - 24) / 255) as u8;
                }
            }
        }
        RenderMode::Sepia => {
            const PAPER: [f32; 3] = [244.0, 236.0, 216.0];
            const INK: [f32; 3] = [67.0, 52.0, 36.0];
            for px in pixels.as_chunks_mut::<4>().0 {
                let l =
                    (0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32) / 255.0;
                for i in 0..3 {
                    // Blend towards sepia while keeping some original colour.
                    let toned = INK[i] + (PAPER[i] - INK[i]) * l;
                    px[i] = (toned * 0.85 + px[i] as f32 * 0.15).round() as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_mode_darkens_white() {
        let mut px = [255u8, 255, 255, 255, 0, 0, 0, 255];
        apply_mode(&mut px, RenderMode::Night);
        assert_eq!(&px[..4], &[24, 24, 24, 255]);
        assert_eq!(&px[4..], &[226, 226, 226, 255]);
    }

    #[test]
    fn sepia_keeps_alpha() {
        let mut px = [255u8, 255, 255, 128];
        apply_mode(&mut px, RenderMode::Sepia);
        assert_eq!(px[3], 128);
        assert!(px[0] > px[2]);
    }
}
