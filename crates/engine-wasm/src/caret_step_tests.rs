//! Issue #643 — where a step of the caret starts and ends.

use super::*;
use crate::review_record_tests::{open, p};
use crate::story_tab_tests::apply;
use format_docx::test_fixtures as fixtures;

fn caret_x(evt: &Event) -> f32 {
    match evt {
        Event::SelectionChanged { caret, .. } => caret.x,
        other => panic!("{other:?}"),
    }
}

/// Where Arabic and Latin text meet, one place of the text has two places on
/// the page, one at each end of the Arabic word. (Up and Down went from the
/// left one, so the caret jumped sideways with the first press.)
#[test]
fn a_first_step_down_goes_from_where_the_caret_is_drawn() {
    let line = "the line under it has a place for every column there is";
    let word = "\u{627}\u{644}\u{639}\u{631}\u{628}\u{64a}\u{629}";
    for direction in [
        MoveDirection::Down,
        MoveDirection::Up,
        MoveDirection::PageDown,
        MoveDirection::PageUp,
    ] {
        let lines = [line.to_string(), format!("ab {word}"), line.to_string()];
        let doc = DocumentTree::from_paragraphs(lines);
        let mut e = tests::test_engine_with_doc(doc);
        let step = |e: &mut Engine, direction| {
            let extend = false;
            let evt = apply(e, Command::MoveCaret { direction, extend });
            (caret_x(&evt), evt)
        };
        let at = bpos_top(1, 2);
        let (start, end) = (at.clone(), at.clone());
        let range = BridgeLogicalRange { start, end };
        let left = caret_x(&apply(&mut e, Command::SetSelection { range, caret: at }));
        // Over the space and through the word (#1227), to the place it begins
        // at: its right end.
        let mut reached = step(&mut e, MoveDirection::Right);
        for _ in word.chars() {
            reached = step(&mut e, MoveDirection::Right);
        }
        let (seam, evt) = reached;
        assert!(seam > left + 20.0, "drawn at the word's right end: {evt:?}");
        let (x, evt) = step(&mut e, direction);
        assert!(
            (x - seam).abs() < 8.0,
            "{direction:?}: from {seam} to {x}, {evt:?}"
        );
    }
}

/// With the field codes shown a field is crossed in one step, from either
/// side; a step into the paragraph above ends at that paragraph's end.
#[test]
fn a_shown_field_code_is_crossed_in_one_step() {
    let result = "<w:r><w:t>page 12</w:t></w:r>";
    let field = format!("<w:fldSimple w:instr=\"REF here\">{result}</w:fldSimple>");
    let see = "<w:r><w:t xml:space=\"preserve\">see </w:t></w:r>";
    let body = format!("<w:p>{see}{field}</w:p>{}", p("next"));
    let mut e = open(&fixtures::settings_docx(&body, "", "", ""));
    apply(&mut e, Command::SetFieldCodeView { enabled: true });
    let at = bpos_top(1, 0);
    let (start, end) = (at.clone(), at.clone());
    let range = BridgeLogicalRange { start, end };
    apply(&mut e, Command::SetSelection { range, caret: at });
    let extend = false;
    for (direction, to) in [
        (MoveDirection::WordLeft, bpos_top(0, 11)),
        (MoveDirection::WordLeft, bpos_top(0, 4)),
        (MoveDirection::WordRight, bpos_top(0, 11)),
    ] {
        apply(&mut e, Command::MoveCaret { direction, extend });
        let caret = e.selection.as_ref().map(|s| s.caret.clone());
        assert_eq!(caret, Some(to), "{direction:?}");
    }
}
