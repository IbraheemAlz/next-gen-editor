//! Issue #1032 — as many `PageUp` as `PageDown` end on the line, and in the
//! column, they began in, whatever the height of the view.

use super::story_tab_tests::apply;
use super::uneven_columns_tests::columns_engine;
use super::*;
use MoveDirection::{Down, PageDown, PageUp};

fn lines(n: usize) -> Engine {
    let mut doc = seeded_document("line 1 of the text");
    for i in 2..=n {
        let next = seeded_document(&format!("line {i} of the text"));
        doc.blocks.push_back(next.blocks[0].clone());
    }
    crate::tests::test_engine_with_doc(doc)
}

fn press(e: &mut Engine, direction: MoveDirection, extend: bool) -> BridgeLogicalPos {
    let evt = apply(e, Command::MoveCaret { direction, extend });
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    e.selection.clone().expect("a caret").caret
}

fn put(e: &mut Engine, at: BridgeLogicalPos) {
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    apply(e, Command::SetSelection { range, caret: at });
}

/// Three steps each way: every step back is where the one there came from.
#[track_caller]
fn there_and_back(e: &mut Engine, start: &BridgeLogicalPos, extend: bool, what: &str) {
    for (there, back) in [(PageDown, PageUp), (PageUp, PageDown)] {
        put(e, start.clone());
        let mut seen = vec![start.clone()];
        for _ in 0..3 {
            seen.push(press(e, there, extend));
        }
        assert!(seen.windows(2).all(|w| w[0] != w[1]), "{what}: {seen:?}");
        for _ in 0..3 {
            seen.pop();
            assert_eq!(Some(&press(e, back, extend)), seen.last(), "{what}");
        }
        let sel = e.selection.clone().expect("a caret");
        assert_eq!(&sel.anchor, start, "{what}");
    }
}

#[test]
fn as_many_pages_up_as_down_end_where_they_began() {
    let mut e = lines(400);
    /* Every height the toolbar can leave, 1 px apart; the text runs over
    page gaps and margins on the way. */
    for height in 300..=500 {
        e.lazy_layout.viewport_h = height as f32;
        let start = bpos_top(150 + height % 40, 9);
        there_and_back(&mut e, &start, height % 2 == 0, &format!("{height} px"));
    }
}

#[test]
fn the_steps_cancel_out_in_every_column() {
    let mut e = columns_engine();
    e.lazy_layout.min_target_y = 1.0e9;
    let all = e.document_geometry().expect("lines");
    for column in 0..3 {
        let mut of_column: Vec<&LineGeom> = all
            .iter()
            .filter(|l| l.column.order == (0, (1, column)))
            .collect();
        of_column.sort_by(|a, b| a.y_top.total_cmp(&b.y_top));
        let [first, .., last] = of_column[..] else {
            panic!("column {column} holds {} lines", of_column.len());
        };
        /* From its middle, two steps either way stay in the column. */
        e.lazy_layout.viewport_h = (last.y_top - first.y_top) / 5.0;
        let line = of_column[of_column.len() / 2];
        let start = BridgeLogicalPos {
            path: line.path.clone(),
            offset: line.start_byte,
        };
        put(&mut e, start.clone());
        for (there, back) in [(PageDown, PageUp), (PageUp, PageDown)] {
            press(&mut e, there, false);
            press(&mut e, there, false);
            press(&mut e, back, false);
            assert_eq!(press(&mut e, back, false), start, "column {column}");
        }
    }
}

#[test]
fn a_run_ends_with_any_other_key_and_at_the_ends_of_the_text() {
    let mut e = lines(200);
    e.lazy_layout.viewport_h = 400.0;
    let line = |at: &BridgeLogicalPos| match at.path.steps[0] {
        BridgePathStep::Block { idx } => idx as i64,
        _ => panic!("{at:?}"),
    };
    put(&mut e, bpos_top(0, 3));
    let per_press = line(&press(&mut e, PageDown, false));
    assert!(per_press > 5, "{per_press}");
    /* However often a key is pressed at the end of the text, one step back
    is one step. */
    for (there, back, last) in [(PageDown, PageUp, 199), (PageUp, PageDown, 0)] {
        for _ in 0..40 {
            press(&mut e, there, false);
        }
        assert_eq!(line(&press(&mut e, there, false)), last);
        let away = (line(&press(&mut e, back, false)) - last).abs();
        assert!(
            (away - per_press).abs() <= 6,
            "{away} lines, not {per_press}"
        );
    }
    /* Another key, a click, a letter: the next step counts from there. */
    for ends in [
        Command::MoveCaret {
            direction: Down,
            extend: false,
        },
        Command::PlaceCaretAtPoint {
            page: 0,
            at: BridgePoint { x: 100.0, y: 300.0 },
        },
        Command::InsertText {
            at: None,
            text: "x".into(),
        },
    ] {
        put(&mut e, bpos_top(60, 3));
        press(&mut e, PageDown, false);
        assert!(e.lazy_layout.page_run.is_some());
        apply(&mut e, ends);
        assert!(e.lazy_layout.page_run.is_none());
    }
}
