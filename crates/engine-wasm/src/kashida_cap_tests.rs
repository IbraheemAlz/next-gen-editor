//! Issue #1159 — a line that asks for more Kashida strokes than a line may hold
//! says so in the notes of the paint, wherever it stands, and also when its
//! paragraph comes out of the cache.

use super::*;
use crate::field_reshape_decor_tests::two_page_doc_with_header;
use crate::font_substitution_tests::engine_with_editor_faces;
use format_docx::test_fixtures::{note_reference, note_separators, note_xml, notes_docx};

/// Two letters at 1 % of their width, and behind them a word that takes the
/// next line: the first one is drawn out.
const DRAWN_OUT: &str = "<w:bidi/><w:jc w:val=\"lowKashida\"/>";

fn runs() -> String {
    let word = "\u{0645}".repeat(60);
    format!(
        "<w:r><w:rPr><w:rtl/><w:szCs w:val=\"2\"/><w:w w:val=\"1\"/></w:rPr>\
         <w:t xml:space=\"preserve\">\u{0628}\u{0628} </w:t></w:r>\
         <w:r><w:rPr><w:rtl/><w:szCs w:val=\"48\"/></w:rPr><w:t>{word}</w:t></w:r>"
    )
}

fn opened(body: &str, footnote: &str) -> DocumentTree {
    let sect = "<w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/>\
                <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
                w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>";
    let notes = note_separators("footnote", "") + footnote;
    let bytes = notes_docx(&format!("{body}{sect}"), &notes, "", "", "");
    let archive = format_docx::read_docx(&bytes).expect("the package reads");
    archive.document
}

/// The notes of two paints, one after the other.
fn told(doc: DocumentTree) -> [Vec<LayoutDegradeReason>; 2] {
    let e = engine_with_editor_faces(doc);
    [(); 2].map(|()| {
        let (_, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
        info.degradations.iter().map(|d| d.reason).collect()
    })
}

#[test]
fn the_text_says_so_on_every_paint() {
    let body = format!("<w:p><w:pPr>{DRAWN_OUT}</w:pPr>{}</w:p>", runs());
    let capped = vec![LayoutDegradeReason::KashidaCapped];
    assert_eq!(told(opened(&body, "")), [capped.clone(), capped]);
}

#[test]
fn a_footnote_and_a_header_say_so() {
    let body = format!("<w:p>{}</w:p>", note_reference("footnote", 1));
    let note = note_xml(
        "footnote",
        1,
        DRAWN_OUT,
        &format!("</w:t></w:r>{}<w:r><w:t>", runs()),
    );
    let header = {
        let body = format!("<w:p><w:pPr>{DRAWN_OUT}</w:pPr>{}</w:p>", runs());
        two_page_doc_with_header(vec![opened(&body, "").blocks[0].clone()])
    };
    for (place, doc) in [("note", opened(&body, &note)), ("header", header)] {
        let told = told(doc);
        let says = |notes: &Vec<_>| notes.contains(&LayoutDegradeReason::KashidaCapped);
        assert!(told.iter().all(says), "{place}: {told:?}");
    }
}
