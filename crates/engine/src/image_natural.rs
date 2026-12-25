//! Issue #720 - how big a picture is when it is inserted.
//!
//! Word inserts a picture at its NATURAL size and only ever scales it
//! DOWN, to fit the text area it lands in. Three pure pieces, shared by
//! `Command::InsertImage` (engine-wasm) and anything else that mints a
//! picture from raw bytes:
//!
//! - [`natural_extent_emu`] - the natural size: pixels at 96 dpi, or at the
//!   density the file declares (a PNG `pHYs` chunk, a JPEG JFIF `APP0`
//!   segment). Only the header bytes are read, and the scan is bounded
//!   ([`MAX_PNG_CHUNKS`], [`MAX_JPEG_SEGMENTS`]) - hostile bytes cost a
//!   fixed amount of work, never a walk of the whole file.
//! - [`shrink_to_fit`] - the scale-down-only fit, aspect ratio kept.
//! - [`DocumentTree::text_area_at`] - the ONE answer to "how much room does
//!   a picture have here?": the position's section's column width (page
//!   width minus margins, split by the section's columns) or, inside a
//!   table cell, the cell's content width - the same width `InsertTable`
//!   gives a table nested in that cell (issue #563), and the width a new
//!   table spans (issue #754, [`TextArea::width_twips`]).
//!
//! The command path then applies [`crate::fit_extent_within_bound`] (issue
//! #459) to whatever these produce.

use crate::{BlockPath, DocumentTree, PathStep};

/// EMU per inch (DrawingML's native unit).
const EMU_PER_INCH: f64 = 914_400.0;
/// EMU per metre: `914 400 / 0.0254`. A PNG `pHYs` density is pixels per
/// metre, so a pixel spans `EMU_PER_METER / ppm` EMU.
const EMU_PER_METER: f64 = 36_000_000.0;
/// EMU per centimetre (JFIF density unit 2 is dots per centimetre).
const EMU_PER_CM: f64 = 360_000.0;
/// Word's (and every browser's) assumed screen density when a picture
/// declares none: `914 400 / 96` = 9 525 EMU per pixel.
pub const DEFAULT_IMAGE_DPI: f64 = 96.0;
/// A declared density outside this many dots per inch is garbage (a
/// `pHYs` of 0 or 1 ppm, a JFIF density of 65 535 dpi): it is ignored and
/// the picture is treated as 96 dpi.
const MIN_DECLARED_DPI: f64 = 1.0;
const MAX_DECLARED_DPI: f64 = 20_000.0;

/// Chunks of a PNG the density scan walks before giving up. `pHYs` must
/// precede the first `IDAT`, so real files hit it within a handful.
pub const MAX_PNG_CHUNKS: usize = 32;
/// Segments of a JPEG the density scan walks before giving up. JFIF's
/// `APP0` must directly follow `SOI`; a few more are allowed for the files
/// that lead with something else.
pub const MAX_JPEG_SEGMENTS: usize = 16;

/// A picture's declared pixel size, in EMU per pixel on each axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EmuPerPixel {
    pub x: f64,
    pub y: f64,
}

impl EmuPerPixel {
    /// 96 dpi - what a picture without a density is laid out at.
    pub const DEFAULT: Self = Self {
        x: EMU_PER_INCH / DEFAULT_IMAGE_DPI,
        y: EMU_PER_INCH / DEFAULT_IMAGE_DPI,
    };

    fn from_emu(x: f64, y: f64) -> Option<Self> {
        let dpi = |emu: f64| EMU_PER_INCH / emu;
        let ok =
            |emu: f64| emu.is_finite() && (MIN_DECLARED_DPI..=MAX_DECLARED_DPI).contains(&dpi(emu));
        (ok(x) && ok(y)).then_some(Self { x, y })
    }
}

/// The density `bytes` declare, if `bytes` is a PNG with a usable `pHYs`
/// chunk or a JPEG with a usable JFIF density; `None` otherwise (any other
/// format, a truncated header, units "unknown" - an aspect ratio only - or a
/// value outside [`MIN_DECLARED_DPI`] ..= [`MAX_DECLARED_DPI`]).
pub fn declared_density(bytes: &[u8]) -> Option<EmuPerPixel> {
    png_density(bytes).or_else(|| jpeg_density(bytes))
}

