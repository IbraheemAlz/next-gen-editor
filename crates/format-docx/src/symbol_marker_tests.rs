//! Issue #730 — Word's default bullet is `lvlText` U+F0B7 in the `Symbol`
//! font. The numbering reader keeps the level's font, the marker resolver
//! (both the `.docx` one and the engine's own re-stamp) reads the code
//! through the symbol-font table, and NONE of it touches the stored text:
//! `numbering.xml` and `document.xml` come back byte for byte.

use crate::parts::numbering::parse_numbering_xml;
use crate::test_fixtures::{
    SYMBOL_BULLET_ITEMS, SYMBOL_BULLET_MARKERS, SYMBOL_BULLET_STORED, SYMBOL_RUN_TEXT,
    SYMBOL_SYM_TEXT, symbol_bullets_docx, symbol_bullets_numbering_xml,
};
use crate::{read_docx, write_docx};

fn paragraphs(doc: &engine::DocumentTree) -> Vec<&engine::Paragraph> {
    doc.blocks
        .iter()
        .filter_map(engine::Block::as_paragraph)
        .collect()
}

fn entry<'a>(archive: &'a crate::opc::archive::DocxArchive, name: &str) -> &'a [u8] {
    archive
        .other_entries
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, b)| b.as_slice())
        .unwrap_or_else(|| panic!("{name} missing"))
}

/// The level reader keeps the face of `<w:lvl><w:rPr><w:rFonts>` — the
/// first of ascii / hAnsi / cs / eastAsia the level names.
#[test]
fn the_numbering_reader_keeps_the_marker_font() {
    let defs = parse_numbering_xml(symbol_bullets_numbering_xml().as_bytes()).expect("parse");
    let font = |num_id, ilvl| {
        defs.level_for(num_id, ilvl)
            .unwrap_or_else(|| panic!("level {num_id}/{ilvl}"))
            .marker_font
            .as_deref()
    };
    assert_eq!(font(1, 0), Some("Symbol"));
    assert_eq!(font(1, 1), Some("Courier New"));
    assert_eq!(font(1, 2), Some("Wingdings"));
    assert_eq!(font(2, 0), Some("Wingdings"));
    assert_eq!(font(2, 1), Some("Wingdings"));
    /* The stored `lvlText` is read verbatim — the private-use code. */
    for (num_id, ilvl, stored) in [(1, 0, 0), (1, 1, 1), (1, 2, 2), (2, 0, 3), (2, 1, 4)] {
        assert_eq!(
            defs.level_for(num_id, ilvl).unwrap().lvl_text,
            SYMBOL_BULLET_STORED[stored]
        );
    }
    /* A level that names no face (or only the cs slot) is read too. */
    let xml = "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
        <w:abstractNum w:abstractNumId=\"0\">\
        <w:lvl w:ilvl=\"0\"><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"x\"/></w:lvl>\
        <w:lvl w:ilvl=\"1\"><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"x\"/>\
        <w:rPr><w:rFonts w:cs=\"Symbol\" w:eastAsia=\"Other\"/></w:rPr></w:lvl>\
        <w:lvl w:ilvl=\"2\"><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"x\"/>\
        <w:rPr><w:b/><w:color w:val=\"FF0000\"/></w:rPr></w:lvl>\
        </w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num></w:numbering>";
    let defs = parse_numbering_xml(xml.as_bytes()).expect("parse");
    assert_eq!(defs.level_for(1, 0).unwrap().marker_font, None);
    assert_eq!(
        defs.level_for(1, 1).unwrap().marker_font.as_deref(),
        Some("Symbol")
    );
    assert_eq!(defs.level_for(1, 2).unwrap().marker_font, None);
}

/// Acceptance (#730): every Word-authored bullet of the package stamps a
/// readable marker — `•` for the Symbol bullet, `▪` / `✔` / `➢` for the
/// Wingdings ones, the Courier New `o` as it is — while the paragraphs'
/// text and the numbering part are exactly what Word wrote.
#[test]
fn word_symbol_bullets_stamp_readable_markers_and_the_stored_text_is_untouched() {
    let bytes = symbol_bullets_docx();
    let archive = read_docx(&bytes).expect("read");
    let paras = paragraphs(&archive.document);
    assert_eq!(paras.len(), 7);
    for i in 0..5 {
        assert_eq!(paras[i].text, SYMBOL_BULLET_ITEMS[i]);
        assert_eq!(
            paras[i].resolved_marker.as_deref(),
            Some(SYMBOL_BULLET_MARKERS[i]),
            "list paragraph {i}"
        );
    }
    /* The model's levels keep the stored code and the face. */
    let lvl = archive.document.numbering.level_for(1, 0).expect("level");
    assert_eq!(lvl.lvl_text, "\u{F0B7}");
    assert_eq!(lvl.marker_font.as_deref(), Some("Symbol"));
    /* The run text is the stored private-use code, not its reading. */
    assert_eq!(paras[5].text, SYMBOL_RUN_TEXT);
    assert_eq!(paras[6].text, SYMBOL_SYM_TEXT);
    /* numbering.xml rides the passthrough: the exact bytes Word wrote. */
    assert_eq!(
        entry(&archive, "word/numbering.xml"),
        symbol_bullets_numbering_xml().as_bytes()
    );
}

