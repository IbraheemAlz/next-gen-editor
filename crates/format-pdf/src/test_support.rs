//! Issue #258 — the PDF content-stream / string-literal decoder issue #210
//! wrote inside `engine-wasm`'s `toc_pdf_export_tests.rs` to verify the TOC
//! → layout → `format_pdf::export_pdf` pipeline byte-for-byte. Moved here so
//! a second PDF-byte-level test (in either this crate or a downstream one)
//! never has to duplicate it. Public (hidden) only so downstream crates'
//! tests (`engine-wasm`'s TOC / tier-a corpus fixture tests) share it;
//! nothing in the export path calls these, so the linker drops them from
//! the wasm artifact — the same contract as [`crate::test_images`].
//!
//! `flate2` is already a normal (non-dev) dependency of this crate (the
//! export path itself deflates `/FlateDecode` streams), so no Cargo.toml
//! change was needed to share it across the workspace this way.

use std::collections::BTreeMap;
use std::io::Read;

/// Every top-level content-stream object embedded in `pdf`, inflated, in
/// file order. A page's content stream, an embedded `FontFile2` program and
/// a font's `/ToUnicode` CMap are ALL `/FlateDecode` streams
/// (`crates/format-pdf/src/lib.rs`); a content stream is told apart by
/// containing a `BT` (begin-text) operator once inflated — a font program
/// is opaque binary and a CMap's `beginbfchar`/`endcidrange` text never
/// contains that token.
pub fn content_streams(pdf: &[u8]) -> Vec<Vec<u8>> {
    inflated_streams(pdf)
        .into_iter()
        .filter(|decoded| find(decoded, b"BT").is_some() && find(decoded, b"begincmap").is_none())
        .collect()
}

/// Issue #360 — `pdf` as (lossy) text for marker assertions, with the
/// objects of every object stream inflated and appended: a tagged PDF 1.5+
/// export packs its dictionaries (catalog, pages, structure tree, …) into
/// one (`crate::objstm`), so a plain byte search no longer sees them.
pub fn searchable_text(pdf: &[u8]) -> String {
    let mut out = String::from_utf8_lossy(pdf).into_owned();
    let mut cursor = 0usize;
    while let Some(rel) = find(&pdf[cursor..], b"/Type /ObjStm") {
        let at = cursor + rel;
        let Some(s) = find(&pdf[at..], b"stream\n").map(|p| at + p + 7) else {
            break;
        };
        let Some(e) = find(&pdf[s..], b"\nendstream").map(|p| s + p) else {
            break;
        };
        let mut decoded = Vec::new();
        if flate2::read::ZlibDecoder::new(&pdf[s..e])
            .read_to_end(&mut decoded)
            .is_ok()
        {
            out.push('\n');
            out.push_str(&String::from_utf8_lossy(&decoded));
        }
        cursor = e;
    }
    out
}

/// Every `/FlateDecode` stream in `pdf` that inflates cleanly, in file order.
pub(crate) fn inflated_streams(pdf: &[u8]) -> Vec<Vec<u8>> {
    const MARKER: &[u8] = b">>\nstream\n";
    let mut out = Vec::new();
    let mut cursor = 0usize;
    while let Some(rel) = find(&pdf[cursor..], MARKER) {
        let start = cursor + rel + MARKER.len();
        let Some(end_rel) = find(&pdf[start..], b"endstream") else {
            break;
        };
        let raw = &pdf[start..start + end_rel];
        cursor = start + end_rel + b"endstream".len();
        let mut decoded = Vec::new();
        if flate2::read::ZlibDecoder::new(raw)
            .read_to_end(&mut decoded)
            .is_ok()
        {
            out.push(decoded);
        }
    }
    out
}

/// Issue #327 — every `/ToUnicode` CMap embedded in `pdf` (one per font, in
/// file order), parsed into code → text. Subset fonts renumber glyph ids,
/// so a test can no longer compare a content stream's codes against the
/// shaper's glyph ids; it recovers the TEXT the codes stand for instead —
/// exactly what a viewer's copy / text extraction does.
pub fn to_unicode_cmaps(pdf: &[u8]) -> Vec<BTreeMap<u16, String>> {
    inflated_streams(pdf)
        .into_iter()
        .filter(|decoded| find(decoded, b"begincmap").is_some())
        .map(|decoded| parse_bfchar(&decoded))
        .collect()
}

