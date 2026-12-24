//! Issue #1158 — Enter behind formatted text in review mode: Reject All leaves
//! the line as it was, Accept All what the keys make without review mode, and
//! Backspace over the Enter nothing.

use super::review_record_tests::{
    A4, assert_same_package, caret, done, open, p, parts, save, track,
};
use super::*;
use crate::story_tab_tests::apply;
use bridge::FormattingToggle::Bold;
use format_docx::test_fixtures as fixtures;

enum Key {
    Bold,
    Type(&'static str),
    Enter,
    PageBreak,
    Paste(&'static str),
    Home,
    Backspace,
}

fn press(e: &mut Engine, keys: &[Key]) {
    for key in keys {
        done(apply(
            e,
            match *key {
                Key::Bold => Command::ToggleFormatting {
                    attr: Bold,
                    underline_style: None,
                },
                Key::Type(text) => Command::InsertText {
                    at: None,
                    text: text.to_owned(),
                },
                Key::Enter => Command::SplitParagraph { at: None },
                Key::PageBreak => Command::InsertPageBreak { at: None },
                Key::Paste(text) => Command::PastePlain {
                    text: text.to_owned(),
                },
                Key::Home => Command::MoveCaret {
                    direction: MoveDirection::LineHome,
                    extend: false,
                },
                Key::Backspace => Command::DeleteAtCaret {
                    forward: false,
                    by_word: false,
                },
            },
        ));
    }
}

const LINE: &str = "<w:p><w:r><w:t xml:space=\"preserve\">plain and </w:t></w:r>\
     <w:r><w:rPr><w:b/><w:bCs/></w:rPr><w:t>bold</w:t></w:r></w:p>";

/// Every paragraph's text, what is bold of it in upper case.
fn bold(e: &Engine) -> Vec<String> {
    let paragraph = |i| {
        let p = e.undo.stored().nth_paragraph(i)?.clone();
        let mut text = p.text.clone();
        for run in &p.spans {
            if run.style.bold == Some(true) {
                let range = run.start as usize..run.end as usize;
                let upper = p.text[range.clone()].to_uppercase();
                text.replace_range(range, &upper);
            }
        }
        Some(text)
    };
    (0..).map_while(paragraph).collect()
}

/// `keys` at `offset` of `line`, in review mode and without it: the same
/// text in the same look, and nothing of it is left by Reject All.
#[track_caller]
fn comes_and_goes(line: &str, offset: u32, keys: &[Key], reads: &[&str]) {
    let source = fixtures::settings_docx(&format!("{line}{}", p("behind")), A4, "", "");
    let mut plain = open(&source);
    let mut e = open(&source);
    track(&mut e, true);
    let before = parts(&save(&mut e));
    for e in [&mut plain, &mut e] {
        caret(e, 0, offset);
        press(e, keys);
        let read = bold(e);
        assert_eq!(read[..read.len() - 1], *reads);
    }
    done(apply(&mut e, Command::RejectAllRevisions));
    assert_same_package(&before, &parts(&save(&mut e)), "rejected");
    apply(&mut e, Command::Undo);
    done(apply(&mut e, Command::AcceptAllRevisions));
    track(&mut e, false);
    assert_same_package(&parts(&save(&mut plain)), &parts(&save(&mut e)), "accepted");
}

#[test]
fn an_empty_line_is_as_it_was_after_reject_all() {
    let title = [Key::Bold, Key::Type("one"), Key::Enter, Key::Type("two")];
    comes_and_goes("<w:p/>", 0, &title, &["ONE", "TWO"]);
    let twice = [
        Key::Bold,
        Key::Type("one"),
        Key::Enter,
        Key::Enter,
        Key::Type("two"),
    ];
    comes_and_goes("<w:p/>", 0, &twice, &["ONE", "", "TWO"]);
    let off = [
        Key::Bold,
        Key::Type("one"),
        Key::Enter,
        Key::Bold,
        Key::Type("two"),
    ];
    comes_and_goes("<w:p/>", 0, &off, &["ONE", "two"]);
    let last_word = [
        Key::Type("one "),
        Key::Bold,
        Key::Type("two"),
        Key::Enter,
        Key::Type("three"),
    ];
    comes_and_goes("<w:p/>", 0, &last_word, &["one TWO", "THREE"]);
    let lines = [
        Key::Type("one "),
        Key::Bold,
        Key::Type("two"),
        Key::Paste("three\nfour"),
    ];
    comes_and_goes("<w:p/>", 0, &lines, &["one TWOTHREE", "FOUR"]);
    let taken_back = [
        Key::Type("one "),
        Key::Bold,
        Key::Type("two"),
        Key::Enter,
        Key::Backspace,
    ];
    comes_and_goes("<w:p/>", 0, &taken_back, &["one TWO"]);
    let own = "<w:p><w:pPr><w:rPr><w:i/><w:iCs/><w:sz w:val=\"40\"/></w:rPr></w:pPr></w:p>";
    comes_and_goes(own, 0, &title, &["ONE", "TWO"]);
}

#[test]
fn a_line_that_ends_in_bold_is_as_it_was() {
    let on = [Key::Enter, Key::Type("next")];
    comes_and_goes(LINE, 14, &on, &["plain and BOLD", "NEXT"]);
    let page = [Key::PageBreak, Key::Type("next")];
    comes_and_goes(LINE, 14, &page, &["plain and BOLD", "\u{c}", "NEXT"]);
    let lines = [Key::Paste("one\n\ntwo\nthree")];
    comes_and_goes(LINE, 14, &lines, &["plain and BOLDONE", "", "TWO", "THREE"]);
}

#[test]
fn enter_and_backspace_leave_nothing_to_decide() {
    let source = fixtures::settings_docx(&format!("{LINE}{}", p("behind")), A4, "", "");
    let mut e = open(&source);
    track(&mut e, true);
    let before = parts(&save(&mut e));
    caret(&mut e, 0, 14);
    press(&mut e, &[Key::Enter, Key::Backspace]);
    assert_eq!(e.undo.stored().revision_entries().len(), 0);
    assert_same_package(&before, &parts(&save(&mut e)), "one line again");
    /* A look the mark had taken before stays a change. */
    let title = [Key::Bold, Key::Type("one"), Key::Enter, Key::Backspace];
    comes_and_goes("<w:p/>", 0, &title, &["ONE"]);
}

#[test]
fn a_line_that_reads_from_the_right_is_as_it_was() {
    let rtl = "<w:p><w:pPr><w:bidi/></w:pPr></w:p>";
    let title = [
        Key::Bold,
        Key::Type("\u{0643}\u{062A}\u{0628}"),
        Key::Enter,
        Key::Type("\u{0643}\u{062A}\u{0628}"),
    ];
    let words = "\u{0643}\u{062A}\u{0628}";
    comes_and_goes(rtl, 0, &title, &[words, words]);
}

#[test]
fn two_lines_joined_again_leave_the_mark_alone() {
    let joined = [
        Key::Bold,
        Key::Enter,
        Key::Type("\u{0643}\u{062A}\u{0628}"),
        Key::Home,
        Key::Backspace,
    ];
    comes_and_goes(&p("words"), 5, &joined, &["words\u{0643}\u{062A}\u{0628}"]);
}

#[test]
fn a_header_and_a_cell_are_as_they_were() {
    let title = [Key::Bold, Key::Type("one"), Key::Enter, Key::Type("two")];
    let table = "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid>\
         <w:tr><w:tc><w:tcPr/><w:p/></w:tc></w:tr></w:tbl>";
    let source = fixtures::settings_docx(&format!("{table}{}", p("behind")), A4, "", "");
    let mut e = open(&source);
    track(&mut e, true);
    let before = parts(&save(&mut e));
    let mut at = bpos_top(0, 0);
    at.path.steps.push(BridgePathStep::Cell { row: 0, col: 0 });
    at.path.steps.push(BridgePathStep::Block { idx: 0 });
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    done(apply(&mut e, Command::SetSelection { range, caret: at }));
    press(&mut e, &title);
    let typed = parts(&save(&mut e));
    let runs = typed["word/document.xml"]
        .matches("<w:b/><w:bCs/></w:rPr><w:t")
        .count();
    assert_eq!(runs, 2, "{}", typed["word/document.xml"]);
    done(apply(&mut e, Command::RejectAllRevisions));
    assert_same_package(&before, &parts(&save(&mut e)), "a cell");
}
