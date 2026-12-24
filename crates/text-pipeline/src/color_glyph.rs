//! Issue #861 — the glyphs of a colour-bitmap face (`CBDT` / `sbix`: Noto
//! Color Emoji). Such a glyph is a PNG drawn at ONE size; a painter scales it
//! to the text's. It has no outline and takes no text colour.

use crate::fonts::LoadedFont;
use rustybuzz::ttf_parser::{Face, GlyphId, RasterImageFormat};
use std::io::Cursor;

/// Issue #1394 — the longest side of a picture that is unpacked. The picture
/// says itself how large it is, in a font a document may bring along: 40 000 px
/// to a side are 6 GB. The emoji faces draw theirs at 96 to 160 px. A face with
/// a larger one is not taken ([`pictures_fit`]): the text is drawn in another.
pub const MAX_PICTURE_PX: u32 = 1024;

/// One glyph's picture and where it stands around the pen, in em (y up from
/// the baseline).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorGlyph<'f> {
    /// Bytes of the font file.
    pub png: &'f [u8],
    pub left: f32,
    pub bottom: f32,
    pub width: f32,
    pub height: f32,
}

impl ColorGlyph<'_> {
    /// Its place alone, for one who keeps the picture in another form.
    pub fn place(self) -> ColorGlyph<'static> {
        ColorGlyph { png: &[], ..self }
    }

    /// `[x, y, width, height]` of the picture for a pen at (`x`, `y`) in a
    /// y-down space, `px_size` px to the em; (x, y) is its top left corner.
    /// `x_scale` widens it from the pen on, as it does a letter (`<w:w>`,
    /// issue #855).
    pub fn rect_at(&self, x: f32, y: f32, px_size: f32, x_scale: f32) -> [f32; 4] {
        [
            x + self.left * px_size * x_scale,
            y - (self.bottom + self.height) * px_size,
            self.width * px_size * x_scale,
            self.height * px_size,
        ]
    }
}

/// A decoded picture: straight-alpha RGBA, row-major from the top left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorBitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl LoadedFont {
    /// The largest picture the face has for `gid`; `None` for a glyph without
    /// one, and for a face that is not a colour face ([`Self::is_color`]).
    pub fn color_glyph(&self, gid: u16) -> Option<ColorGlyph<'_>> {
        if !self.is_color() {
            return None;
        }
        let face = Face::parse(self.data(), 0).ok()?;
        let (gid, largest) = (GlyphId(gid), u16::MAX);
        let tables = face.tables();
        let image = tables
            .sbix
            .and_then(|t| t.best_strike(largest)?.get(gid))
            .or_else(|| tables.cbdt?.get(gid, largest))?;
        if image.format != RasterImageFormat::PNG || image.pixels_per_em == 0 {
            return None;
        }
        let em = f32::from(image.pixels_per_em);
        Some(ColorGlyph {
            png: image.data,
            left: f32::from(image.x) / em,
            bottom: f32::from(image.y) / em,
            width: f32::from(image.width) / em,
            height: f32::from(image.height) / em,
        })
    }

    /// The pixels of [`Self::color_glyph`], unscaled; `None` for a picture that
    /// is no PNG, and for one with a side longer than [`MAX_PICTURE_PX`].
    pub fn color_bitmap(&self, gid: u16) -> Option<ColorBitmap> {
        unpacked(self.color_glyph(gid)?.png)
    }
}

/// Whether the pictures of `face` can be unpacked, by the size each says it
/// has (`sbix`: a picture of `CBDT` has at most 255 px to a side).
pub(crate) fn pictures_fit(face: &Face<'_>) -> bool {
    let sbix = face.tables().sbix;
    let Some(strike) = sbix.and_then(|t| t.best_strike(u16::MAX)) else {
        return true;
    };
    (0..strike.len())
        .filter_map(|gid| strike.get(GlyphId(gid)))
        .all(|image| u32::from(image.width.max(image.height)) <= MAX_PICTURE_PX)
}

fn unpacked(file: &[u8]) -> Option<ColorBitmap> {
    use png::{ColorType, Transformations};
    let mut decoder = png::Decoder::new(Cursor::new(file));
    decoder.set_transformations(Transformations::normalize_to_color8() | Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = reader.info().size();
    if width.max(height) > MAX_PICTURE_PX {
        return None;
    }
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut pixels).ok()?;
    let rgba = match frame.color_type {
        ColorType::Rgba => pixels,
        ColorType::GrayscaleAlpha => (pixels.chunks_exact(2))
            .flat_map(|px| [px[0], px[0], px[0], px[1]])
            .collect(),
        _ => return None,
    };
    (rgba.len() == width as usize * height as usize * 4).then_some(ColorBitmap {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
#[path = "color_glyph_tests.rs"]
mod tests;
