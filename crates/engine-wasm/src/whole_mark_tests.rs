//! Issue #372 — the mark of an empty paragraph says how text looks that is
//! typed there, all of it: its character style, its language, its kerning,
//! what this model has no field for. And the mark Enter makes says what the
//! text in front of it says. The commands of the keys, read from the file.

use super::object_selection_tests::{PLACES, session};
use super::review_record_tests::{
    A4, assert_same_package, caret, done, open, p, parts, save, track,
};
use super::story_tab_tests::apply;
use super::*;
use Command as C;
use format_docx::test_fixtures as fixtures;

/// Two looks, their properties in the order of the schema.
const FRENCH: &str = "<w:rStyle w:val=\"Strong\"/><w:b/><w:color w:val=\"C00000\"/>\
     <w:kern w:val=\"28\"/><w:sz w:val=\"32\"/><w:lang w:val=\"fr-FR\"/>";
const ARABIC: &str = "<w:noProof/><w:color w:val=\"0070C0\"/><w:szCs w:val=\"32\"/><w:rtl/>\
     <w:lang w:bidi=\"ar-EG\"/>";

/// A paragraph with the text `words`, it and the mark in the look `look`; one
/// of Arabic text runs from the right.
fn line(look: &str, words: &str) -> String {
    let rtl = if look.contains("<w:rtl/>") {
        "<w:bidi/>"
    } else {
        ""
    };
    let look = match look {
        "" => String::new(),
        look => format!("<w:rPr>{look}</w:rPr>"),
    };
    let run = match words {
        "" => String::new(),
        words => format!("<w:r>{look}<w:t xml:space=\"preserve\">{words}</w:t></w:r>"),
    };
    match look.as_str() {
        "" => format!("<w:p>{run}</w:p>"),
        look => format!("<w:p><w:pPr>{rtl}{look}</w:pPr>{run}</w:p>"),
    }
}

/// `middle` between two plain paragraphs.
fn file(middle: &str) -> Vec<u8> {
    let body = format!("{}{middle}{}", p("first"), p("last"));
    fixtures::settings_docx(&body, A4, "", "")
}

fn typed(text: &str) -> C {
    let text = text.to_owned();
    C::InsertText { at: None, text }
}

const ENTER: C = C::SplitParagraph { at: None };
const CLEAR: C = C::ClearFormatting {
    scope: bridge::ClearFormattingScope::All,
};

/// `cmds` in the paragraph behind the first one, whatever stands around it.
fn there(e: &mut Engine, cmds: &[C]) {
    caret(e, 0, "first".len() as u32);
    let right = C::MoveCaret {
        direction: MoveDirection::Right,
        extend: false,
    };
    for cmd in std::iter::once(&right).chain(cmds) {
        done(apply(e, cmd.clone()));
    }
}

fn document_xml(e: &mut Engine) -> String {
    parts(&save(e))["word/document.xml"].clone()
}

/// The file `middle` is in after `cmds` there: with `reads` in its place, as it
/// was after one Undo for each, and the same once it is opened again.
#[track_caller]
fn reads(middle: &str, cmds: &[C], reads: &str) {
    let source = file(middle);
    let mut e = open(&source);
    let before = parts(&save(&mut e));
    let depth = e.undo.depth();
    there(&mut e, cmds);
    let xml = document_xml(&mut e);
    assert!(xml.contains(reads), "{reads}\nis not in {xml}");
    let mut again = open(&save(&mut e));
    assert_eq!(document_xml(&mut again), xml);
    assert_eq!(e.undo.depth(), depth + cmds.len() as u32, "one step each");
    for _ in cmds {
        done(apply(&mut e, C::Undo));
    }
    assert_same_package(&before, &parts(&save(&mut e)), "undone");
}

fn cell(content: &str) -> String {
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"4000\" \
         w:type=\"dxa\"/></w:tcPr>{content}</w:tc></w:tr></w:tbl>"
    )
}

#[test]
fn typed_text_and_the_next_line_look_like_the_mark() {
    for (look, one, two) in [(FRENCH, "un", "deux"), (ARABIC, "واحد", "اثنان")] {
        let empty = line(look, "");
        let both = format!("{}{}", line(look, one), line(look, two));
        let keys = [typed(one), ENTER, typed(two)];
        reads(&empty, &keys, &both);
        reads(&cell(&empty), &keys, &both);
        let lines = format!("{one}\n{two}");
        reads(&empty, &[C::PastePlain { text: lines }], &both);
        /* The paragraph the text is in has a mark that says nothing. */
        let bare = line(look, one).replacen(&format!("<w:rPr>{look}</w:rPr>"), "", 1);
        let bare = bare.replacen("<w:pPr></w:pPr>", "", 1);
        let end = C::MoveCaret {
            direction: MoveDirection::LineEnd,
            extend: false,
        };
        let mut e = open(&file(&bare));
        there(&mut e, &[end, ENTER, typed(two)]);
        let xml = document_xml(&mut e);
        assert!(xml.contains(&format!("{bare}{}", line(look, two))), "{xml}");
    }
}

