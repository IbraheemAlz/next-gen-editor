//! Issue #327 — the font program a PDF embeds for each used face, subset to
//! the glyphs the document actually shows.
//!
//! Subsetting is delegated to the [`subsetter`] crate (MIT OR Apache-2.0 —
//! the subsetter behind Typst / krilla), built with `default-features =
//! false`: its only dependency is then `rustc-hash`. The `variable-fonts`
//! feature (skrifa + write-fonts + kurbo, CFF2 → TrueType instancing) stays
//! off: a style of a variable font comes here as a file without axes
//! (`LoadedFont::still_file`, issue #1329), and a face the subsetter cannot
//! handle simply falls back to full embedding. Measured wasm cost
//! (`wasm-pack build --release`): +67,058 B raw (9,369,160 → 9,436,218 B,
//! still ~6.0 MiB under the 15 MiB gate) / +25,604 B `gzip -9`.
//!
//! # Glyph renumbering
//!
//! A subset font has a fresh, contiguous glyph-id space (`.notdef` stays 0),
//! so every place the PDF names a glyph has to speak the NEW ids: the
//! 2-byte `Tj` codes in the content streams, the `/W` widths array, the
//! `/ToUnicode` CMap and (PDF/A-1b) the `/CIDSet`. [`GlyphCodes`] is the
//! one place that mapping lives — the content emitters ask it for a code
//! as they show a glyph, which assigns new ids in first-use order and so
//! records the exact set of glyphs the subset needs as a side effect.
//! `CIDToGIDMap /Identity` keeps CID == new glyph id, so the code *is* the
//! CID.
//!
//! When a face cannot be subset it falls back to the pre-#327 full
//! embedding: codes are the shaped glyph ids unchanged and the whole font
//! file is embedded — byte-identical to the old output for that face.
//!
//! # Outline flavours (issue #361)
//!
//! [`Outlines`] picks the PDF font type from the face's tables: `glyf`
//! outlines embed as `CIDFontType2` + `FontFile2` (an sfnt), `CFF ` outlines
//! (an `OTTO` `.otf`) as `CIDFontType0` + `FontFile3 /Subtype
//! /CIDFontType0C` carrying the bare CFF program. The subsetter rewrites
//! every CFF subset CID-keyed with an identity charset, so CID == new glyph
//! id there too — the same codes, without a `CIDToGIDMap` (which ISO
//! 32000-1 allows only on `CIDFontType2`).

use std::collections::BTreeMap;
use std::ops::Range;
use subsetter::GlyphRemapper;
use text_pipeline::LoadedFont;

/// Outline flavour of an sfnt font program — decides the PDF font type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outlines {
    /// `glyf` outlines: `CIDFontType2` + `FontFile2`.
    TrueType,
    /// Issue #361 — `CFF ` outlines: `CIDFontType0` + `FontFile3 /Subtype
    /// /CIDFontType0C` (the bare CFF program).
    Cff,
}

impl Outlines {
    /// Detect the flavour from table presence (`glyf` wins, as in the
    /// subsetter itself). Anything else — a bitmap-only face — keeps the
    /// TrueType path it has always taken; of a `CFF2` font only the TrueType
    /// file made of it comes here.
    pub(crate) fn detect(data: &[u8]) -> Self {
        if sfnt_table(data, *b"glyf").is_none() && sfnt_table(data, *b"CFF ").is_some() {
            Self::Cff
        } else {
            Self::TrueType
        }
    }
}

/// Issue #632 — whether a PDF can hold the font: it needs `glyf` or `CFF `
/// outlines. A `CFF2` font has neither, and labelled TrueType it made the file
/// unreadable: a TrueType file is made of it (issue #1329), so its letters must
/// be there to draw.
pub fn can_embed(face: &LoadedFont) -> bool {
    let holds = |tag| sfnt_table(face.data(), tag).is_some();
    holds(*b"glyf") || holds(*b"CFF ") || !face.stands_in_its_file() && face.draws_letters()
}