/// A picture's natural extent in EMU: its pixel size times the declared
/// density (96 dpi when none). Saturating, never negative.
pub fn natural_extent_emu(bytes: &[u8], width_px: u32, height_px: u32) -> (i64, i64) {
    let d = declared_density(bytes).unwrap_or(EmuPerPixel::DEFAULT);
    let side = |px: u32, per_px: f64| (f64::from(px) * per_px).round() as i64;
    (side(width_px, d.x), side(height_px, d.y))
}

/// Scale `width x height` DOWN, keeping the aspect ratio, until it is no
/// wider than `max_width` and no taller than `max_height` (each optional: a
/// `None` or non-positive bound is no bound). A size that already fits comes
/// back unchanged - a picture is never scaled up. A side that was positive
/// stays at least 1 EMU.
pub fn shrink_to_fit(
    width: i64,
    height: i64,
    max_width: Option<i64>,
    max_height: Option<i64>,
) -> (i64, i64) {
    let (mut w, mut h) = (width, height);
    if let Some(max) = max_width.filter(|m| *m > 0)
        && w > max
    {
        h = scale_side(h, max, w);
        w = max;
    }
    if let Some(max) = max_height.filter(|m| *m > 0)
        && h > max
    {
        w = scale_side(w, max, h);
        h = max;
    }
    (w, h)
}

/// `side * numerator / denominator` (floor), at least 1 for a positive side.
fn scale_side(side: i64, numerator: i64, denominator: i64) -> i64 {
    if side <= 0 || denominator <= 0 {
        return side;
    }
    ((i128::from(side) * i128::from(numerator)) / i128::from(denominator)).max(1) as i64
}

/// EMU per point (`914 400 / 72`).
const EMU_PER_PT: f64 = 12_700.0;
/// EMU per twip (`914 400 / 1 440`).
pub(crate) const EMU_PER_TWIP: i64 = 635;

/// The room a picture has at one position of the document, in EMU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextArea {
    /// The width a picture may take: the section's column width, or the
    /// content width of the table cell the position is in. `None` when the
    /// geometry leaves no positive width (margins past the page): no
    /// bound, rather than a picture collapsed to nothing.
    pub width_emu: Option<i64>,
    /// The section's page content height (page height minus the top and
    /// bottom margins), the bound `ImageFit::FitPage` adds. `None` as above.
    pub page_height_emu: Option<i64>,
}

impl TextArea {
    /// A column of `section`, on one of its pages.
    pub(crate) fn of_section(section: &crate::Section) -> Self {
        TextArea {
            width_emu: emu_from_pt(section.column_width_pt()),
            page_height_emu: emu_from_pt(section.page_geometry().content_height()),
        }
    }

    /// Issue #754 - [`Self::width_emu`] in twips (the unit of a table's
    /// `<w:tblGrid>`): the width a table inserted here spans.
    pub fn width_twips(&self) -> Option<i32> {
        self.width_emu
            .map(|emu| i32::try_from(emu / EMU_PER_TWIP).unwrap_or(i32::MAX))
            .filter(|twips| *twips > 0)
    }
}

fn emu_from_pt(pt: f32) -> Option<i64> {
    let emu = (f64::from(pt) * EMU_PER_PT).round();
    (emu.is_finite() && emu >= 1.0).then_some(emu as i64)
}

