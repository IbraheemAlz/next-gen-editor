//! Issue #730 — Word's symbol-font bullets end to end: a document with
//! the stock `Symbol` / `Wingdings` lists, a Symbol-font run and a
//! `<w:sym>` (`format_docx::test_fixtures::symbol_bullets_docx`) read,
//! laid out, painted, mirrored for assistive technology and copied. The
//! stored text is Word's private-use codes throughout; what a reader (the
//! page, the a11y mirror, the clipboard's plain text) sees is the
//! character each code stands for.

use super::*;
use format_docx::test_fixtures::{
    SYMBOL_BULLET_ITEMS, SYMBOL_BULLET_MARKERS, SYMBOL_RUN_TEXT, SYMBOL_SYM_TEXT,
    symbol_bullets_docx, symbol_bullets_numbering_xml,
};
use render::scene::DisplayCmd;

/// The test engine's only face (Liberation Sans).
const FACE: &str = "test-latin";

fn archive() -> format_docx::DocxArchive {
    format_docx::read_docx(&symbol_bullets_docx()).expect("read")
}

fn engine() -> Engine {
    tests::test_engine_with_doc(archive().document)
}

fn glyph_of(engine: &Engine, ch: char) -> u16 {
    engine
        .fonts
        .get(FACE)
        .and_then(|f| f.glyph_id(ch))
        .unwrap_or_else(|| panic!("{ch:?} has no glyph in the test face"))
}

fn paragraph_boxes(pages: &[PageBox]) -> Vec<&ParagraphBox> {
    pages
        .iter()
        .flat_map(|p| p.blocks.iter())
        .filter_map(|b| b.as_paragraph())
        .collect()
}

/// Acceptance (#730): every list level of the package paints a marker
/// glyph — the Symbol bullet is the bullet, the Wingdings square the
/// small black square, the ones the shipped faces cannot draw (check mark,
/// arrowhead: no Dingbats face) the visible stand-in, never nothing — and
/// the marker TEXT is the readable character.
#[test]
fn word_symbol_bullets_paint_a_marker_glyph_on_every_level() {
    let engine = engine();
    let (pages, _, _, info) = engine.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    let paras = paragraph_boxes(&pages);
    assert_eq!(paras.len(), 7);
    let stand_in = glyph_of(&engine, engine::run_content::UNKNOWN_SYMBOL);
    let expected_glyph = [
        glyph_of(&engine, '\u{2022}'),
        glyph_of(&engine, 'o'),
        glyph_of(&engine, '\u{25AA}'),
        stand_in, // ✔ — no loaded face
        stand_in, // ➢ — no loaded face
    ];
    let scene = render::scene::build_document_scene(&pages, 0.0);
    for i in 0..5 {
        let marker = paras[i]
            .marker
            .as_ref()
            .unwrap_or_else(|| panic!("marker {i}"));
        assert_eq!(marker.text, SYMBOL_BULLET_MARKERS[i], "marker {i}");
        let ids: Vec<u16> = marker
            .line
            .runs
            .iter()
            .flat_map(|r| r.glyphs.iter().map(|g| g.id))
            .collect();
        assert_eq!(ids, vec![expected_glyph[i]], "marker {i} glyph");
        assert_ne!(ids[0], 0, "marker {i} must paint");
        /* The display list carries it: a one-glyph run at the marker's
        gutter, before the paragraph's own text starts. */
        let drawn = scene.cmds.iter().any(|c| match c {
            DisplayCmd::DrawGlyphRun(run) => {
                run.glyphs.len() == 1 && run.glyphs[0].glyph_id == expected_glyph[i]
            }
            _ => false,
        });
        assert!(drawn, "the display list paints marker {i}");
    }
}

/// The stored text is untouched: the paragraphs keep Word's codes, the
/// numbering levels their `lvlText` and face, and a save is byte-faithful
/// for the numbering part and every paragraph.
#[test]
fn the_stored_text_stays_what_word_wrote() {
    let engine = engine();
    let doc = engine.undo.current().clone();
    for (i, item) in (0_u32..).zip(SYMBOL_BULLET_ITEMS.iter()) {
        assert_eq!(doc.nth_paragraph(i).unwrap().text, *item);
    }
    assert_eq!(doc.nth_paragraph(5).unwrap().text, SYMBOL_RUN_TEXT);
    assert_eq!(doc.nth_paragraph(6).unwrap().text, SYMBOL_SYM_TEXT);
    assert_eq!(doc.numbering.level_for(1, 0).unwrap().lvl_text, "\u{F0B7}");
    let saved = format_docx::save_docx(&doc).expect("save");
    let again = format_docx::read_docx(&saved).expect("re-read");
    let numbering = again
        .other_entries
        .iter()
        .find(|(n, _)| n == "word/numbering.xml")
        .map(|(_, b)| b.as_slice())
        .expect("numbering part");
    assert_eq!(numbering, symbol_bullets_numbering_xml().as_bytes());
    for i in 0..7 {
        assert_eq!(
            again.document.nth_paragraph(i).unwrap().text,
            doc.nth_paragraph(i).unwrap().text
        );
    }
}