/// Which way it reads is not the mark's to say, but the typed text's (Word for
/// the web does the same): the space goes with the Arabic word.
#[test]
fn a_latin_word_in_an_arabic_line_is_not_marked_right_to_left() {
    let latin = ARABIC.replace("<w:rtl/>", "");
    let run = |look: &str, text: &str| {
        format!("<w:r><w:rPr>{look}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
    };
    let made = format!("{}{}", run(&latin, "three"), run(ARABIC, " سلام"));
    let filled = line(ARABIC, "").replace("</w:p>", &format!("{made}</w:p>"));
    reads(&line(ARABIC, ""), &[typed("three سلام")], &filled);
}

/// Clear All Formatting leaves of a mark what it leaves of text.
#[test]
fn a_cleared_line_keeps_its_language() {
    let french = "<w:lang w:val=\"fr-FR\"/>";
    let arabic = "<w:noProof/><w:rtl/><w:lang w:bidi=\"ar-EG\"/>";
    for (look, left, word) in [(FRENCH, french, "quatre"), (ARABIC, arabic, "أربعة")] {
        reads(&line(look, ""), &[CLEAR, typed(word)], &line(left, word));
    }
}

/// In every kind of text, live and out of the journal.
#[test]
fn the_language_chosen_for_a_line_is_that_of_the_next() {
    let french = TextAttrsPatch {
        language: Some("fr-FR".into()),
        ..Default::default()
    };
    for name in PLACES {
        let (e, _) = session(name, |at| {
            let choose = C::ApplyFormatting {
                range: None,
                attrs: french.clone(),
            };
            let forward = true;
            let by_word = false;
            let empty = C::DeleteAtCaret { forward, by_word };
            let all = at.text(0, "ab\u{FFFC}cd".len() as u32);
            vec![all, empty, choose, typed("un"), ENTER, typed("deux")]
        });
        let saved = format_docx::save_docx(e.undo.current()).expect("a package");
        let all: String = parts(&saved).into_values().collect();
        for word in ["un", "deux"] {
            let words = format!("<w:t xml:space=\"preserve\">{word}</w:t>");
            let run = all.split("<w:r>").find(|run| run.contains(&words));
            let run = run.expect("the run");
            assert!(run.contains("<w:lang w:val=\"fr-FR\""), "{name}: {run}");
        }
    }
}

const WAS: &str = "<w:i/><w:lang w:val=\"de-DE\"/>";

/// `FRENCH`, a change somebody has yet to decide on, of `WAS`.
fn pending() -> String {
    format!(
        "{FRENCH}<w:rPrChange w:id=\"9\" w:author=\"Reader\" w:date=\"2026-12-24T10:00:00Z\">\
         <w:rPr>{WAS}</w:rPr></w:rPrChange>"
    )
}

/// `cmds` in review mode: Reject gives back the file, Accept what they make
/// without it.
#[track_caller]
fn comes_and_goes(middle: &str, cmds: &[C]) {
    let source = file(middle);
    let (mut e, mut plain) = (open(&source), open(&source));
    track(&mut e, true);
    let before = parts(&save(&mut e));
    there(&mut e, cmds);
    there(&mut plain, cmds);
    done(apply(&mut e, C::RejectAllRevisions));
    assert_same_package(&before, &parts(&save(&mut e)), "rejected");
    done(apply(&mut e, C::Undo));
    done(apply(&mut e, C::AcceptAllRevisions));
    track(&mut e, false);
    assert_eq!(document_xml(&mut e), document_xml(&mut plain), "accepted");
}

#[test]
fn review_mode_records_the_whole_look() {
    for look in [FRENCH, ARABIC] {
        let empty = line(look, "");
        comes_and_goes(&empty, &[typed("one"), ENTER, typed("two")]);
        comes_and_goes(&empty, &[CLEAR]);
        comes_and_goes(&empty, &[CLEAR, typed("one"), ENTER, typed("two")]);
        let bold = TextAttrsPatch {
            bold: Some(true),
            ..Default::default()
        };
        let range = None;
        let bold = C::ApplyFormatting { range, attrs: bold };
        comes_and_goes(&line(look, "text"), &[C::SelectAll, bold]);
        comes_and_goes(&line(look, "text"), &[C::SelectAll, CLEAR]);
    }
}

/// A change Word recorded, and what it was before, both whole.
#[test]
fn a_change_from_the_file_is_taken_back_whole() {
    let source = file(&line(&pending(), ""));
    let mut e = open(&source);
    assert_same_package(&parts(&source), &parts(&save(&mut e)), "as it came");
    done(apply(&mut e, C::RejectAllRevisions));
    assert!(document_xml(&mut e).contains(&line(WAS, "")));
    done(apply(&mut e, C::Undo));
    done(apply(&mut e, C::AcceptAllRevisions));
    assert!(document_xml(&mut e).contains(&line(FRENCH, "")));
}

/// Enter makes a mark that looks like one whose look is not decided on yet: a
/// rejection finds that on both of them.
#[test]
fn a_pending_look_is_pending_on_the_mark_enter_makes() {
    let mut e = open(&file(&line(&pending(), "")));
    there(&mut e, &[ENTER]);
    let xml = document_xml(&mut e);
    assert_eq!(xml.matches("<w:rPrChange ").count(), 2, "{xml}");
    assert_eq!(xml.matches("w:id=\"9\"").count(), 1, "{xml}");
    done(apply(&mut e, C::RejectAllRevisions));
    let twice = line(WAS, "").repeat(2);
    let xml = document_xml(&mut e);
    assert!(xml.contains(&twice), "{xml}");
}
