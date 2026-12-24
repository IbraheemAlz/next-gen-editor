//! Issue #1154 — the language list: what it does to the text, the file and
//! the undo history, and what it says of the text at the caret.

use crate::review_record_tests::{A4, caret, check, open, p, save};
use crate::story_tab_tests::apply;
use crate::*;
use format_docx::test_fixtures::settings_docx;

fn speaks(tag: &str) -> Command {
    Command::ApplyFormatting {
        range: None,
        attrs: TextAttrsPatch {
            language: Some(tag.into()),
            ..TextAttrsPatch::default()
        },
    }
}

#[track_caller]
fn ok(e: &mut Engine, cmd: Command) {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

fn select(e: &mut Engine, block: u32, from: u32, to: u32) {
    let (start, end) = (bpos_top(block, from), bpos_top(block, to));
    let range = BridgeLogicalRange {
        start,
        end: end.clone(),
    };
    ok(e, Command::SetSelection { range, caret: end });
}

/// What the list shows, and whether it shows blank.
fn shown(e: &mut Engine) -> (String, bool) {
    match e.selection_changed() {
        Event::SelectionChanged {
            attrs_at_caret,
            attrs_mixed,
            ..
        } => (attrs_at_caret.language, attrs_mixed.language == Some(true)),
        other => panic!("{other:?}"),
    }
}

fn run(rpr: &str, text: &str) -> String {
    format!("<w:r><w:rPr>{rpr}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

/// The `<w:lang>` elements of the saved text and the runs they stand in.
fn languages(e: &mut Engine) -> Vec<(String, String)> {
    let again = format_docx::read_docx(&save(e)).expect("a document");
    let p = again.document.nth_paragraph(0).expect("it").clone();
    let lang = |s: &engine::StyleRun| {
        let l = s.style.lang.as_deref()?;
        let said = [&l.val, &l.east_asia, &l.bidi].map(|t| t.clone().unwrap_or("-".into()));
        Some((
            p.text[s.start as usize..s.end as usize].to_owned(),
            said.join(" "),
        ))
    };
    p.spans.iter().filter_map(lang).collect()
}

const ARABIC: &str = "\u{645}\u{631}\u{62D}\u{628}\u{627}";

#[test]
fn a_word_is_given_a_language_in_one_step() {
    let source = settings_docx(&p("one two three"), A4, "", "");
    let mut e = open(&source);
    select(&mut e, 0, 4, 7);
    assert_eq!(shown(&mut e), ("en-US".into(), false));
    let steps = e.undo.depth();
    ok(&mut e, speaks("de-DE"));
    assert_eq!(e.undo.depth(), steps + 1);
    assert_eq!(shown(&mut e), ("de-DE".into(), false));
    assert_eq!(languages(&mut e), [("two".into(), "de-DE - -".into())]);
    /* Again is no step. */
    ok(&mut e, speaks("de-DE"));
    assert_eq!(e.undo.depth(), steps + 1);
    /* The text around it is English still, and all of it is in two. */
    caret(&mut e, 0, 1);
    assert_eq!(shown(&mut e), ("en-US".into(), false));
    select(&mut e, 0, 0, 13);
    assert_eq!(shown(&mut e), ("en-US".into(), true));
    ok(&mut e, Command::Undo);
    assert!(languages(&mut e).is_empty());
    assert_eq!(save(&mut e), save(&mut open(&source)));
}

/// The list says what the text is in: of its run, its style or the document,
/// of its script.
#[test]
fn the_caret_says_the_language_of_its_text() {
    let mixed = format!(
        "<w:p>{}{}{}</w:p>",
        run("<w:lang w:val=\"fr-FR\"/>", "Bonjour "),
        run("<w:rtl/><w:lang w:bidi=\"ar-EG\"/>", ARABIC),
        run("<w:lang w:val=\"pt-BR\"/>", " Ola")
    );
    let source = settings_docx(&format!("{mixed}{}", p("plain")), A4, "", "");
    let mut e = open(&source);
    for (block, at, language) in [
        (0, 3, "fr-FR"),
        (0, 12, "ar-EG"),
        (0, 22, "pt-BR"),
        (1, 2, "en-US"),
    ] {
        caret(&mut e, block, at);
        assert_eq!(shown(&mut e), (language.into(), false), "{block} {at}");
    }
    /* A selection says the one of its first letter. */
    select(&mut e, 0, 8, 18);
    assert_eq!(shown(&mut e), ("ar-EG".into(), false));
    /* French and Arabic are two scripts, French and Portuguese one. */
    select(&mut e, 0, 0, 18);
    assert_eq!(shown(&mut e), ("fr-FR".into(), false));
    select(&mut e, 0, 0, 22);
    assert_eq!(shown(&mut e), ("fr-FR".into(), true));
}

/// A language is that of the letters it is written in: Arabic text beside the
/// English stays Arabic.
#[test]
fn english_for_all_of_it_leaves_the_arabic_words_arabic() {
    let line = format!(
        "<w:p>{}{}</w:p>",
        run("<w:lang w:val=\"fr-FR\"/>", "one "),
        run("<w:rtl/><w:lang w:val=\"fr-FR\" w:bidi=\"ar-SA\"/>", ARABIC)
    );
    let mut e = open(&settings_docx(&line, A4, "", ""));
    select(&mut e, 0, 0, 14);
    ok(&mut e, speaks("en-GB"));
    let english = |arabic: &str| {
        [
            ("one ".to_owned(), "en-GB - -".to_owned()),
            (ARABIC.to_owned(), format!("en-GB - {arabic}")),
        ]
    };
    assert_eq!(languages(&mut e), english("ar-SA"));
    select(&mut e, 0, 4, 14);
    ok(&mut e, speaks("ar-EG"));
    assert_eq!(shown(&mut e), ("ar-EG".into(), false));
    assert_eq!(languages(&mut e), english("ar-EG"));
}

/// Of a text without one Arabic letter the list says what was chosen, too.
#[test]
fn a_word_in_latin_letters_may_be_arabic() {
    let mut e = open(&settings_docx(&p("marhaba 12"), A4, "", ""));
    select(&mut e, 0, 0, 7);
    ok(&mut e, speaks("ar-SA"));
    assert_eq!(shown(&mut e), ("ar-SA".into(), false));
    let said = [("marhaba".to_owned(), "ar-SA - ar-SA".to_owned())];
    assert_eq!(languages(&mut e), said);
}

/// The vowel marks and the tatweel of a word are of its letters: nothing in it
/// is English, and all of it takes the language chosen.
#[test]
fn a_vocalised_arabic_word_is_arabic_all_through() {
    let word = "\u{645}\u{64E}\u{62F}\u{652}\u{640}\u{640}\u{629}";
    let mut e = open(&settings_docx(&p(word), A4, "", ""));
    for at in (2..=14).step_by(2) {
        caret(&mut e, 0, at);
        assert_eq!(shown(&mut e), ("ar-SA".into(), false), "{at}");
    }
    select(&mut e, 0, 0, 14);
    ok(&mut e, speaks("en-GB"));
    assert_eq!(shown(&mut e), ("en-GB".into(), false));
}

#[test]
fn text_typed_next_is_in_the_language_chosen_at_the_caret() {
    let mut e = open(&settings_docx(&p("one two"), A4, "", ""));
    caret(&mut e, 0, 4);
    for tag in ["ar-SA", "it-IT"] {
        ok(&mut e, speaks(tag));
        assert_eq!(shown(&mut e), (tag.into(), false));
    }
    for text in ["c", "i", "a", "o", " "] {
        ok(
            &mut e,
            Command::InsertText {
                at: None,
                text: text.into(),
            },
        );
    }
    assert_eq!(languages(&mut e), [("ciao ".into(), "it-IT - -".into())]);
    assert_eq!(shown(&mut e), ("it-IT".into(), false));
}

/// What is no language tag never gets into the file.
#[test]
fn what_is_no_language_changes_nothing() {
    let mut e = open(&settings_docx(&p("one two"), A4, "", ""));
    select(&mut e, 0, 0, 3);
    for tag in ["", "\"/><w:b/>", "en US", "x"] {
        ok(&mut e, speaks(tag));
    }
    assert!(!e.undo.can_undo());
}

#[test]
fn a_language_is_a_recorded_change() {
    let own = run(
        "<w:b/><w:lang w:val=\"fr-FR\" w:bidi=\"ar-SA\"/>",
        "Bonjour",
    );
    let source = settings_docx(&format!("<w:p>{own}</w:p>{}", p("one two")), A4, "", "");
    check(&source, &|e| {
        select(e, 0, 0, 7);
        ok(e, speaks("de-DE"));
    });
    check(&source, &|e| {
        select(e, 1, 4, 7);
        ok(e, speaks("de-DE"));
    });
}