fn paragraph_text(nodes: &[A11yNode], idx: usize) -> String {
    let A11yNode::Paragraph(p) = &nodes[idx] else {
        panic!("node {idx} is not a paragraph");
    };
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

/// The a11y mirror reads the Symbol run as `•` and the Wingdings `<w:sym>`
/// as `▪`; the text around them is as it is.
#[test]
fn the_a11y_mirror_shows_the_mapped_characters() {
    let engine = engine();
    let nodes = engine.build_a11y_nodes();
    assert_eq!(paragraph_text(&nodes, 5), "\u{2022} after the symbol run");
    assert_eq!(paragraph_text(&nodes, 6), "\u{25AA} after the sym");
    /* The list paragraphs hold their item text (the mirror has no marker
    slot — the marker is page decoration). */
    assert_eq!(paragraph_text(&nodes, 0), SYMBOL_BULLET_ITEMS[0]);
    /* The mirror is derived: the document still holds the codes. */
    assert_eq!(
        engine.undo.current().nth_paragraph(5).unwrap().text,
        SYMBOL_RUN_TEXT
    );
}

/// A copy of the symbol paragraphs puts the mapped characters on the
/// clipboard's plain text, as does the whole-document plain text; HTML and
/// the `.docx` fragment keep the stored codes (they round-trip into the
/// same editor).
#[test]
fn the_clipboard_plain_text_carries_the_mapped_characters() {
    let mut engine = engine();
    let copy = |engine: &mut Engine, para: u32, len: usize| {
        engine.selection = Some(SelectionState {
            anchor: bpos_top(para, 0),
            caret: bpos_top(para, len as u32),
            ideal_x: None,
            kind: SelectionKind::Linear,
        });
        let Event::ClipboardPayload { plain, html, .. } =
            engine.do_get_selection_as_clipboard(false)
        else {
            panic!("expected ClipboardPayload");
        };
        (plain, html)
    };
    let (plain, html) = copy(&mut engine, 5, SYMBOL_RUN_TEXT.len());
    assert_eq!(plain, "\u{2022} after the symbol run");
    assert!(
        html.contains('\u{F0B7}'),
        "html keeps the stored code: {html}"
    );
    let (plain, _) = copy(&mut engine, 6, SYMBOL_SYM_TEXT.len());
    assert_eq!(plain, "\u{25AA} after the sym");
    /* A selection that STARTS inside the run reads the same way. */
    engine.selection = Some(SelectionState {
        anchor: bpos_top(5, 0),
        caret: bpos_top(5, 3),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
    let Event::ClipboardPayload { plain, .. } = engine.do_get_selection_as_clipboard(false) else {
        panic!("expected ClipboardPayload");
    };
    assert_eq!(plain, "\u{2022}");
    let whole = engine.undo.current().to_plain_text();
    assert!(
        whole.ends_with("\u{2022} after the symbol run\n\u{25AA} after the sym"),
        "{whole:?}"
    );
}

/// Typing after the symbol keeps working: a character inserted in the
/// middle of the paragraph lands at the caret's stored byte, so the
/// private-use code is never split (the layout cuts pieces at its bytes).
#[test]
fn editing_next_to_a_symbol_run_keeps_the_code_whole() {
    let mut engine = engine();
    engine.selection = Some(SelectionState {
        anchor: bpos_top(5, 3),
        caret: bpos_top(5, 3),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
    let reply = engine.do_insert_text_interactive(bpos_top(5, 3), "Z".into());
    assert!(!matches!(reply, Event::Error { .. }), "{reply:?}");
    let doc = engine.undo.current().clone();
    assert_eq!(
        doc.nth_paragraph(5).unwrap().text,
        format!("\u{F0B7}Z{}", &SYMBOL_RUN_TEXT[3..])
    );
    let (pages, _, _, _) = engine.build_pages(1.0, false, None).expect("layout");
    assert_eq!(paragraph_boxes(&pages).len(), 7);
}

/// Issue #764 — PDF text extraction: the glyph a Symbol run draws is the
/// bullet and extracts as `•` (never the stored U+F0B7), a Wingdings
/// `<w:sym>` extracts as `▪` (never the U+FFFC anchor), and the list
/// markers extract as what they read as — through the glyphs' `/ToUnicode`
/// and, where a glyph is shared or a stand-in, an `/ActualText`.
#[test]
fn pdf_text_extraction_reads_the_mapped_characters() {
    let engine = engine();
    for profile in [format_pdf::PdfProfile::Plain, format_pdf::PdfProfile::A2u] {
        let Event::PdfExported { bytes, .. } = engine.do_export_pdf(profile) else {
            panic!("ExportPdf must succeed for {profile:?}");
        };
        let pages = format_pdf::test_support::extracted_text(&bytes);
        let text = pages.concat();
        assert!(
            text.contains("\u{2022} after the symbol run"),
            "{profile:?}: the Symbol run extracts as the bullet: {text:?}"
        );
        assert!(
            text.contains("\u{25AA} after the sym"),
            "{profile:?}: the Wingdings <w:sym> extracts as the square: {text:?}"
        );
        for stored in ['\u{F0B7}', '\u{F0A7}', '\u{FFFC}'] {
            assert!(
                !text.contains(stored),
                "{profile:?}: the stored code {stored:?} leaks into the text layer: {text:?}"
            );
        }
        /* The list markers: the Symbol bullet reads as the bullet, the
        Wingdings check mark (drawn as the stand-in square — no face has
        it) still extracts as the check mark. */
        assert!(text.contains("\u{2022}"), "{profile:?}: {text:?}");
        assert!(
            text.contains('\u{2714}'),
            "{profile:?}: the stand-in square extracts as the check mark: {text:?}"
        );
        assert!(text.contains("Symbol bullet item"), "{profile:?}: {text:?}");
    }
}