/// The `<code> <utf16-hex>` pairs of every `beginbfchar` … `endbfchar`
/// section (the only form `pdf_writer::types::UnicodeCmap` writes).
pub(crate) fn parse_bfchar(cmap: &[u8]) -> BTreeMap<u16, String> {
    let text = String::from_utf8_lossy(cmap);
    let mut out = BTreeMap::new();
    let mut in_section = false;
    for line in text.lines() {
        let line = line.trim();
        if line.ends_with("beginbfchar") {
            in_section = true;
        } else if line == "endbfchar" {
            in_section = false;
        } else if in_section {
            let mut hex = line.split(['<', '>', ' ']).filter(|part| !part.is_empty());
            let (Some(code), Some(utf16)) = (hex.next(), hex.next()) else {
                continue;
            };
            let Ok(code) = u16::from_str_radix(code, 16) else {
                continue;
            };
            let units: Vec<u16> = (0..utf16.len() / 4)
                .filter_map(|i| u16::from_str_radix(&utf16[i * 4..i * 4 + 4], 16).ok())
                .collect();
            out.insert(code, String::from_utf16_lossy(&units));
        }
    }
    out
}

/// Issue #327 — the distinct faces `pdf` embeds, by `/BaseFont` name with
/// any six-letter `ABCDEF+` subset tag stripped (the `Type0` and `CIDFont`
/// dictionaries both carry the name — deduplicated), in file order.
pub fn embedded_font_names(pdf: &[u8]) -> Vec<String> {
    const KEY: &[u8] = b"/BaseFont /";
    let mut out: Vec<String> = Vec::new();
    let mut cursor = 0usize;
    while let Some(rel) = find(&pdf[cursor..], KEY) {
        let start = cursor + rel + KEY.len();
        let len = pdf[start..]
            .iter()
            .position(|b| b.is_ascii_whitespace() || b"/<>[]()%".contains(b))
            .unwrap_or(pdf.len() - start);
        cursor = start + len;
        let name = String::from_utf8_lossy(&pdf[start..start + len]).into_owned();
        let bytes = name.as_bytes();
        let untagged =
            if bytes.len() > 7 && bytes[6] == b'+' && bytes[..6].iter().all(u8::is_ascii_uppercase)
            {
                name[7..].to_string()
            } else {
                name
            };
        if !out.contains(&untagged) {
            out.push(untagged);
        }
    }
    out
}

/// Decode one text block's codes through a font's `/ToUnicode` map; an
/// unmapped code becomes U+FFFD so a missing mapping fails loudly.
pub fn decode_codes(codes: &[u16], cmap: &BTreeMap<u16, String>) -> String {
    codes
        .iter()
        .map(|code| cmap.get(code).map_or("\u{fffd}", String::as_str))
        .collect()
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// One lexical token of a content stream — as much of ISO 32000-1 §7.2 as
/// the exporter's own output uses.
#[derive(Debug, Clone, PartialEq)]
enum Tok {
    /// A literal `(…)` or hex `<…>` string, decoded.
    Str(Vec<u8>),
    /// A name, without its `/`.
    Name(Vec<u8>),
    DictOpen,
    DictClose,
    /// A number, an operator or an array bracket.
    Word(Vec<u8>),
    /// A whole dictionary operand, reduced to its `/ActualText` (built by
    /// [`stream_pieces`], never by [`tokens`]).
    Dict(Option<Vec<u8>>),
}

fn is_delimiter(b: u8) -> bool {
    b"()<>[]{}/%".contains(&b)
}

/// Tokenize an inflated content stream.
fn tokens(s: &[u8]) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < s.len() {
        let b = s[i];
        if b.is_ascii_whitespace() || b == 0 {
            i += 1;
        } else if b == b'%' {
            while i < s.len() && s[i] != b'\n' && s[i] != b'\r' {
                i += 1;
            }
        } else if b == b'(' {
            let (raw, next) = decode_literal_string(s, i + 1);
            out.push(Tok::Str(raw));
            i = next;
        } else if s[i..].starts_with(b"<<") {
            out.push(Tok::DictOpen);
            i += 2;
        } else if s[i..].starts_with(b">>") {
            out.push(Tok::DictClose);
            i += 2;
        } else if b == b'<' {
            let (raw, next) = decode_hex_string(s, i + 1);
            out.push(Tok::Str(raw));
            i = next;
        } else if b == b'[' || b == b']' {
            out.push(Tok::Word(vec![b]));
            i += 1;
        } else if b == b'/' {
            let start = i + 1;
            i = start;
            while i < s.len() && !s[i].is_ascii_whitespace() && !is_delimiter(s[i]) {
                i += 1;
            }
            out.push(Tok::Name(s[start..i].to_vec()));
        } else {
            let start = i;
            while i < s.len() && !s[i].is_ascii_whitespace() && !is_delimiter(s[i]) {
                i += 1;
            }
            if i == start {
                i += 1; /* a stray delimiter (`>` / `{` / `}`) */
            } else {
                out.push(Tok::Word(s[start..i].to_vec()));
            }
        }
    }
    out
}

