//! Issues #1219 / #1216 — a new paragraph and an old one that meet. Where the
//! new one runs on in the old one, Reject All gives that its look back and
//! Accept All leaves what the same keys make without review mode; where it
//! stands behind the old one, the old mark comes back with all it holds.

use super::review_record_tests::{
    self as harness, assert_reads_the_same, assert_same_package, caret, done, open, p, parts, save,
    track, without_unused_styles,
};
use super::*;
use crate::story_tab_tests::apply;
use format_docx::test_fixtures::docx_with_styles;

const HEADING: &str = "<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/><w:jc w:val=\"center\"/></w:pPr>\
                       <w:r><w:t xml:space=\"preserve\">Annual report</w:t></w:r></w:p>";
const ARABIC: &str = "<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr>\
                      <w:t xml:space=\"preserve\">\u{062A}\u{0642}\u{0631}\u{064A}\u{0631}</w:t></w:r></w:p>";

const STYLES: &str = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
                      <w:name w:val=\"Normal\"/></w:style>\
                      <w:style w:type=\"paragraph\" w:styleId=\"Heading1\">\
                      <w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/>\
                      <w:next w:val=\"Normal\"/></w:style>";

fn letter(line: &str) -> Vec<u8> {
    docx_with_styles(&[&p("Intro"), line, &p("End")].concat(), STYLES)
}

fn figure() -> Command {
    Command::InsertCaption {
        label: "Figure".into(),
        text: "A boat".into(),
        number: bridge::CaptionNumber::Arabic,
        above: false,
        without_label: false,
        picture: None,
        chapter: None,
    }
}

fn backspace(e: &mut Engine) {
    done(apply(
        e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    ));
}

/// Ctrl+Enter in front of the line, then Backspace.
fn page_break(e: &mut Engine) {
    caret(e, 1, 0);
    done(apply(e, Command::InsertPageBreak { at: None }));
    backspace(e);
}

/// A caption below the first line, and Backspace at the line behind it.
fn caption(e: &mut Engine) {
    caption_below(e);
    caret(e, 2, 0);
    backspace(e);
}

/// Two whole lines pasted in front of the line, and Backspace at it.
fn pasted_lines(e: &mut Engine) {
    caret(e, 1, 0);
    let html = "<p style=\"text-align:right\">one</p><p style=\"text-align:right\">two</p>\
                <br data-nge-mark>";
    done(apply(
        e,
        Command::PasteHtml {
            html: html.into(),
            media: Vec::new(),
        },
    ));
    backspace(e);
}

fn check(source: &[u8], edit: fn(&mut Engine)) {
    let mut plain = open(source);
    let before = parts(&save(&mut plain));
    edit(&mut plain);
    let untracked = parts(&save(&mut plain));

    let mut e = open(source);
    track(&mut e, true);
    edit(&mut e);
    track(&mut e, false);
    let recorded = save(&mut e);
    assert!(parts(&recorded)["word/document.xml"].contains("<w:pPrChange "));
    for mut e in [e, open(&recorded)] {
        done(apply(&mut e, Command::RejectAllRevisions));
        let back = without_unused_styles(parts(&save(&mut e)), &before);
        assert_reads_the_same(&before, &back, "taken back");
        done(apply(&mut e, Command::Undo));
        done(apply(&mut e, Command::AcceptAllRevisions));
        assert_reads_the_same(&untracked, &parts(&save(&mut e)), "kept");
    }
}

/// A caption below the first paragraph.
fn caption_below(e: &mut Engine) {
    caret(e, 0, 0);
    done(apply(e, figure()));
}

/// A list of figures at the end of the first paragraph.
fn list_behind(e: &mut Engine) {
    caret(e, 0, 4);
    let list = Command::InsertTableOfFigures {
        label: "Figure".into(),
        with_number: true,
    };
    done(apply(e, list));
}

/// What a paragraph's mark holds (its look, a section break) belongs to the
/// mark that was there first, whatever is put in behind it.
#[test]
fn an_old_mark_comes_back_with_all_it_holds() {
    let looks = ["", "<w:rPr><w:b/><w:color w:val=\"FF0000\"/></w:rPr>"];
    let section = "<w:sectPr><w:pgSz w:w=\"16838\" w:h=\"11906\" w:orient=\"landscape\"/>\
                   <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
                   w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr>";
    let table = "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
                 <w:gridCol w:w=\"9000\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"9000\" \
                 w:type=\"dxa\"/></w:tcPr><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>";
    for look in looks {
        for (ends, behind) in [(section, ""), ("", table), (section, table), ("", "")] {
            let set = match (look, ends) {
                ("", "") => String::new(),
                _ => format!("<w:pPr>{look}{ends}</w:pPr>"),
            };
            let first = format!("<w:p>{set}<w:r><w:t>wide</w:t></w:r></w:p>{behind}");
            let source = docx_with_styles(&(first + &p("End")), STYLES);
            harness::check(&source, &caption_below);
            harness::check(&source, &list_behind);
        }
    }
}

/// The same where the paragraph in front of it holds nothing but new text: it
/// goes whole, and the old one is what the caption's line was.
#[test]
fn an_empty_paragraph_comes_back_as_it_was_set() {
    let last = "<w:p w:rsidR=\"00A1\"><w:pPr><w:pStyle w:val=\"Heading1\"/><w:jc w:val=\"center\"/>\
                </w:pPr></w:p>";
    let source = docx_with_styles(&(p("Intro") + last), STYLES);
    for text in ["", "A new line"] {
        let mut e = open(&source);
        let before = parts(&save(&mut e));
        track(&mut e, true);
        caret(&mut e, 1, 0);
        if !text.is_empty() {
            let text = text.into();
            done(apply(&mut e, Command::InsertText { at: None, text }));
        }
        done(apply(&mut e, figure()));
        track(&mut e, false);
        let recorded = save(&mut e);
        for mut e in [e, open(&recorded)] {
            done(apply(&mut e, Command::RejectAllRevisions));
            let back = without_unused_styles(parts(&save(&mut e)), &before);
            assert_same_package(&before, &back, "taken back");
        }
    }
}

#[test]
fn a_new_line_joined_to_an_old_one_can_be_taken_back() {
    for line in [HEADING, ARABIC] {
        for edit in [page_break, caption, pasted_lines] {
            check(&letter(line), edit);
        }
    }
}
