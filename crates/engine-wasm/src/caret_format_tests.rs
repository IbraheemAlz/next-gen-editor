//! Issue #905 — the formatting tools at a bare caret, as Word for the web has
//! them: Clear All Formatting resets the paragraph and clears only the word
//! there, the Format Painter carries the paragraph along.

use super::next_style_tests::{para_in, styled};
use super::review_record_tests::{caret, check, open};
use super::story_tab_tests::apply;
use super::*;
use bridge::ClearFormattingScope as Clear;
use engine::{Alignment, Paragraph, SpanStyle};

const LOUD: &str = "<w:b/><w:color w:val=\"C00000\"/><w:sz w:val=\"56\"/>\
    <w:highlight w:val=\"yellow\"/>";
const CENTRED: &str = "<w:ind w:start=\"720\"/><w:jc w:val=\"center\"/>";

fn ok(e: &mut Engine, cmd: Command) {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    engine::check_text_offsets(e.undo.stored()).expect("offsets");
}

fn clear(e: &mut Engine) {
    ok(e, Command::ClearFormatting { scope: Clear::All });
}

fn type_text(e: &mut Engine, text: &str) {
    let text = text.to_string();
    ok(e, Command::InsertText { at: None, text });
}

fn select(e: &mut Engine, block: u32, lo: u32, hi: u32) {
    let range = BridgeLogicalRange {
        start: bpos_top(block, lo),
        end: bpos_top(block, hi),
    };
    let caret = range.end.clone();
    ok(e, Command::SetSelection { range, caret });
}

fn para(e: &Engine, at: u32) -> Paragraph {
    e.undo.current().nth_paragraph(at).expect("para").clone()
}

/// What the letters at `offset` say themselves, their highlight left out.
fn letters(p: &Paragraph, offset: u32) -> SpanStyle {
    SpanStyle {
        highlight: None,
        ..p.style_at(offset)
    }
}

/// A centred heading of three loud words, and a plain line.
fn heading() -> Vec<u8> {
    let title = para_in("Heading1", CENTRED, LOUD, "one two three");
    styled(&format!(
        "{title}<w:p><w:r><w:t>plain words here</w:t></w:r></w:p>"
    ))
}

#[test]
fn clear_all_resets_the_paragraph_and_clears_the_word_at_the_caret() {
    for at in [4, 5, 7] {
        let mut e = open(&heading());
        caret(&mut e, 0, at);
        let depth = e.undo.depth();
        clear(&mut e);
        let p = para(&e, 0);
        assert_eq!((p.style_id.as_deref(), p.props.alignment), (None, None));
        assert_eq!(p.props.indent, para(&e, 1).props.indent);
        for (offset, stays) in [(0, true), (3, true), (4, false), (6, false), (7, true)] {
            let bold = letters(&p, offset).bold == Some(true);
            assert_eq!(bold, stays, "caret {at}, letter {offset}");
            assert!(p.style_at(offset).highlight.is_some(), "never the marker");
        }
        assert_eq!(letters(&p, 5), SpanStyle::default());
        assert_eq!(e.undo.depth(), depth + 1);
        clear(&mut e);
        assert_eq!(e.undo.depth(), depth + 1, "again: nothing to clear");
        type_text(&mut e, "X");
        assert_eq!(letters(&para(&e, 0), at), SpanStyle::default());
        ok(&mut e, Command::Undo);
        ok(&mut e, Command::Undo);
        assert_eq!(para(&e, 0).style_id.as_deref(), Some("Heading1"));
    }
}

/// Between two words no letter changes; what is typed there is plain.
#[test]
fn clear_all_between_two_words_changes_no_letter() {
    let title = para_in("Heading1", CENTRED, LOUD, "one, , two");
    let mut e = open(&styled(&title));
    caret(&mut e, 0, 5);
    let before = para(&e, 0);
    clear(&mut e);
    let p = para(&e, 0);
    assert_eq!((p.style_id.as_deref(), p.props.alignment), (None, None));
    assert_eq!(p.spans, before.spans);
    type_text(&mut e, "new");
    let p = para(&e, 0);
    assert_eq!(p.text, "one, new, two");
    assert_eq!(letters(&p, 6), SpanStyle::default());
    assert_eq!(letters(&p, 3).bold, Some(true));
    assert_eq!(letters(&p, 9).bold, Some(true));
}

