//! Issue #707 — font variants synthesized at test time.
//!
//! Few families ship their bold and italic files (`ts/public/fonts.json`
//! `styles`), and no font is committed for a test (the `format-pdf`
//! `cff_test_font` precedent), so a test that needs a certain weight or a
//! family it can name derives one from a shipped face by patching the fields
//! the engine classifies faces by: `OS/2.usWeightClass` (the
//! weight, [`crate::LoadedFont::weight`]) and the `OS/2.fsSelection` italic
//! bit ([`crate::LoadedFont::is_italic`]). Outlines and the `name` table stay
//! as they are, so the variant belongs to its source's family — or, derived
//! from an unrelated face, stands for "a loaded bold face of another family".
//! The bytes only ever live in a test's memory.
//!
//! Public (hidden) so downstream crates' tests (`engine-wasm`) share it;
//! nothing in the engine calls it, so the linker drops it from the wasm
//! artifact.

/// `data`'s table `tag` as `(offset, length)` in the file, from the sfnt
/// table directory; `None` when the face has no such table.
pub fn sfnt_table(data: &[u8], tag: &[u8; 4]) -> Option<(usize, usize)> {
    let u16_at = |at: usize| Some(u16::from_be_bytes([*data.get(at)?, *data.get(at + 1)?]));
    let u32_at = |at: usize| {
        Some(u32::from_be_bytes([
            *data.get(at)?,
            *data.get(at + 1)?,
            *data.get(at + 2)?,
            *data.get(at + 3)?,
        ]))
    };
    for i in 0..usize::from(u16_at(4)?) {
        let record = 12 + 16 * i;
        if data.get(record..record + 4)? == tag {
            let offset = usize::try_from(u32_at(record + 8)?).ok()?;
            let len = usize::try_from(u32_at(record + 12)?).ok()?;
            return Some((offset, len));
        }
    }
    None
}

/// `data` with `bytes` written at `offset` into table `tag`.
///
/// # Panics
/// When the face has no such table or the write would leave it.
pub fn patched(data: &[u8], tag: &[u8; 4], offset: usize, bytes: &[u8]) -> Vec<u8> {
    let (start, len) = sfnt_table(data, tag).expect("the table exists");
    assert!(
        offset + bytes.len() <= len,
        "the patch stays inside the table"
    );
    let mut out = data.to_vec();
    out[start + offset..start + offset + bytes.len()].copy_from_slice(bytes);
    out
}

/// `fsSelection` bits: ITALIC (0), BOLD (5), REGULAR (6).
const FS_ITALIC: u16 = 1;
const FS_BOLD: u16 = 1 << 5;
const FS_REGULAR: u16 = 1 << 6;

/// The variant of the face `data` with weight class `weight` (400
/// regular, 700 bold) and, when `italic`, the italic bit: `OS/2`
/// `usWeightClass` (offset 4) and `fsSelection` (offset 62 — ITALIC,
/// BOLD and REGULAR bits; every other bit, `USE_TYPO_METRICS` included,
/// is kept).
pub fn restyled(data: &[u8], weight: u16, italic: bool) -> Vec<u8> {
    let (os2, _) = sfnt_table(data, b"OS/2").expect("an OS/2 table");
    let fs = u16::from_be_bytes([data[os2 + 62], data[os2 + 63]]);
    let mut fs = fs & !(FS_ITALIC | FS_BOLD | FS_REGULAR);
    if italic {
        fs |= FS_ITALIC;
    }
    if weight >= 600 {
        fs |= FS_BOLD;
    }
    if !italic && weight < 600 {
        fs |= FS_REGULAR;
    }
    let out = patched(data, b"OS/2", 4, &weight.to_be_bytes());
    patched(&out, b"OS/2", 62, &fs.to_be_bytes())
}

/// `data` with every `hmtx` advance width scaled by `permille` / 1000 —
/// a stand-in for a bold file that is WIDER than its regular face (the
/// restyled copy alone keeps the regular advances). Saturates at
/// `u16::MAX`.
pub fn widened(data: &[u8], permille: u32) -> Vec<u8> {
    let (hhea, _) = sfnt_table(data, b"hhea").expect("an hhea table");
    let (hmtx, len) = sfnt_table(data, b"hmtx").expect("an hmtx table");
    let metrics = usize::from(u16::from_be_bytes([data[hhea + 34], data[hhea + 35]]));
    let mut out = data.to_vec();
    for i in 0..metrics.min(len / 4) {
        let at = hmtx + 4 * i;
        let advance = u32::from(u16::from_be_bytes([out[at], out[at + 1]]));
        let scaled = u16::try_from(advance * permille / 1000).unwrap_or(u16::MAX);
        out[at..at + 2].copy_from_slice(&scaled.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LoadedFont;

    const LIBERATION: &[u8] = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");

    #[test]
    fn restyled_faces_classify_as_their_weight_and_slant() {
        let face = |bytes: Vec<u8>| LoadedFont::parse("f".into(), bytes).expect("parse");
        let regular = face(LIBERATION.to_vec());
        assert_eq!(
            (regular.weight(), regular.is_bold(), regular.is_italic()),
            (400, false, false)
        );
        let bold = face(restyled(LIBERATION, 700, false));
        assert_eq!(
            (bold.weight(), bold.is_bold(), bold.is_italic()),
            (700, true, false)
        );
        let italic = face(restyled(LIBERATION, 400, true));
        assert_eq!((italic.is_bold(), italic.is_italic()), (false, true));
        let semi = face(restyled(LIBERATION, 600, true));
        assert_eq!(
            (semi.weight(), semi.is_bold(), semi.is_italic()),
            (600, true, true)
        );
        /* The family is the source's: the name table is untouched. */
        assert_eq!(bold.family_names(), regular.family_names());
        assert!(bold.covers('A'));
    }

    #[test]
    fn widened_faces_shape_wider() {
        use crate::{ShapingDirection, shape_text};
        let face = |bytes: Vec<u8>| LoadedFont::parse("f".into(), bytes).expect("parse");
        let width = |f: &LoadedFont| {
            shape_text(f, "Hello world", ShapingDirection::Ltr, 20.0).total_advance
        };
        let regular = face(LIBERATION.to_vec());
        let wide = face(widened(LIBERATION, 1250));
        let ratio = width(&wide) / width(&regular);
        assert!((ratio - 1.25).abs() < 0.01, "{ratio}");
    }
}
