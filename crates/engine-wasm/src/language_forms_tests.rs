//! Issue #1454 — text a document marks as Urdu or Turkish is drawn, and exported,
//! in the letters its font has for the language.

use crate::style_faces_tests::{editor, load, ok, open, type_text};
use crate::*;
use bridge::HeaderFooterArea;
use format_docx::test_fixtures::docx_with_body;

/// 4, 6 and 7 as Cairo draws them in any language, and in Urdu.
const USUAL: [u16; 3] = [593, 595, 596];
const URDU: [u16; 3] = [599, 585, 600];
const DIGITS: &str = "۴۶۷";

fn run(looks: &str, text: &str) -> String {
    let font = "<w:rFonts w:ascii=\"Cairo\" w:hAnsi=\"Cairo\" w:cs=\"Cairo\"/>";
    format!("<w:r><w:rPr>{font}{looks}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn bidi(language: &str) -> String {
    format!("<w:rtl/><w:lang w:bidi=\"{language}\"/>")
}

fn paragraph(runs: &str) -> String {
    format!("<w:p><w:pPr><w:bidi/></w:pPr>{runs}</w:p>")
}

fn opened(body: &str) -> Engine {
    let mut e = editor(DocumentTree::from_text(""));
    load(&mut e, "cairo", "Cairo-Regular");
    open(&mut e, docx_with_body(body));
    e
}

/// The digits 4, 6 and 7 of the first page, in reading order: of its header,
/// its text and its notes.
fn digits(e: &Engine) -> Vec<u16> {
    fn collect(blocks: &[layout::LayoutBlock], out: &mut Vec<u16>) {
        for block in blocks {
            match block {
                layout::LayoutBlock::Paragraph(p) => {
                    let runs = p.lines.iter().flat_map(|line| &line.runs);
                    let ids = runs.flat_map(|run| &run.glyphs).map(|g| g.id);
                    out.extend(ids.filter(|id| USUAL.contains(id) || URDU.contains(id)));
                }
                layout::LayoutBlock::Table(table) => {
                    let cells = table.rows.iter().flat_map(|row| row.cells.iter());
                    cells.for_each(|cell| collect(&cell.content, out));
                }
            }
        }
    }
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let mut out = Vec::new();
    if let Some(header) = &pages[0].header {
        collect(&header.blocks, &mut out);
    }
    collect(&pages[0].blocks, &mut out);
    for note in &pages[0].footnotes.entries {
        collect(&note.blocks, &mut out);
    }
    out
}

#[test]
fn urdu_text_has_the_digits_of_urdu() {
    for (language, expected) in [("ur-PK", URDU), ("fa-IR", USUAL), ("ar-SA", USUAL)] {
        let words = run(&bidi(language), &format!("سال {DIGITS}"));
        assert_eq!(digits(&opened(&paragraph(&words))), expected, "{language}");
        let cell = format!(
            "<w:tbl><w:tr><w:tc>{}</w:tc></w:tr></w:tbl>",
            paragraph(&words)
        );
        assert_eq!(digits(&opened(&cell)), expected, "{language} in a cell");
    }
}

/// A weight with a name (issue #1479) has them as well, and a header and a
/// footnote are text like any other; the file keeps both.
#[test]
fn a_header_and_a_footnote_have_them_too() {
    let mut e = editor(DocumentTree::from_text("body"));
    load(&mut e, "cairo", "Cairo-Regular");
    let write = |e: &mut Engine| {
        let attrs = TextAttrsPatch {
            language: Some("ur-PK".into()),
            font_family: Some("Cairo SemiBold".into()),
            ..Default::default()
        };
        let range = None;
        ok(e, Command::ApplyFormatting { range, attrs });
        type_text(e, DIGITS);
        ok(e, Command::ExitHeaderFooter);
    };
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    };
    ok(&mut e, enter);
    write(&mut e);
    assert_eq!(digits(&e), URDU);
    ok(&mut e, Command::InsertFootnote { at: None });
    write(&mut e);
    assert_eq!(digits(&e), [URDU, URDU].concat());
    let Event::DocumentSaved { bytes, .. } = ok(&mut e, Command::SaveDocx) else {
        panic!("saved");
    };
    open(&mut e, bytes);
    assert_eq!(digits(&e), [URDU, URDU].concat());
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let header = pages[0].header.as_ref().expect("a header");
    let line = &header.blocks[0].as_paragraph().expect("text").lines[0];
    assert_eq!(line.runs[0].font, "cairo:600");
}

/// The language of a run is that of its style, of the document, or its own.
#[test]
fn the_language_comes_from_where_the_run_has_it() {
    let words = "<w:rtl/>";
    let mut e = opened(&paragraph(&run(words, DIGITS)));
    assert_eq!(digits(&e), USUAL);
    let mut doc = (*e.undo.current()).clone();
    doc.style_run_defaults.lang = Some(Box::new(engine::Lang {
        bidi: Some("ur-PK".into()),
        ..Default::default()
    }));
    e.undo.push(doc);
    assert_eq!(digits(&e), URDU);
}

/// The i of Turkish does not ligate with an f; Gelasio has it as glyph 452.
#[test]
fn latin_text_has_the_letters_of_its_own_language() {
    let mut e = editor(DocumentTree::from_text(""));
    load(&mut e, "gelasio", "Gelasio-Regular");
    let looks = "<w:rFonts w:ascii=\"Gelasio\" w:hAnsi=\"Gelasio\"/>\
                 <w:lang w:val=\"en-US\" w:bidi=\"tr-TR\"/>";
    let words = format!("<w:p><w:r><w:rPr>{looks}</w:rPr><w:t>fin</w:t></w:r></w:p>");
    open(&mut e, docx_with_body(&words));
    let has_it = |e: &Engine| {
        let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
        let lines = &pages[0].blocks[0].as_paragraph().expect("text").lines;
        let mut glyphs = lines[0].runs.iter().flat_map(|run| &run.glyphs);
        glyphs.any(|g| g.id == 452)
    };
    assert!(!has_it(&e));
    ok(&mut e, Command::SelectAll);
    speak(&mut e, "tr-TR");
    assert!(has_it(&e));
    ok(&mut e, Command::Undo);
    assert!(!has_it(&e));
}

fn speak(e: &mut Engine, language: &str) {
    let attrs = TextAttrsPatch {
        language: Some(language.into()),
        ..Default::default()
    };
    let range = None;
    ok(e, Command::ApplyFormatting { range, attrs });
}

/// The boxes of a paragraph are kept until something its letters depend on
/// changes; the language is such a thing, for both kinds of text.
#[test]
fn a_change_of_the_language_changes_the_letters() {
    let mut e = opened(&paragraph(&run(&bidi("fa-IR"), DIGITS)));
    assert_eq!(digits(&e), USUAL);
    ok(&mut e, Command::SelectAll);
    speak(&mut e, "ur-PK");
    assert_eq!(digits(&e), URDU);
    ok(&mut e, Command::Undo);
    assert_eq!(digits(&e), USUAL);
    ok(&mut e, Command::Redo);
    assert_eq!(digits(&e), URDU);
}