#[test]
fn clear_all_in_an_empty_paragraph_clears_its_mark() {
    let mut e = open(&styled(&para_in("Heading1", CENTRED, LOUD, "")));
    caret(&mut e, 0, 0);
    clear(&mut e);
    type_text(&mut e, "plain");
    let p = para(&e, 0);
    assert_eq!((p.style_id.as_deref(), p.props.alignment), (None, None));
    assert_eq!(letters(&p, 2), SpanStyle::default());
}

/// The words a reader sees decide, and what is hidden beside one stays so.
#[test]
fn clear_all_at_a_caret_reveals_nothing() {
    let run = |rpr: &str, text: &str| {
        format!("<w:r><w:rPr>{rpr}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
    };
    let body = format!(
        "<w:p>{}{}{}</w:p>",
        run("<w:b/>", "one "),
        run("<w:b/><w:vanish/>", "secret"),
        run("<w:b/>", "two three"),
    );
    /* In front of the hidden text and behind it: one place on the page. */
    for at in [4, 10] {
        let mut e = open(&styled(&body));
        caret(&mut e, 0, at);
        clear(&mut e);
        let p = para(&e, 0);
        assert_eq!(p.style_at(6).vanish, Some(true), "caret {at}");
        assert_eq!(p.style_at(11), SpanStyle::default(), "the word shown there");
        assert_eq!(p.style_at(1).bold, Some(true));
        assert_eq!(p.style_at(15).bold, Some(true));
    }
}

#[test]
fn review_mode_takes_a_clear_at_a_caret_back() {
    check(&heading(), &|e| {
        caret(e, 0, 5);
        clear(e);
    });
}

/// The brush out of a bare caret: the clicked word gets the letters, its
/// paragraph the paragraph. Out of a selected word: the letters alone.
#[test]
fn a_bare_caret_carries_its_paragraph() {
    for whole in [true, false] {
        let mut e = open(&heading());
        if whole {
            caret(&mut e, 0, 5);
        } else {
            select(&mut e, 0, 4, 7);
        }
        ok(&mut e, Command::CopyFormatting);
        caret(&mut e, 1, 8);
        ok(&mut e, Command::PasteFormatting);
        let p = para(&e, 1);
        let (style, align) = match whole {
            true => (Some("Heading1"), Some(Alignment::Center)),
            false => (None, None),
        };
        assert_eq!((p.style_id.as_deref(), p.props.alignment), (style, align));
        assert_eq!(p.style_at(6).bold, Some(true), "the clicked word");
        assert_eq!(p.style_at(6).font_size, Some(28.0));
        assert_eq!(p.style_at(0), SpanStyle::default());
        assert_eq!(p.style_at(12), SpanStyle::default());
    }
}

/// And the other way round: body text's caret takes the heading away.
#[test]
fn a_caret_in_body_text_paints_a_heading_plain() {
    let mut e = open(&heading());
    caret(&mut e, 1, 2);
    ok(&mut e, Command::CopyFormatting);
    caret(&mut e, 0, 5);
    ok(&mut e, Command::PasteFormatting);
    let p = para(&e, 0);
    assert_eq!((p.style_id.as_deref(), p.props.alignment), (None, None));
    assert_eq!(p.style_at(5), SpanStyle::default(), "the clicked word");
}

#[test]
fn review_mode_takes_a_painted_paragraph_back() {
    check(&heading(), &|e| {
        caret(e, 0, 5);
        ok(e, Command::CopyFormatting);
        caret(e, 1, 8);
        ok(e, Command::PasteFormatting);
    });
}
