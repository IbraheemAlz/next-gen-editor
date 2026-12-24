//! Issue #643 — where Arabic and Latin text meet, one place of the text has
//! two places on the page, one at each end of the Arabic word. Up, Down,
//! PageUp and PageDown go from the one the caret is drawn at. (They went from
//! the left one, so the caret jumped sideways with the first press.)

use super::*;
use crate::story_tab_tests::apply;

fn caret_x(evt: &Event) -> f32 {
    match evt {
        Event::SelectionChanged { caret, .. } => caret.x,
        other => panic!("{other:?}"),
    }
}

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
        // Over the space, to the place the word begins at: its right end.
        let (seam, evt) = step(&mut e, MoveDirection::Right);
        assert!(seam > left + 20.0, "drawn at the word's right end: {evt:?}");
        let (x, evt) = step(&mut e, direction);
        assert!(
            (x - seam).abs() < 8.0,
            "{direction:?}: from {seam} to {x}, {evt:?}"
        );
    }
}