impl DocumentTree {
    /// Issue #720 - the text area a picture inserted at `path` (a paragraph
    /// address, or any path under a top-level block) lands in. ONE
    /// resolution for "available width at this position":
    ///
    /// - the width of the section covering the position's top-level block
    ///   ([`crate::Section::column_width_pt`]: content width, divided into
    ///   the section's equal columns), a path that names no block taking
    ///   the document's last one;
    /// - inside a table cell - the INNERMOST cell of the path whose grid
    ///   gives a usable width - the cell's content width (its spanned grid
    ///   columns minus its resolved left / right margins), exactly what
    ///   `InsertTable` divides for a table nested in that cell. A cell
    ///   whose grid yields none defers to the cell around it, then to the
    ///   section.
    ///
    /// Paragraph indents do not narrow it: Word fits a picture to the text
    /// column, not to the paragraph's own measure.
    pub fn text_area_at(&self, path: &BlockPath) -> TextArea {
        let top = match path.steps.first() {
            Some(PathStep::Block(i)) => *i,
            _ => (self.blocks.len() as u32).saturating_sub(1),
        };
        let section = self.section_for_block(top);
        let cell_width = (0..path.steps.len())
            .rev()
            .filter(|&i| matches!(path.steps[i], PathStep::Cell { .. }))
            .find_map(|i| self.cell_content_twips(&path.steps[..=i]));
        let of_section = TextArea::of_section(&section);
        TextArea {
            width_emu: cell_width
                .map(|twips| i64::from(twips) * EMU_PER_TWIP)
                .or(of_section.width_emu),
            ..of_section
        }
    }
}

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// JPEG segments looked at for the frame header.
const MAX_JPEG_HEADERS: usize = 256;

/// The size in pixels a PNG, GIF, JPEG or WebP file declares, read off its
/// headers: a picture that arrives without a decoder (pasted markup that
/// gives its `<img>` no size).
pub fn pixel_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let be32 = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let le16 = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let (w, h) = if bytes.starts_with(&PNG_SIGNATURE) {
        (be32(16)?, be32(20)?)
    } else if bytes.starts_with(b"GIF8") {
        (u32::from(le16(6)?), u32::from(le16(8)?))
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        jpeg_pixel_size(bytes)?
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12)? == b"WEBP" {
        match bytes.get(12..16)? {
            b"VP8 " => (u32::from(le16(26)? & 0x3FFF), u32::from(le16(28)? & 0x3FFF)),
            b"VP8L" => {
                let bits = u32::from_le_bytes(bytes.get(21..25)?.try_into().ok()?);
                ((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1)
            }
            b"VP8X" => {
                let side = |at: usize| {
                    let b = bytes.get(at..at + 3)?;
                    Some(u32::from_le_bytes([b[0], b[1], b[2], 0]) + 1)
                };
                (side(24)?, side(27)?)
            }
            _ => return None,
        }
    } else {
        return None;
    };
    (w > 0 && h > 0).then_some((w, h))
}

/// The frame header of a JPEG (`SOFn`), its segments skipped by their length.
fn jpeg_pixel_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2usize;
    for _ in 0..MAX_JPEG_HEADERS {
        let head = bytes.get(at..at.checked_add(4)?)?;
        if head[0] != 0xFF {
            return None;
        }
        match head[1] {
            0xFF => at += 1,
            0x01 | 0xD0..=0xD7 => at += 2,
            0xD9 | 0xDA => return None,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                let frame = bytes.get(at + 5..at.checked_add(9)?)?;
                let side = |i: usize| u32::from(u16::from_be_bytes([frame[i], frame[i + 1]]));
                return Some((side(2), side(0)));
            }
            _ => {
                let len = usize::from(u16::from_be_bytes([head[2], head[3]]));
                at = at.checked_add(2)?.checked_add(len.max(2))?;
            }
        }
    }
    None
}