#[cfg(test)]
thread_local! {
    /// Test hook: make [`subset_program`] reject every face on this thread,
    /// to drive the full-embedding fallback with a font the subsetter would
    /// otherwise accept.
    pub(crate) static REJECT_SUBSET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// How shaped glyph ids become content-stream codes for one font.
#[derive(Debug, Clone)]
pub(crate) enum GlyphCodes {
    /// Full embedding — the code is the shaped glyph id.
    Identity,
    /// Issue #631 — full embedding of a CID-keyed `CFF ` program: a reader
    /// looks a code up in the program's charset, so the code of glyph `g` is
    /// the CID the charset gives it. A glyph without one gets CID 0
    /// (`.notdef`), never the code of another glyph.
    Cids(Vec<u16>),
    /// Subset embedding — glyphs renumbered in first-use order.
    Subset(GlyphRemapper),
}

impl GlyphCodes {
    /// A fresh subsetting map (only `.notdef` assigned, to 0).
    pub(crate) fn subset() -> Self {
        Self::Subset(GlyphRemapper::new())
    }

    /// The codes of the whole program of `face_data`.
    pub(crate) fn whole(face_data: &[u8]) -> Self {
        use rustybuzz::ttf_parser::{GlyphId, cff};
        let program = match Outlines::detect(face_data) {
            Outlines::Cff => sfnt_table(face_data, *b"CFF ").and_then(cff::Table::parse),
            Outlines::TrueType => None,
        };
        /* `glyph_cid` answers for a CID-keyed program alone. */
        match program {
            Some(p) if p.glyph_cid(GlyphId(0)).is_some() => Self::Cids(
                (0..p.number_of_glyphs())
                    .map(|g| p.glyph_cid(GlyphId(g)).unwrap_or(0))
                    .collect(),
            ),
            _ => Self::Identity,
        }
    }

    /// The code for a glyph that is about to be SHOWN — for a subset this
    /// assigns the next new id on first use, which is how the used-glyph
    /// set is collected.
    pub(crate) fn code_for_show(&mut self, gid: u16) -> u16 {
        match self {
            Self::Identity => gid,
            Self::Cids(cids) => cids.get(usize::from(gid)).copied().unwrap_or(0),
            Self::Subset(r) => r.remap(gid),
        }
    }

    /// Re-key a glyph-id → Unicode map by code. A subset drops every glyph
    /// that never reached a content stream (it is not in the font program
    /// at all) and `.notdef` (never shown — `show_run` skips glyph id 0).
    /// Identity keeps the map exactly as harvested.
    pub(crate) fn rekey_unicode(
        &self,
        map: Option<&BTreeMap<u16, Vec<char>>>,
    ) -> Option<BTreeMap<u16, Vec<char>>> {
        let map = map?;
        Some(match self {
            Self::Identity => map.clone(),
            Self::Cids(cids) => map
                .iter()
                .filter_map(|(&gid, chars)| Some((*cids.get(usize::from(gid))?, chars.clone())))
                .filter(|&(cid, _)| cid != 0)
                .collect(),
            Self::Subset(r) => map
                .iter()
                .filter(|&(&gid, _)| gid != 0)
                .filter_map(|(&gid, chars)| r.get(gid).map(|code| (code, chars.clone())))
                .collect(),
        })
    }
}

/// The program embedded for one face, plus what the font dictionaries need
/// to describe it.
pub(crate) struct FontProgram {
    /// Which PDF font type / font-file stream describes `data`.
    pub(crate) outlines: Outlines,
    /// The `FontFile2` payload (an sfnt) or, for [`Outlines::Cff`], the
    /// `FontFile3` one (a bare CFF program).
    pub(crate) data: Vec<u8>,
    /// Glyph count of the embedded program. For a subset this is what the
    /// `/CIDSet` must cover: the requested glyphs plus every composite
    /// component the subsetter's closure pulled in (CID == GID).
    pub(crate) num_glyphs: u16,
    /// Six-letter `ABCDEF` subset tag (ISO 32000-1 §9.6.4) — `None` for a
    /// full embedding, which keeps its plain name.
    pub(crate) subset_tag: Option<String>,
}

/// Subset `face_data` to the glyphs `remapper` recorded. `Err` when the
/// face can't be subset (the caller falls back to full embedding).
pub(crate) fn subset_program(
    id: &str,
    face_data: &[u8],
    remapper: &GlyphRemapper,
) -> Result<FontProgram, subsetter::Error> {
    #[cfg(test)]
    if REJECT_SUBSET.with(std::cell::Cell::get) {
        return Err(subsetter::Error::Unimplemented);
    }
    let sfnt = subsetter::subset(face_data, 0, remapper)?;
    let num_glyphs = sfnt_table(&sfnt, *b"maxp")
        .and_then(|maxp| maxp.get(4..6))
        .map(|b| u16::from_be_bytes([b[0], b[1]]))
        .ok_or(subsetter::Error::SubsetError)?;
    let outlines = Outlines::detect(face_data);
    let data = match outlines {
        Outlines::TrueType => sfnt,
        /* `CIDFontType0C` is the bare CFF program — already CID-keyed with
        an identity charset (CID == new GID) by the subsetter. */
        Outlines::Cff => sfnt_table(&sfnt, *b"CFF ")
            .ok_or(subsetter::Error::SubsetError)?
            .to_vec(),
    };
    Ok(FontProgram {
        outlines,
        data,
        num_glyphs,
        subset_tag: Some(subset_tag(id, remapper)),
    })
}

/// The pre-#327 full embedding: the whole font file, byte-identical to the
/// old output for a TrueType face. A CFF face embeds its bare `CFF `
/// program, shown through [`GlyphCodes::whole`]: the glyph ids of a name-keyed
/// CFF (ISO 32000-1 §9.7.4.2: its CIDs are used as GIDs), the charset's CIDs
/// of a CID-keyed one.
pub(crate) fn full_program(face_data: &[u8]) -> FontProgram {
    let outlines = Outlines::detect(face_data);
    let data = match outlines {
        Outlines::TrueType => face_data,
        Outlines::Cff => sfnt_table(face_data, *b"CFF ").unwrap_or(face_data),
    };
    FontProgram {
        outlines,
        data: data.to_vec(),
        num_glyphs: 0,
        subset_tag: None,
    }
}

/// Deterministic subset tag: six uppercase letters from an FNV-1a hash of
/// the face id and the glyph order. Different subsets of one face in one
/// file get different tags (they differ in glyph order); re-exporting the
/// same document reproduces the same tag, keeping exports byte-stable.
fn subset_tag(id: &str, remapper: &GlyphRemapper) -> String {
    let mut bytes = id.as_bytes().to_vec();
    for gid in remapper.remapped_gids() {
        bytes.extend_from_slice(&gid.to_be_bytes());
    }
    let mut h = crate::fnv1a64(&bytes);
    (0..6)
        .map(|_| {
            let c = b'A' + (h % 26) as u8;
            h /= 26;
            c as char
        })
        .collect()
}

/// The `/CIDSet` bitmap for CIDs `0..num_glyphs`: bit `7 - cid % 8` of
/// byte `cid / 8` set for every CID present (ISO 32000-1 Table 124).
pub(crate) fn cid_set_bytes(num_glyphs: u16) -> Vec<u8> {
    let n = usize::from(num_glyphs);
    let mut bits = vec![0u8; n.div_ceil(8)];
    for cid in 0..n {
        bits[cid / 8] |= 0x80 >> (cid % 8);
    }
    bits
}

/// The table `tag` of an sfnt font (the first face of a collection) —
/// a bounds-checked table-directory lookup, nothing more.
pub(crate) fn sfnt_table(data: &[u8], tag: [u8; 4]) -> Option<&[u8]> {
    data.get(sfnt_range(data, tag)?)
}

/// The big-endian number at `at` in a table.
pub(crate) fn be16(table: &[u8], at: usize) -> Option<u16> {
    let bytes = table.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

pub(crate) fn be32(table: &[u8], at: usize) -> Option<u32> {
    let bytes = table.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// The font file `data` (the first face of a collection) with `replaced` in the
/// place of its own tables of those names. Its checksums are zero: this is what
/// the subsetter reads, never what is embedded.
pub(crate) fn with_tables(data: &[u8], replaced: &[([u8; 4], Vec<u8>)]) -> Option<Vec<u8>> {
    let directory = match data.get(..4)? {
        b"ttcf" => be32(data, 12)? as usize,
        _ => 0,
    };
    let head = data.get(directory..directory.checked_add(12)?)?;
    let count = usize::from(be16(head, 4)?);
    let mut out = head.to_vec();
    let mut tables: Vec<u8> = Vec::with_capacity(data.len());
    let start = 12 + count * 16;
    for i in 0..count {
        let record = directory + 12 + i * 16;
        let tag: [u8; 4] = data.get(record..record + 4)?.try_into().ok()?;
        let table = match replaced.iter().find(|(name, _)| *name == tag) {
            Some((_, table)) => table,
            None => sfnt_table(data, tag)?,
        };
        out.extend(tag);
        out.extend([0; 4]);
        out.extend(u32::try_from(start + tables.len()).ok()?.to_be_bytes());
        out.extend(u32::try_from(table.len()).ok()?.to_be_bytes());
        tables.extend(table);
        tables.resize(tables.len().next_multiple_of(4), 0);
    }
    out.extend(tables);
    Some(out)
}

/// Where in `data` that table stands.
pub(crate) fn sfnt_range(data: &[u8], tag: [u8; 4]) -> Option<Range<usize>> {
    let slice = |at: usize, len: usize| data.get(at..at.checked_add(len)?);
    let be32 = |at: usize| -> Option<usize> {
        slice(at, 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let dir = if slice(0, 4)? == b"ttcf" {
        be32(12)?
    } else {
        0
    };
    let count = slice(dir.checked_add(4)?, 2).map(|b| u16::from_be_bytes([b[0], b[1]]))?;
    for i in 0..usize::from(count) {
        let rec = dir.checked_add(12 + i * 16)?;
        if slice(rec, 4)? == tag {
            let at = be32(rec + 8)?;
            let end = at.checked_add(be32(rec + 12)?)?;
            return (end <= data.len()).then_some(at..end);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn liberation() -> &'static [u8] {
        include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf")
    }

    #[test]
    fn detects_the_outline_flavour() {
        assert_eq!(Outlines::detect(liberation()), Outlines::TrueType);
        let otf = crate::cff_test_font::cff_from_truetype(liberation(), "NGE Synth Sans");
        assert_eq!(Outlines::detect(&otf), Outlines::Cff);
        /* Neither table: the historical TrueType path. */
        assert_eq!(Outlines::detect(b"junk"), Outlines::TrueType);
    }

    #[test]
    fn cff_subset_is_a_bare_cid_keyed_cff_program() {
        let otf = crate::cff_test_font::cff_from_truetype(liberation(), "NGE Synth Sans");
        let face = rustybuzz::ttf_parser::Face::parse(&otf, 0).expect("otf");
        let mut codes = GlyphCodes::subset();
        let gids: Vec<u16> = "Hello"
            .chars()
            .map(|c| face.glyph_index(c).expect("glyph").0)
            .collect();
        for &g in &gids {
            codes.code_for_show(g);
        }
        let GlyphCodes::Subset(r) = &codes else {
            unreachable!("built as a subset")
        };
        let p = subset_program("synth", &otf, r).expect("CFF subsets");
        assert_eq!(p.outlines, Outlines::Cff);
        assert_eq!(&p.data[..4], &[1, 0, 4, 4], "bare CFF header, not an sfnt");
        assert!(p.data.len() * 20 < otf.len(), "{} B", p.data.len());
        /* .notdef + H e l o; CID-keyed with CID == GID throughout. */
        assert_eq!(p.num_glyphs, 5);
        let cff = rustybuzz::ttf_parser::cff::Table::parse(&p.data).expect("CFF parses");
        assert_eq!(cff.number_of_glyphs(), 5);
        for g in 0..5u16 {
            assert_eq!(
                cff.glyph_cid(rustybuzz::ttf_parser::GlyphId(g)),
                Some(g),
                "identity charset"
            );
        }
        /* The full-embedding fallback carries the bare original CFF. */
        let full = full_program(&otf);
        assert_eq!(full.outlines, Outlines::Cff);
        assert_eq!(full.data, sfnt_table(&otf, *b"CFF ").expect("CFF "));
    }

    #[test]
    fn sfnt_table_lookup_is_bounds_checked() {
        assert!(sfnt_table(liberation(), *b"glyf").is_some());
        assert!(sfnt_table(liberation(), *b"zzzz").is_none());
        assert!(sfnt_table(b"garbage", *b"glyf").is_none());
        assert!(sfnt_table(&[], *b"glyf").is_none());
        /* A table record pointing past the end of the data. */
        let mut bogus = liberation()[..12 + 16].to_vec();
        bogus[4..6].copy_from_slice(&1u16.to_be_bytes());
        bogus[12..16].copy_from_slice(b"glyf");
        bogus[20..24].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(sfnt_table(&bogus, *b"glyf").is_none());
    }

    #[test]
    fn cid_set_covers_exactly_the_glyph_count() {
        assert_eq!(cid_set_bytes(0), Vec::<u8>::new());
        assert_eq!(cid_set_bytes(1), vec![0x80]);
        assert_eq!(cid_set_bytes(8), vec![0xFF]);
        assert_eq!(cid_set_bytes(10), vec![0xFF, 0xC0]);
    }

    #[test]
    fn subset_renumbers_and_shrinks() {
        let mut codes = GlyphCodes::subset();
        /* First-use order: 40 → 1, 2 → 2, 40 again → 1. */
        assert_eq!(codes.code_for_show(40), 1);
        assert_eq!(codes.code_for_show(2), 2);
        assert_eq!(codes.code_for_show(40), 1);
        let GlyphCodes::Subset(r) = &codes else {
            unreachable!("built as a subset")
        };
        let p = subset_program("liberation", liberation(), r).expect("liberation subsets");
        assert!(p.data.len() * 20 < liberation().len(), "{}", p.data.len());
        assert!(p.num_glyphs >= 3);
        let tag = p.subset_tag.expect("subset carries a tag");
        assert_eq!(tag.len(), 6);
        assert!(tag.bytes().all(|b| b.is_ascii_uppercase()));
        /* Unicode map: unused glyph 7 and .notdef drop out, used re-key. */
        let mut map = BTreeMap::new();
        map.insert(0u16, vec!['\u{c}']);
        map.insert(2u16, vec!['b']);
        map.insert(7u16, vec!['z']);
        map.insert(40u16, vec!['a']);
        let rekeyed = codes.rekey_unicode(Some(&map)).expect("map");
        assert_eq!(
            rekeyed.into_iter().collect::<Vec<_>>(),
            vec![(1, vec!['a']), (2, vec!['b'])]
        );
        assert_eq!(
            GlyphCodes::Identity.rekey_unicode(Some(&map)),
            Some(map.clone())
        );
    }

    #[test]
    fn garbage_does_not_subset() {
        let r = GlyphRemapper::new();
        assert!(subset_program("x", b"not a font at all", &r).is_err());
    }
}
