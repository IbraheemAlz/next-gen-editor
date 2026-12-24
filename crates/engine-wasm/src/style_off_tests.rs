//! Issues #1143 / #1146 — what is switched off by hand over a style that
//! switches it on stays off: on the page, in the file and when it is opened
//! again.

use super::review_record_tests::{caret, done, open, parts, save};
use super::*;
use crate::story_tab_tests::apply;
use format_docx::test_fixtures::docx_with_styles;

/// "Chapter" opens a page and is shaded; "Quiet", made from it, does neither.
const STYLES: &str = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
     <w:name w:val=\"Normal\"/></w:style>\
     <w:style w:type=\"paragraph\" w:styleId=\"Chapter\"><w:name w:val=\"Chapter\"/>\
     <w:basedOn w:val=\"Normal\"/><w:pPr><w:pageBreakBefore/>\
     <w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FFE699\"/></w:pPr></w:style>\
     <w:style w:type=\"paragraph\" w:styleId=\"Quiet\"><w:name w:val=\"Quiet\"/>\
     <w:basedOn w:val=\"Chapter\"/><w:pPr><w:pageBreakBefore w:val=\"0\"/>\
     <w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"auto\"/></w:pPr></w:style>";

fn p(ppr: &str, text: &str) -> String {
    format!("<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
}

/// How many paragraphs each page holds.
fn pages(e: &Engine) -> Vec<usize> {
    let pages = e.build_pages(1.0, false, None).expect("laid out").0;
    pages.iter().map(|p| p.blocks.len()).collect()
}

const CHAPTER: &str = "<w:pStyle w:val=\"Chapter\"/>";

#[test]
fn a_page_break_switched_off_over_a_style_is_off() {
    let off = format!("{CHAPTER}<w:pageBreakBefore w:val=\"0\"/>");
    let body = [
        p("", "before"),
        p(CHAPTER, "a chapter"),
        p(&off, "one that stays where it is"),
        p("<w:pStyle w:val=\"Quiet\"/>", "and a quiet one"),
    ];
    let mut e = open(&docx_with_styles(&body.concat(), STYLES));
    assert_eq!(pages(&e), [1, 3]);
    let xml = parts(&save(&mut e))["word/document.xml"].clone();
    assert!(xml.contains(&off), "{xml}");
}

/// What is off is still off once the paragraph is written anew, with the
/// styles of the file or without its package.
#[test]
fn what_is_off_survives_an_edit() {
    let off = format!("{CHAPTER}<w:pageBreakBefore w:val=\"0\"/>");
    let body = [p("", "before"), p(&off, "stays")];
    let mut e = open(&docx_with_styles(&body.concat(), STYLES));
    caret(&mut e, 1, 5);
    let align = bridge::Alignment::Center;
    done(apply(
        &mut e,
        Command::SetParagraphAlign { range: None, align },
    ));
    for file in [
        save(&mut e),
        format_docx::build_minimal_docx(e.undo.current()).expect("builds"),
    ] {
        let xml = parts(&file)["word/document.xml"].clone();
        assert!(xml.contains("<w:pageBreakBefore w:val=\"0\"/>"), "{xml}");
        assert_eq!(pages(&open(&file)), [2]);
    }
}