/// PNG `pHYs`: `u32` x pixels-per-unit, `u32` y pixels-per-unit, `u8` unit
/// (1 = metre; 0 = unknown, an aspect ratio only). Chunks are `length(4)
/// type(4) data(length) crc(4)`; the walk stops at `IDAT` / `IEND`
/// (`pHYs` is not allowed after the first `IDAT`), after
/// [`MAX_PNG_CHUNKS`] chunks, or where the bytes end.
fn png_density(bytes: &[u8]) -> Option<EmuPerPixel> {
    if bytes.get(..8)? != PNG_SIGNATURE {
        return None;
    }
    let mut at = 8usize;
    for _ in 0..MAX_PNG_CHUNKS {
        let header = bytes.get(at..at.checked_add(8)?)?;
        let len = u32::from_be_bytes(header[..4].try_into().ok()?) as usize;
        let kind = &header[4..8];
        let data = at.checked_add(8)?;
        match kind {
            b"pHYs" => {
                let body = bytes.get(data..data.checked_add(9)?)?;
                if len < 9 || body[8] != 1 {
                    return None;
                }
                let ppm_x = f64::from(u32::from_be_bytes(body[..4].try_into().ok()?));
                let ppm_y = f64::from(u32::from_be_bytes(body[4..8].try_into().ok()?));
                if ppm_x <= 0.0 || ppm_y <= 0.0 {
                    return None;
                }
                return EmuPerPixel::from_emu(EMU_PER_METER / ppm_x, EMU_PER_METER / ppm_y);
            }
            b"IDAT" | b"IEND" => return None,
            _ => {}
        }
        /* data + CRC. */
        at = data.checked_add(len)?.checked_add(4)?;
    }
    None
}