/// The engine's own re-stamp (what an Enter / toggle refresh runs over the
/// converted definitions) reads the same markers as the `.docx` reader's.
#[test]
fn the_engine_restamp_reads_the_same_markers() {
    let archive = read_docx(&symbol_bullets_docx()).expect("read");
    let doc = &archive.document;
    let items: Vec<_> = paragraphs(doc).iter().map(|p| p.list_item).collect();
    let stamped = engine::numbering::compute_markers(&items, &doc.numbering);
    for i in 0..5 {
        assert_eq!(
            stamped[i].0.as_deref(),
            Some(SYMBOL_BULLET_MARKERS[i]),
            "list paragraph {i}"
        );
    }
    assert_eq!(stamped[5].0, None);
}

/// A level that names no symbol face keeps the private-use code as is —
/// the table answers only for the faces it knows (a `Courier New` `o`
/// stays `o`, a Symbol-less U+F0B7 is not guessed at).
#[test]
fn only_symbol_faces_are_read_through_the_table() {
    let xml = "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
        <w:abstractNum w:abstractNumId=\"0\">\
        <w:lvl w:ilvl=\"0\"><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{F0B7}\"/></w:lvl>\
        <w:lvl w:ilvl=\"1\"><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{F0B7}\"/>\
        <w:rPr><w:rFonts w:ascii=\"Calibri\"/></w:rPr></w:lvl>\
        <w:lvl w:ilvl=\"2\"><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{F0B7}\"/>\
        <w:rPr><w:rFonts w:ascii=\"symbol\"/></w:rPr></w:lvl>\
        </w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num></w:numbering>";
    let defs = parse_numbering_xml(xml.as_bytes()).expect("parse");
    let marker =
        |ilvl: u8| crate::numbering_resolver::render_marker(1, ilvl, &defs, &Default::default());
    assert_eq!(marker(0).as_deref(), Some("\u{F0B7}"));
    assert_eq!(marker(1).as_deref(), Some("\u{F0B7}"));
    assert_eq!(
        marker(2).as_deref(),
        Some("\u{2022}"),
        "case-insensitive face"
    );
}

/// A zero-edit save writes every part back unchanged: the stored private-
/// use text and the fonts survive the round trip.
#[test]
fn a_zero_edit_resave_is_byte_identical() {
    let bytes = symbol_bullets_docx();
    let archive = read_docx(&bytes).expect("read");
    let saved = write_docx(&archive, &archive.document).expect("write");
    let again = read_docx(&saved).expect("re-read");
    for (name, original) in &archive.other_entries {
        assert_eq!(
            entry(&again, name),
            original.as_slice(),
            "{name} changed on a zero-edit save"
        );
    }
    let before: Vec<_> = paragraphs(&archive.document)
        .iter()
        .map(|p| p.text.clone())
        .collect();
    let after: Vec<_> = paragraphs(&again.document)
        .iter()
        .map(|p| p.text.clone())
        .collect();
    assert_eq!(before, after);
    let markers: Vec<_> = paragraphs(&again.document)
        .iter()
        .map(|p| p.resolved_marker.clone())
        .collect();
    assert_eq!(markers[0].as_deref(), Some("\u{2022}"));
}

/// When an engine edit makes `numbering.xml` regenerate (a list toggle
/// synthesizing a definition), the levels Word wrote keep their face: a
/// `lvlText` U+F0B7 without `Symbol` would be a stray private-use glyph.
#[test]
fn a_regenerated_numbering_part_keeps_the_marker_fonts() {
    let archive = read_docx(&symbol_bullets_docx()).expect("read");
    let mut doc = archive.document.clone();
    doc.numbering.dirty = true;
    let saved = write_docx(&archive, &doc).expect("write");
    let again = read_docx(&saved).expect("re-read");
    let numbering = entry(&again, "word/numbering.xml");
    assert_ne!(
        numbering,
        symbol_bullets_numbering_xml().as_bytes(),
        "the part regenerated"
    );
    let defs = parse_numbering_xml(numbering).expect("parse");
    let level = |num_id, ilvl| defs.level_for(num_id, ilvl).expect("level");
    assert_eq!(level(1, 0).lvl_text, "\u{F0B7}");
    assert_eq!(level(1, 0).marker_font.as_deref(), Some("Symbol"));
    assert_eq!(level(1, 1).marker_font.as_deref(), Some("Courier New"));
    assert_eq!(level(2, 0).marker_font.as_deref(), Some("Wingdings"));
    assert_eq!(level(2, 0).lvl_text, "\u{F0FC}");
    /* And the markers it stamps are the same readable ones. */
    let markers: Vec<_> = paragraphs(&again.document)
        .iter()
        .take(5)
        .map(|p| p.resolved_marker.clone().unwrap_or_default())
        .collect();
    assert_eq!(markers, SYMBOL_BULLET_MARKERS);
}
