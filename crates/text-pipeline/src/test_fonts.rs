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

/// Where the sfnt table directory of `data` lists table `tag`.
fn sfnt_record(data: &[u8], tag: &[u8; 4]) -> Option<usize> {
    let tables = u16::from_be_bytes([*data.get(4)?, *data.get(5)?]);
    (0..usize::from(tables))
        .map(|i| 12 + 16 * i)
        .find(|&record| data.get(record..record + 4) == Some(tag))
}

/// `data`'s table `tag` as `(offset, length)` in the file, from the sfnt
/// table directory; `None` when the face has no such table.
pub fn sfnt_table(data: &[u8], tag: &[u8; 4]) -> Option<(usize, usize)> {
    let u32_at = |at: usize| {
        let bytes = data.get(at..at + 4)?.try_into().ok()?;
        usize::try_from(u32::from_be_bytes(bytes)).ok()
    };
    let record = sfnt_record(data, tag)?;
    Some((u32_at(record + 8)?, u32_at(record + 12)?))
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

/// `data` with a `name` table that holds nothing but the family's name, once
/// per `(Windows language id, name)`: a font of a host (issue #430).
///
/// # Panics
/// When the face has no `name` table.
pub fn renamed(data: &[u8], names: &[(u16, &str)]) -> Vec<u8> {
    const WINDOWS: u16 = 3;
    const UNICODE_BMP: u16 = 1;
    const FAMILY: u16 = 1;
    let count = names.len() as u16;
    let mut table: Vec<u8> = Vec::new();
    let mut text: Vec<u8> = Vec::new();
    let push = |table: &mut Vec<u8>, values: &[u16]| {
        table.extend(values.iter().flat_map(|v| v.to_be_bytes()));
    };
    push(&mut table, &[0, count, 6 + 12 * count]);
    for (language, name) in names {
        let at = text.len() as u16;
        text.extend(name.encode_utf16().flat_map(u16::to_be_bytes));
        let len = text.len() as u16 - at;
        push(
            &mut table,
            &[WINDOWS, UNICODE_BMP, *language, FAMILY, len, at],
        );
    }
    table.extend(text);
    with_table(data, b"name", &table)
}

/// The shipped parts of the colour emoji face (issue #908), each under its id
/// of `ts/public/fonts.json`, in the order the shell asks for them.
pub fn emoji_faces() -> Vec<(String, Vec<u8>)> {
    let fonts = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ts/public/fonts");
    let part = |i: u32| {
        let bytes = std::fs::read(format!("{fonts}/NotoColorEmoji-{i}.ttf")).ok()?;
        Some((format!("noto-emoji-{i}"), bytes))
    };
    (1..).map_while(part).collect()
}

/// `data` with a `cmap` of these characters alone, each drawn with the glyph
/// of the second one: a font for a script none of the shipped ones has
/// (issue #415).
///
/// # Panics
/// When `data` is no font, or has none of the second characters.
pub fn remapped(data: &[u8], chars: &[(char, char)]) -> Vec<u8> {
    let face = rustybuzz::ttf_parser::Face::parse(data, 0).expect("a font");
    let mut chars = chars.to_vec();
    chars.sort_unstable();
    chars.dedup_by_key(|(c, _)| *c);
    let mut table: Vec<u8> = Vec::new();
    for v in [0u16, 1, 3, 10] {
        table.extend(v.to_be_bytes());
    }
    table.extend(12u32.to_be_bytes());
    for v in [12u16, 0] {
        table.extend(v.to_be_bytes());
    }
    let groups = chars.len() as u32;
    for v in [16 + 12 * groups, 0, groups] {
        table.extend(v.to_be_bytes());
    }
    for (c, like) in chars {
        let glyph = face.glyph_index(like).expect("a glyph").0;
        for v in [u32::from(c), u32::from(c), u32::from(glyph)] {
            table.extend(v.to_be_bytes());
        }
    }
    with_table(data, b"cmap", &table)
}

/// `data` with other bytes for its table `tag`.
pub(crate) fn with_table(data: &[u8], tag: &[u8; 4], table: &[u8]) -> Vec<u8> {
    let record = sfnt_record(data, tag).expect("the table exists");
    let mut out = data.to_vec();
    out.resize(out.len().next_multiple_of(4), 0);
    let at = out.len() as u32;
    out[record + 8..record + 12].copy_from_slice(&at.to_be_bytes());
    out[record + 12..record + 16].copy_from_slice(&(table.len() as u32).to_be_bytes());
    out.extend(table);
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

/// `data`, a font with two axes, the first one of weight, with cubic outlines
/// that move along it (`CFF2`, issue #1329): each glyph is a box from 100 to 300
/// and up to 700 units, half as wide again at the far end of the axis.
///
/// # Panics
/// When `data` is no font.
pub fn cubic(data: &[u8]) -> Vec<u8> {
    let long = |n: usize| (n as u32).to_be_bytes();
    let short = |n: i16| n.to_be_bytes();
    let number = |n: i16| [&[28][..], &short(n)].concat();
    /* `n more 1 blend`: n, and so much more at the end of the axis. */
    let blended = |n: i16, more: i16| [number(n), number(more), number(1), vec![16]].concat();
    let glyph = [
        [number(100), number(0), vec![21]].concat(),
        [blended(200, 100), number(700), blended(-200, -100), vec![6]].concat(),
    ]
    .concat();

    let maxp = sfnt_table(data, b"maxp").expect("maxp").0;
    let count = usize::from(u16::from_be_bytes([data[maxp + 4], data[maxp + 5]]));
    let mut glyphs = [&long(count)[..], &[4]].concat();
    for i in 0..=count {
        glyphs.extend(long(1 + i * glyph.len()));
    }
    glyphs.extend(glyph.repeat(count));

    let ends: [i16; 6] = [0, 1 << 14, 1 << 14, 0, 0, 0];
    let regions = [2, 1].into_iter().chain(ends).flat_map(short);
    let store = [&short(1)[..], &long(12), &short(1), &long(28)].concat();
    let store = store.into_iter().chain(regions);
    let store: Vec<u8> = store
        .chain([0, 0, 1, 0].into_iter().flat_map(short))
        .collect();
    let store = [&short(store.len() as i16)[..], &store].concat();
    /* One dictionary, that of an empty `Private`. */
    let dictionaries = [&long(1)[..], &[1, 1, 4, 139, 139, 18]].concat();

    let (top, none) = (5 + 19, 4);
    let at_glyphs = top + none + store.len();
    let at_dictionaries = at_glyphs + glyphs.len();
    let place = |at: usize, operator: &[u8]| [&[29][..], &long(at), operator].concat();
    let table = [
        vec![2, 0, 5, 0, 19],
        place(at_glyphs, &[17]),
        place(at_dictionaries, &[12, 36]),
        place(top + none, &[24]),
        long(0).to_vec(),
        store,
        glyphs,
        dictionaries,
    ]
    .concat();

    let face = rustybuzz::ttf_parser::Face::parse(data, 0).expect("a font");
    let gone = [b"glyf", b"loca", b"gvar", b"HVAR", b"MVAR"];
    let kept = face.raw_face().table_records.into_iter().map(|r| r.tag);
    let mut tables: Vec<([u8; 4], Vec<u8>)> = kept
        .filter(|tag| !gone.iter().any(|gone| tag.to_bytes() == **gone))
        .filter_map(|tag| Some((tag.to_bytes(), face.raw_face().table(tag)?.to_vec())))
        .chain([(*b"CFF2", table)])
        .collect();
    tables.sort_unstable_by_key(|table| table.0);
    crate::still_file::font_file(tables).expect("a file")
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

    /// Issue #430 — the name of a face is the one Windows and Word list it
    /// by: English, whatever language the file puts first.
    #[test]
    fn a_renamed_face_says_its_english_name() {
        let arabic = "\u{062E}\u{0637}";
        let names = [(0x0401, arabic), (0x0409, "HP Simplified")];
        let face = LoadedFont::parse("f".into(), renamed(LIBERATION, &names)).expect("parse");
        assert_eq!(face.family_names(), [arabic, "HP Simplified"]);
        assert_eq!(face.family_name(), Some("HP Simplified"));
        let only = LoadedFont::parse("f".into(), renamed(LIBERATION, &names[..1])).expect("parse");
        assert_eq!(only.family_name(), Some(arabic));
        assert!(face.covers('A'));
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