/// JPEG JFIF: `SOI` (`FF D8`), then segments `FF <marker> length(2)
/// payload`. The `APP0` segment (`FF E0`) whose payload opens `JFIF\0`
/// carries `version(2) units(1) xdensity(2) ydensity(2)`; units 1 = dots per
/// inch, 2 = dots per centimetre, 0 = aspect ratio only. The walk skips
/// payloads by their declared length, never reads them, and stops at the
/// start of scan, [`MAX_JPEG_SEGMENTS`] segments, or the end of the bytes.
fn jpeg_density(bytes: &[u8]) -> Option<EmuPerPixel> {
    if bytes.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut at = 2usize;
    for _ in 0..MAX_JPEG_SEGMENTS {
        let head = bytes.get(at..at.checked_add(4)?)?;
        if head[0] != 0xFF {
            return None;
        }
        let marker = head[1];
        /* Start of scan / end of image: the headers are over. */
        if marker == 0xDA || marker == 0xD9 {
            return None;
        }
        /* Fill bytes between segments, and the standalone markers with no
        length (TEM, RSTn). */
        if marker == 0xFF {
            at += 1;
            continue;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            at += 2;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([head[2], head[3]]));
        if len < 2 {
            return None;
        }
        if marker == 0xE0 {
            let payload = bytes.get(at + 4..at.checked_add(2)?.checked_add(len)?)?;
            if payload.len() >= 12 && &payload[..5] == b"JFIF\0" {
                let units = payload[7];
                let x = f64::from(u16::from_be_bytes([payload[8], payload[9]]));
                let y = f64::from(u16::from_be_bytes([payload[10], payload[11]]));
                if x <= 0.0 || y <= 0.0 {
                    return None;
                }
                let unit_emu = match units {
                    1 => EMU_PER_INCH,
                    2 => EMU_PER_CM,
                    _ => return None,
                };
                return EmuPerPixel::from_emu(unit_emu / x, unit_emu / y);
            }
        }
        at = at.checked_add(2)?.checked_add(len)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, PageGeometry};

    /// A PNG header with an optional `pHYs` chunk, then `IDAT`.
    pub(super) fn png(phys: Option<(u32, u32, u8)>) -> Vec<u8> {
        let mut b = PNG_SIGNATURE.to_vec();
        /* IHDR: 13 bytes of body (the parser never reads it). */
        b.extend_from_slice(&13u32.to_be_bytes());
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&[0; 13]);
        b.extend_from_slice(&[0; 4]);
        if let Some((x, y, unit)) = phys {
            b.extend_from_slice(&9u32.to_be_bytes());
            b.extend_from_slice(b"pHYs");
            b.extend_from_slice(&x.to_be_bytes());
            b.extend_from_slice(&y.to_be_bytes());
            b.push(unit);
            b.extend_from_slice(&[0; 4]);
        }
        b.extend_from_slice(&0u32.to_be_bytes());
        b.extend_from_slice(b"IDAT");
        b.extend_from_slice(&[0; 4]);
        b
    }

    /// A JPEG header: SOI, an optional JFIF `APP0`, an `APP1` blob, SOS.
    pub(super) fn jpeg(jfif: Option<(u8, u16, u16)>) -> Vec<u8> {
        let mut b = vec![0xFF, 0xD8];
        if let Some((units, x, y)) = jfif {
            b.extend_from_slice(&[0xFF, 0xE0, 0x00, 16]);
            b.extend_from_slice(b"JFIF\0");
            b.extend_from_slice(&[1, 1, units]);
            b.extend_from_slice(&x.to_be_bytes());
            b.extend_from_slice(&y.to_be_bytes());
            b.extend_from_slice(&[0, 0]);
        }
        b.extend_from_slice(&[0xFF, 0xE1, 0x00, 6, b'E', b'x', b'i', b'f']);
        b.extend_from_slice(&[0xFF, 0xDA, 0x00, 2]);
        b
    }

    #[test]
    fn no_density_is_96_dpi() {
        for bytes in [
            Vec::new(),
            vec![0x89, b'P', b'N', b'G'],
            png(None),
            jpeg(None),
        ] {
            assert_eq!(declared_density(&bytes), None, "{bytes:?}");
            assert_eq!(natural_extent_emu(&bytes, 120, 80), (1_143_000, 762_000));
        }
        assert_eq!(natural_extent_emu(&[], 0, 0), (0, 0));
    }

    #[test]
    fn a_png_phys_chunk_sets_the_density() {
        /* 300 dpi = 11 811 px / m (rounded): 1 200 px is 4 in. */
        let bytes = png(Some((11_811, 11_811, 1)));
        let (w, h) = natural_extent_emu(&bytes, 1200, 600);
        assert_eq!(w, (1200.0 * 36_000_000.0_f64 / 11_811.0).round() as i64);
        assert!((w - 3_657_600).abs() < 400, "4 in, got {w}");
        assert!((h - 1_828_800).abs() < 200, "2 in, got {h}");
        /* 72 dpi: bigger than 96 dpi. */
        let (w, _) = natural_extent_emu(&png(Some((2_835, 2_835, 1))), 72, 72);
        assert!((w - 914_400).abs() < 700, "1 in, got {w}");
        /* Per-axis density. */
        let (w, h) = natural_extent_emu(&png(Some((3_780, 7_559, 1))), 100, 100);
        assert!(h < w, "{w} x {h}");
    }

    #[test]
    fn a_png_density_that_is_unusable_is_ignored() {
        for phys in [
            (0, 0, 1),
            (11_811, 0, 1),
            (11_811, 11_811, 0), /* unit unknown: an aspect ratio only */
            (1, 1, 1),           /* 0.0254 dpi */
            (u32::MAX, u32::MAX, 1),
        ] {
            assert_eq!(declared_density(&png(Some(phys))), None, "{phys:?}");
        }
    }

    #[test]
    fn a_jfif_density_sets_the_size_in_dpi_or_dpcm() {
        let (w, _) = natural_extent_emu(&jpeg(Some((1, 300, 300))), 1200, 600);
        assert_eq!(w, 3_657_600);
        let (w, h) = natural_extent_emu(&jpeg(Some((2, 118, 118))), 118, 59);
        assert_eq!((w, h), (360_000, 180_000));
        /* Aspect-ratio-only and zero densities are ignored. */
        for jfif in [(0, 1, 1), (1, 0, 0), (1, 0, 300), (1, 65_535, 65_535)] {
            assert_eq!(declared_density(&jpeg(Some(jfif))), None, "{jfif:?}");
        }
    }

    #[test]
    fn the_header_scans_are_bounded_and_survive_hostile_bytes() {
        /* A PNG of nothing but junk chunks: gives up, never walks the lot. */
        let mut b = PNG_SIGNATURE.to_vec();
        for _ in 0..10_000 {
            b.extend_from_slice(&0u32.to_be_bytes());
            b.extend_from_slice(b"junk");
            b.extend_from_slice(&[0; 4]);
        }
        b.extend_from_slice(&9u32.to_be_bytes());
        b.extend_from_slice(b"pHYs");
        b.extend_from_slice(&[0, 0, 0x2E, 0x23, 0, 0, 0x2E, 0x23, 1, 0, 0, 0, 0]);
        assert_eq!(declared_density(&b), None);
        /* A chunk that claims a length past the end, and one that wraps. */
        let mut b = PNG_SIGNATURE.to_vec();
        b.extend_from_slice(&u32::MAX.to_be_bytes());
        b.extend_from_slice(b"junk");
        assert_eq!(declared_density(&b), None);
        /* A pHYs chunk cut short. */
        let mut b = PNG_SIGNATURE.to_vec();
        b.extend_from_slice(&9u32.to_be_bytes());
        b.extend_from_slice(b"pHYs");
        b.extend_from_slice(&[0, 0, 0x2E]);
        assert_eq!(declared_density(&b), None);
        /* A JPEG of fill bytes / zero-length segments / a truncated APP0. */
        assert_eq!(declared_density(&[0xFF, 0xD8, 0xFF, 0xFF, 0xFF]), None);
        assert_eq!(
            declared_density(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x00, 0, 0]),
            None
        );
        assert_eq!(
            declared_density(&[0xFF, 0xD8, 0xFF, 0xE0, 0xFF, 0xFF, b'J']),
            None
        );
        let mut b = vec![0xFF, 0xD8];
        for _ in 0..1_000 {
            b.extend_from_slice(&[0xFF, 0xE5, 0x00, 2]);
        }
        assert_eq!(declared_density(&b), None);
    }

    /// `x` with a 1 x `cols` table in front of it: `[Table, "x"]`.
    fn table_doc(cols: u32) -> DocumentTree {
        DocumentTree::from_text("x").insert_table(BlockPath::top(0), 1, cols)
    }

    fn cell_path(col: u32) -> BlockPath {
        BlockPath {
            steps: vec![
                PathStep::Block(0),
                PathStep::Cell { row: 0, col },
                PathStep::Block(0),
            ],
        }
    }

    #[test]
    fn a_body_position_offers_the_sections_text_column() {
        let doc = DocumentTree::from_text("x");
        let area = doc.text_area_at(&BlockPath::top(0));
        /* A4, 1 in margins: 9 026 twips wide, 13 958 tall. */
        assert_eq!(area.width_emu, Some(9_026 * 635));
        assert_eq!(area.page_height_emu, Some(13_958 * 635));
        /* A path that names no block reads the last one's section. */
        assert_eq!(doc.text_area_at(&BlockPath::root()), area);
        assert_eq!(doc.text_area_at(&BlockPath::top(99)), area);
    }

    #[test]
    fn a_multi_column_section_offers_one_column() {
        let mut doc = DocumentTree::from_text("x");
        doc.body_section.columns = crate::ColumnSpec::from_twips(2, 720);
        assert_eq!(
            doc.text_area_at(&BlockPath::top(0)).width_emu,
            Some((9_026 - 720) / 2 * 635)
        );
    }

    #[test]
    fn each_section_offers_its_own_width() {
        let mut doc = DocumentTree::from_paragraphs(["a".to_string(), "b".to_string()]);
        /* US Letter landscape, 1 in margins: 15 840 - 2 880 twips. */
        let first = crate::SectionProps {
            geometry: PageGeometry::from_twips(15_840, 12_240, 1440, 1440, 1440, 1440, 720, 720),
            ..crate::SectionProps::default()
        };
        doc.blocks[0].as_paragraph_mut().unwrap().section_end = Some(Box::new(first));
        assert_eq!(
            doc.text_area_at(&BlockPath::top(0)).width_emu,
            Some(12_960 * 635)
        );
        assert_eq!(
            doc.text_area_at(&BlockPath::top(1)).width_emu,
            Some(9_026 * 635)
        );
    }

    #[test]
    fn a_table_cell_offers_its_content_width() {
        let doc = table_doc(4);
        let table = doc.table_at_path(&BlockPath::top(0)).unwrap();
        let grid = table.grid[1];
        /* Word stock cell margins: 108 twips a side. */
        let content = i64::from(grid - 216) * 635;
        assert_eq!(doc.text_area_at(&cell_path(1)).width_emu, Some(content));
        let section = doc.text_area_at(&BlockPath::top(1)).width_emu.unwrap();
        assert!(content < section / 2, "{content} vs the {section} column");
        /* The page height stays the section's. */
        assert_eq!(
            doc.text_area_at(&cell_path(1)).page_height_emu,
            doc.text_area_at(&BlockPath::top(1)).page_height_emu
        );
    }

    #[test]
    fn a_nested_cell_offers_the_innermost_cell_and_a_spanning_cell_its_whole_span() {
        /* A 1 x 2 table nested in the first cell of a 1 x 3 one. */
        let outer = table_doc(3);
        let at = BlockPath {
            steps: vec![
                PathStep::Block(0),
                PathStep::Cell { row: 0, col: 0 },
                PathStep::Block(0),
            ],
        };
        let doc = outer.insert_table(at, 1, 2);
        let outer_w = doc.text_area_at(&cell_path(0)).width_emu.unwrap();
        let inner = BlockPath {
            steps: vec![
                PathStep::Block(0),
                PathStep::Cell { row: 0, col: 0 },
                PathStep::Block(0),
                PathStep::Cell { row: 0, col: 1 },
                PathStep::Block(0),
            ],
        };
        let inner_w = doc.text_area_at(&inner).width_emu.unwrap();
        assert!(
            inner_w > 0 && inner_w < outer_w / 2,
            "{inner_w} in {outer_w}"
        );

        /* A cell spanning two grid columns offers both, minus its margins. */
        let mut doc = table_doc(3);
        let mut blocks = doc.blocks.clone();
        if let Block::Table(t) = &mut blocks[0] {
            t.rows[0].cells[0].props.grid_span = 2;
            t.rows[0].cells.remove(1);
        }
        doc = doc.with_blocks(blocks);
        let grid = doc.table_at_path(&BlockPath::top(0)).unwrap().grid.clone();
        assert_eq!(
            doc.text_area_at(&cell_path(0)).width_emu,
            Some(i64::from(grid[0] + grid[1] - 216) * 635)
        );
    }

    #[test]
    fn a_cell_without_a_usable_grid_defers_to_the_section() {
        let mut doc = table_doc(2);
        let mut blocks = doc.blocks.clone();
        if let Block::Table(t) = &mut blocks[0] {
            t.grid.clear();
        }
        doc = doc.with_blocks(blocks);
        assert_eq!(
            doc.text_area_at(&cell_path(0)).width_emu,
            doc.text_area_at(&BlockPath::top(1)).width_emu
        );
    }

    #[test]
    fn shrinking_never_scales_up_and_keeps_the_aspect_ratio() {
        /* Fits: untouched. */
        assert_eq!(
            shrink_to_fit(1_143_000, 762_000, Some(5_731_510), None),
            (1_143_000, 762_000)
        );
        /* Wider than the column: width caps, height follows. */
        assert_eq!(
            shrink_to_fit(11_430_000, 5_715_000, Some(5_715_000), None),
            (5_715_000, 2_857_500)
        );
        /* Taller than the page: both scale to the height. */
        assert_eq!(
            shrink_to_fit(1_000_000, 4_000_000, Some(5_000_000), Some(2_000_000)),
            (500_000, 2_000_000)
        );
        /* Width first, then height. */
        assert_eq!(
            shrink_to_fit(8_000_000, 8_000_000, Some(4_000_000), Some(2_000_000)),
            (2_000_000, 2_000_000)
        );
        /* No bound / a degenerate bound is no bound. */
        assert_eq!(shrink_to_fit(7, 9, None, None), (7, 9));
        assert_eq!(shrink_to_fit(7, 9, Some(0), Some(-3)), (7, 9));
        /* A sliver keeps a visible side. */
        assert_eq!(shrink_to_fit(1_000_000, 1, Some(10), None), (10, 1));
        /* A zero side has nothing to scale. */
        assert_eq!(shrink_to_fit(0, 500, Some(10), Some(100)), (0, 100));
    }
}