/// Parse one inflated content stream into its `BT`..`ET` text objects, each
/// as the sequence of 2-byte (Identity-H CID) glyph ids its `Tj` operators
/// show. `show_run` / `emit_tab_leader_glyphs`
/// (`crates/format-pdf/src/lib.rs`) show exactly one glyph per `Tj`, and a
/// leader-glyph pass opens its OWN nested `BT`/`ET` outside the paragraph's
/// main text object — so an entry paragraph with a leader tab contributes
/// exactly two adjacent blocks in the returned list. Strings inside a
/// dictionary (a marked-content property list: an `/MCID`, an issue #680
/// `/ActualText`) are not shown text and are skipped.
pub fn text_blocks(stream: &[u8]) -> Vec<Vec<u16>> {
    let mut blocks = Vec::new();
    let mut current: Option<Vec<u16>> = None;
    let mut depth = 0usize;
    for tok in tokens(stream) {
        match tok {
            Tok::DictOpen => depth += 1,
            Tok::DictClose => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            Tok::Word(w) if w == b"BT" => current = Some(Vec::new()),
            Tok::Word(w) if w == b"ET" => {
                if let Some(block) = current.take() {
                    blocks.push(block);
                }
            }
            Tok::Str(raw) => {
                if let Some(cur) = current.as_mut() {
                    push_codes(cur, &raw);
                }
            }
            _ => {}
        }
    }
    blocks
}

