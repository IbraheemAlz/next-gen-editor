//! Issue #1250 — Tab and its like in front of an item of "List Bullet", whose
//! list has one level: in the body and in a table, in the saved file and back,
//! with review mode on.

use super::review_record_tests::{check, open, save, track};
use super::story_tab_tests::apply;
use super::*;
use engine::Paragraph;
use format_docx::test_fixtures::list_family_docx;

/// Where "pear" and "fig" (in a cell) are.
fn places() -> [(&'static str, BridgeLogicalPos); 2] {
    let mut cell = bpos_top(2, 0);
    let steps = &mut cell.path.steps;
    steps.push(BridgePathStep::Cell { row: 0, col: 0 });
    steps.push(BridgePathStep::Block { idx: 0 });
    [("pear", bpos_top(1, 0)), ("fig", cell)]
}

fn put_caret(e: &mut Engine, at: &BridgeLogicalPos) {
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    let caret = at.clone();
    apply(e, Command::SetSelection { range, caret });
}

fn tab(e: &mut Engine, shift: bool) {
    let evt = apply(e, Command::TabKey { shift });
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

/// The paragraph at the caret, whatever the file spelled it like.
fn at_caret(e: &Engine) -> Paragraph {
    let caret = e.selection.as_ref().expect("a caret").caret.clone();
    let path = bridge_to_engine_path(caret.path);
    let doc = e.undo.current();
    let mut p = doc.paragraph_at_path(&path).expect("a paragraph").clone();
    (p.dirty, p.source_xml) = (false, None);
    p
}

/// The text, the mark, the style and where the text starts, at the caret.
fn stands(e: &Engine) -> (String, String, String, i32) {
    let p = at_caret(e);
    let start = p.shown_indent().start_twips;
    (
        p.text,
        p.resolved_marker.expect("the bullet stays"),
        p.style_id.expect("a style"),
        start,
    )
}

fn stand(text: &str, style: &str, start: i32) -> (String, String, String, i32) {
    (text.into(), "\u{2022}".into(), style.into(), start)
}

#[test]
fn tab_goes_through_the_styles_and_shift_tab_back() {
    for (text, at) in places() {
        let mut e = open(&list_family_docx(3));
        put_caret(&mut e, &at);
        let mut want = vec![
            ("ListBullet", 432),
            ("ListBullet2", 864),
            ("ListBullet3", 1296),
        ];
        for (style, start) in &want {
            assert_eq!(stands(&e), stand(text, style, *start));
            let mut back = open(&save(&mut e));
            put_caret(&mut back, &at);
            assert_eq!(stands(&back), stand(text, style, *start), "reopened");
            tab(&mut e, false);
        }
        /* No style is left: a step further in, and that step back first. */
        assert_eq!(stands(&e), stand(text, "ListBullet3", 1440));
        tab(&mut e, true);
        while let Some((style, start)) = want.pop() {
            assert_eq!(stands(&e), stand(text, style, start), "back");
            tab(&mut e, true);
        }
        /* There is nothing to take back: a table has the key. */
        assert_eq!(stands(&e), stand(text, "ListBullet", 432));
    }
}

#[test]
fn without_a_next_style_the_item_stands_further_in() {
    for (text, at) in places() {
        let mut e = open(&list_family_docx(1));
        put_caret(&mut e, &at);
        let was = at_caret(&e);
        for (shift, start) in [(false, 720), (false, 1440), (true, 720), (true, 432)] {
            tab(&mut e, shift);
            assert_eq!(stands(&e), stand(text, "ListBullet", start));
        }
        assert_eq!(at_caret(&e), was);
    }
}

#[test]
fn the_change_is_recorded_and_taken_back() {
    for styles in [1, 3] {
        for (_, at) in places() {
            check(&list_family_docx(styles), &|e| {
                put_caret(e, &at);
                tab(e, false);
            });
        }
    }
    /* Recorded, the mark is still there for Shift+Tab. */
    let mut e = open(&list_family_docx(3));
    track(&mut e, true);
    let (text, at) = places().into_iter().next().unwrap();
    put_caret(&mut e, &at);
    tab(&mut e, false);
    assert_eq!(stands(&e), stand(text, "ListBullet2", 864));
    tab(&mut e, true);
    assert_eq!(stands(&e), stand(text, "ListBullet", 432));
}

/// Ctrl+M and the indent buttons are the same step.
#[test]
fn the_indent_keys_do_the_same() {
    for (styles, style, start) in [(3, "ListBullet2", 864), (1, "ListBullet", 720)] {
        for (text, at) in places() {
            let mut e = open(&list_family_docx(styles));
            put_caret(&mut e, &at);
            for (op, want) in [
                (
                    bridge::SelectionFormat::IndentMore,
                    stand(text, style, start),
                ),
                (
                    bridge::SelectionFormat::IndentLess,
                    stand(text, "ListBullet", 432),
                ),
            ] {
                apply(&mut e, Command::FormatSelection { op });
                assert_eq!(stands(&e), want);
            }
        }
    }
}