/// `true` for a numeric operand (`12`, `-3.5`, `.25`), not an operator.
fn is_number(word: &[u8]) -> bool {
    word.first()
        .is_some_and(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.'))
}

/// Decode a PDF text string (ISO 32000-1 §7.9.2.2): UTF-16BE behind a
/// byte-order mark, else PDFDocEncoding (ASCII for what this exporter
/// writes).
fn text_string(raw: &[u8]) -> String {
    match raw.strip_prefix(&[0xFE, 0xFF]) {
        Some(utf16) => {
            let units: Vec<u16> = utf16
                .chunks_exact(2)
                .map(|p| u16::from_be_bytes([p[0], p[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        }
        None => raw.iter().map(|&b| b as char).collect(),
    }
}

/// Issue #680 — what a reader's text extraction sees in `pdf`, per content
/// stream (one per page, in page order): the shown text as PIECES in
/// content order — each `Tj`'s codes decoded through the `/ToUnicode` CMap
/// of the font its `Tf` selected (an unmapped code is U+FFFD), and each
/// `/ActualText` marked-content sequence as ONE piece that replaces every
/// glyph it encloses (ISO 32000-1 §14.9.4). A text object's end is a
/// `"\n"` piece.
///
/// The exporter names its fonts `F0`, `F1`, … and writes their CMaps in
/// that order, so `/Fi` decodes through the i-th CMap of
/// [`to_unicode_cmaps`]. Pieces are in VISUAL order: an RTL line's
/// pieces read right to left (reverse them for the logical text).
pub fn extracted_pieces(pdf: &[u8]) -> Vec<Vec<String>> {
    let cmaps = to_unicode_cmaps(pdf);
    content_streams(pdf)
        .iter()
        .map(|stream| stream_pieces(stream, &cmaps))
        .collect()
}

/// Issue #680 — [`extracted_pieces`] joined: the text a reader copies out
/// of each page (left-to-right text reads in logical order).
pub fn extracted_text(pdf: &[u8]) -> Vec<String> {
    extracted_pieces(pdf)
        .into_iter()
        .map(|pieces| pieces.concat())
        .collect()
}

/// A dictionary operand being read by [`stream_pieces`].
struct DictRead {
    /// Nesting depth (1 = the operand's own dictionary).
    depth: usize,
    /// The last key seen at depth 1.
    key: Option<Vec<u8>>,
    /// Its `/ActualText`, once read.
    actual: Option<Vec<u8>>,
}

fn stream_pieces(stream: &[u8], cmaps: &[BTreeMap<u16, String>]) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut operands: Vec<Tok> = Vec::new();
    /* The open marked-content sequences: `true` when one replaces its
    content with an `/ActualText`. */
    let mut marked: Vec<bool> = Vec::new();
    let mut font: Option<usize> = None;
    let mut dict: Option<DictRead> = None;
    for tok in tokens(stream) {
        if let Some(DictRead { depth, key, actual }) = dict.as_mut() {
            match tok {
                Tok::DictOpen => *depth += 1,
                Tok::DictClose => {
                    *depth -= 1;
                    if *depth == 0 {
                        operands.push(Tok::Dict(actual.take()));
                        dict = None;
                    }
                }
                Tok::Name(n) if *depth == 1 => *key = Some(n),
                Tok::Str(s) if *depth == 1 && key.as_deref() == Some(b"ActualText") => {
                    *actual = Some(s);
                }
                _ => {}
            }
            continue;
        }
        match tok {
            Tok::DictOpen => {
                dict = Some(DictRead {
                    depth: 1,
                    key: None,
                    actual: None,
                });
            }
            Tok::Word(w) if is_number(&w) || w == b"[" || w == b"]" => operands.push(Tok::Word(w)),
            Tok::Word(op) => {
                let replaced = marked.iter().any(|&m| m);
                match op.as_slice() {
                    b"Tf" => {
                        font = operands.iter().rev().find_map(|t| match t {
                            Tok::Name(n) => std::str::from_utf8(n)
                                .ok()
                                .and_then(|n| n.strip_prefix('F'))
                                .and_then(|i| i.parse().ok()),
                            _ => None,
                        });
                    }
                    b"Tj" if !replaced => {
                        if let Some(Tok::Str(raw)) = operands.last() {
                            let mut codes = Vec::new();
                            push_codes(&mut codes, raw);
                            pieces.push(match font.and_then(|f| cmaps.get(f)) {
                                Some(cmap) => decode_codes(&codes, cmap),
                                None => "\u{fffd}".repeat(codes.len()),
                            });
                        }
                    }
                    b"BMC" => marked.push(false),
                    b"BDC" => {
                        let actual = match operands.last() {
                            Some(Tok::Dict(Some(text))) if !replaced => Some(text_string(text)),
                            _ => None,
                        };
                        marked.push(actual.is_some());
                        pieces.extend(actual);
                    }
                    b"EMC" => {
                        marked.pop();
                    }
                    b"ET" => pieces.push("\n".to_string()),
                    _ => {}
                }
                operands.clear();
            }
            other => operands.push(other),
        }
    }
    pieces
}

fn push_codes(out: &mut Vec<u16>, raw: &[u8]) {
    for pair in raw.chunks_exact(2) {
        out.push(u16::from_be_bytes([pair[0], pair[1]]));
    }
}

/// `s[start..]` begins right after the opening `(`. Returns the decoded
/// bytes and the index right after the closing `)`.
fn decode_literal_string(s: &[u8], start: usize) -> (Vec<u8>, usize) {
    let mut out = Vec::new();
    let mut i = start;
    /* pdf-writer leaves BALANCED parentheses unescaped (`Str`): a nested
    `(` is string content up to its own `)`. */
    let mut depth = 0usize;
    while i < s.len() {
        match s[i] {
            b')' if depth == 0 => {
                i += 1;
                break;
            }
            b')' => {
                depth -= 1;
                out.push(b')');
                i += 1;
            }
            b'(' => {
                depth += 1;
                out.push(b'(');
                i += 1;
            }
            b'\\' => {
                i += 1;
                match s.get(i) {
                    Some(b'n') => {
                        out.push(b'\n');
                        i += 1;
                    }
                    Some(b'r') => {
                        out.push(b'\r');
                        i += 1;
                    }
                    Some(b't') => {
                        out.push(b'\t');
                        i += 1;
                    }
                    Some(b'\x08') | Some(b'b') => {
                        out.push(0x08);
                        i += 1;
                    }
                    Some(b'f') => {
                        out.push(0x0c);
                        i += 1;
                    }
                    Some(b'(') => {
                        out.push(b'(');
                        i += 1;
                    }
                    Some(b')') => {
                        out.push(b')');
                        i += 1;
                    }
                    Some(b'\\') => {
                        out.push(b'\\');
                        i += 1;
                    }
                    Some(d) if (b'0'..=b'7').contains(d) => {
                        let mut val: u32 = 0;
                        let mut n = 0;
                        while n < 3 && s.get(i).is_some_and(|c| (b'0'..=b'7').contains(c)) {
                            val = val * 8 + u32::from(s[i] - b'0');
                            i += 1;
                            n += 1;
                        }
                        out.push(val as u8);
                    }
                    _ => {}
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    (out, i)
}

/// `s[start..]` begins right after the opening `<`. Returns the decoded
/// bytes and the index right after the closing `>`.
fn decode_hex_string(s: &[u8], start: usize) -> (Vec<u8>, usize) {
    let mut hex = Vec::new();
    let mut i = start;
    while i < s.len() && s[i] != b'>' {
        if s[i].is_ascii_hexdigit() {
            hex.push(s[i]);
        }
        i += 1;
    }
    if i < s.len() {
        i += 1;
    }
    let out = hex
        .chunks(2)
        .map(|pair| {
            let hi = (pair[0] as char).to_digit(16).unwrap_or(0) as u8;
            let lo = pair
                .get(1)
                .and_then(|&b| (b as char).to_digit(16))
                .unwrap_or(0) as u8;
            (hi << 4) | lo
        })
        .collect();
    (out, i)
}

/// Issue #258 — a format-pdf-side consumer of this module, proving it is
/// genuinely SHARED (not just relocated for `engine-wasm`'s sole benefit):
/// export a one-paragraph page and recover its glyph ids straight from the
/// PDF bytes via [`content_streams`] / [`text_blocks`], the same technique
/// `engine-wasm`'s TOC fixture test now imports from here.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::PdfProfile;
    use layout::{
        HeaderRole, LayoutBlock, Margins, NoteBand, PageBox, ParagraphConfig, Size, StyleSpan,
        layout_paragraph,
    };
    use std::collections::HashMap;
    use std::sync::Arc;
    use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

    fn liberation_stack() -> FontStack {
        let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
        let face = LoadedFont::parse("liberation".into(), bytes).expect("parse font");
        let mut faces: HashMap<String, Arc<LoadedFont>> = HashMap::new();
        faces.insert("liberation".to_string(), Arc::new(face));
        FontStack::from_faces(faces, "liberation")
    }

    #[test]
    fn content_streams_and_text_blocks_decode_a_real_export() {
        let stack = liberation_stack();
        let mut para = layout_paragraph(ParagraphConfig {
            text: "Hi",
            fonts: &stack,
            spans: &[StyleSpan {
                start: 0,
                end: 2,
                px_size: 24.0,
                color: [0, 0, 0, 255],
                bold: false,
                italic: false,
                underline: engine::UnderlineStyle::None,
                strike: false,
                bg_color: None,
                font_family: None,
                caps_transform: false,
                baseline_shift_px: 0.0,
                cs: None,
                fx: Default::default(),
            }],
            base_direction: ShapingDirection::Ltr,
            max_width: 400.0,
            line_height: 30.0,
            line_height_exact: false,
            alignment: Alignment::Start,
            indent_start_px: 0.0,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: None,
            px_size_for_marker: 12.0,
            inline_objects: &[],
            tab_stops_px: &[],
            default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
            font_line: None,
            hyphenation: None,
            breaks: Default::default(),
        });
        para.source_paragraph_id = 0;
        let page = PageBox {
            size: Size {
                width: 400.0,
                height: 200.0,
            },
            margins: Margins::uniform(36.0),
            scale: 1.0,
            blocks: vec![LayoutBlock::Paragraph(para)],
            header: None,
            footer: None,
            header_offset: 18.0,
            footer_offset: 18.0,
            footnotes: NoteBand::default(),
            endnotes: NoteBand::default(),
            hf_role: HeaderRole::Default,
            page_number: 1,
            floats: Vec::new(),
            decor: Default::default(),
        };
        let mut out = Vec::new();
        crate::export_pdf(
            std::slice::from_ref(&page),
            &stack,
            &["Hi"],
            PdfProfile::Plain,
            &mut out,
        )
        .expect("export");

        let streams = content_streams(&out);
        assert!(!streams.is_empty(), "no content stream decoded");
        let blocks: Vec<Vec<u16>> = streams.iter().flat_map(|s| text_blocks(s)).collect();
        assert!(!blocks.is_empty(), "no BT/ET text block decoded");
        /* Issue #327 — the font is a subset, so the codes are its
        renumbered ids (first use: 'H' → 1, 'i' → 2), and they decode
        back to the source text through the font's `/ToUnicode`. */
        assert!(
            blocks.contains(&vec![1, 2]),
            "expected the subset codes [1, 2] among decoded blocks {blocks:?}"
        );
        let cmaps = to_unicode_cmaps(&out);
        assert_eq!(cmaps.len(), 1, "one font, one /ToUnicode CMap");
        let texts: Vec<String> = blocks.iter().map(|b| decode_codes(b, &cmaps[0])).collect();
        assert!(texts.iter().any(|t| t == "Hi"), "decoded blocks {texts:?}");
    }
}
