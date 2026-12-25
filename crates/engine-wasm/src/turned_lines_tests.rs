//! Issue #1061 — a click, the caret, a selection and the arrow keys in text
//! that is turned.

use super::*;
use crate::cell_flow::tests::open;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

/// `before`, a table of three cells (turned as `way` says between two upright
/// ones, 80 pt wide and 100 pt high), `after`.
fn doc(way: &str) -> Engine {
    let cell = |pr: &str, text: &str| {
        format!(
            r#"<w:tc><w:tcPr><w:tcW w:w="1600" w:type="dxa"/>{pr}</w:tcPr><w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p></w:tc>"#
        )
    };
    let turned = cell(
        &format!(r#"<w:textDirection w:val="{way}"/>"#),
        "these words run along the cell in several lines",
    );
    open(&format!(
        r#"<w:p><w:r><w:t>before</w:t></w:r></w:p><w:tbl><w:tblPr><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="1600"/><w:gridCol w:w="1600"/><w:gridCol w:w="1600"/></w:tblGrid><w:tr><w:trPr><w:trHeight w:val="2000" w:hRule="exact"/></w:trPr>{}{turned}{}</w:tr></w:tbl><w:p><w:r><w:t>after</w:t></w:r></w:p>"#,
        cell("", "left"),
        cell("", "right"),
    ))
}

fn in_cell(col: u32, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 1 },
                BridgePathStep::Cell { row: 0, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset,
    }
}

fn select(e: &mut Engine, start: &BridgeLogicalPos, end: &BridgeLogicalPos) -> Vec<BridgeRect> {
    let set = Command::SetSelection {
        range: BridgeLogicalRange {
            start: start.clone(),
            end: end.clone(),
        },
        caret: end.clone(),
    };
    match block_on(e.apply(set)) {
        Event::SelectionChanged { rects, .. } => rects,
        other => panic!("SetSelection: {other:?}"),
    }
}

fn press(e: &mut Engine, direction: MoveDirection) -> BridgeLogicalPos {
    let evt = block_on(e.apply(Command::MoveCaret {
        direction,
        extend: false,
    }));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    e.selection.clone().expect("a selection").caret
}

fn turned_lines(geom: &[LineGeom]) -> Vec<&LineGeom> {
    geom.iter().filter(|l| l.turn.is_some()).collect()
}

/// The cell's box on the page: 80 pt from the start of the text area, under
/// the first line.
fn cell_box(geom: &[LineGeom]) -> HitRect {
    turned_lines(geom)[0].cells[0]
}

#[test]
fn a_click_meets_the_letter_that_is_painted_there() {
    for way in ["btLr", "tbRl"] {
        let e = doc(way);
        let geom = e.document_geometry().expect("lines");
        let lines = turned_lines(&geom);
        assert!(lines.len() >= 3, "{way}: several lines");
        let cell = cell_box(&geom);
        let size = [cell.x1 - cell.x0, cell.y1 - cell.y0].map(|px| px / e.scale());
        assert!(
            (size[0] - 80.0).abs() < 0.1 && (size[1] - 100.0).abs() < 0.1,
            "{size:?}"
        );
        for line in &lines {
            for slot in &line.slots {
                let caret = line.on_page(BridgeRect {
                    x: slot.x + 0.5,
                    y: line.baseline - 3.0,
                    w: 0.0,
                    h: 2.0,
                });
                let (x, y) = (caret.x + caret.w / 2.0, caret.y);
                assert!(cell.contains(x, y), "{way}: in the cell");
                let (hit, ..) = hit_test_geom_hinted(&geom, x, y);
                assert_eq!(hit.path, line.path);
                assert_eq!(hit.offset, slot.byte, "{way} at ({x}, {y})");
            }
        }
        /* The first line stands at the left of text that runs up, at the
        right of text that runs down; its first letter at the bottom, at the
        top. */
        let first = lines[0].on_page(BridgeRect {
            x: lines[0].slots[0].x,
            y: lines[0].baseline,
            w: 0.0,
            h: 0.0,
        });
        let up = way == "btLr";
        assert_eq!(first.x < (cell.x0 + cell.x1) / 2.0, up, "{way}");
        assert_eq!(first.y > (cell.y0 + cell.y1) / 2.0, up, "{way}");
        /* The cells beside it are hit as before, at every height. */
        for y in [cell.y0 + 2.0, cell.y1 - 2.0] {
            let at = |x| hit_test_geom(&geom, x, y).path;
            assert_eq!(at(cell.x0 - 10.0), in_cell(0, 0).path, "{way}");
            assert_eq!(at(cell.x1 + 10.0), in_cell(2, 0).path, "{way}");
        }
    }
}

/// The caret lies across the cell, a selection along it.
#[test]
fn the_caret_and_the_selection_are_turned_with_the_text() {
    for way in ["btLr", "tbRl"] {
        let mut e = doc(way);
        let geom = e.document_geometry().expect("lines");
        let cell = cell_box(&geom);
        let caret = select(&mut e, &in_cell(1, 5), &in_cell(1, 5));
        let evt = e.selection_changed();
        let Event::SelectionChanged {
            caret: caret_rect, ..
        } = &evt
        else {
            panic!("{evt:?}");
        };
        assert!(caret.is_empty() || caret.iter().all(|r| r.w * r.h < 40.0));
        assert!(caret_rect.w > 3.0 * caret_rect.h, "{way}: {caret_rect:?}");
        let word = select(&mut e, &in_cell(1, 0), &in_cell(1, 5));
        assert_eq!(word.len(), 1, "{word:?}");
        assert!(word[0].h > 1.5 * word[0].w, "{way}: {:?}", word[0]);
        assert!(cell.contains(word[0].x, word[0].y), "{way}: {:?}", word[0]);
        assert!(cell.contains(word[0].x + word[0].w - 1.0, word[0].y + word[0].h - 1.0));
    }
}

/// An arrow moves the caret the way it points.
#[test]
fn the_arrow_keys_are_those_of_the_page() {
    use MoveDirection::{Down, Left, Right, Up};
    for (way, forward, back, next, previous) in [
        ("btLr", Up, Down, Right, Left),
        ("tbRl", Down, Up, Left, Right),
    ] {
        let mut e = doc(way);
        select(&mut e, &in_cell(1, 3), &in_cell(1, 3));
        assert_eq!(press(&mut e, forward), in_cell(1, 4), "{way}");
        assert_eq!(press(&mut e, back), in_cell(1, 3), "{way}");
        let first = turned_lines(&e.document_geometry().expect("lines"))[0].end_byte;
        let below = press(&mut e, next);
        assert!(
            below.path == in_cell(1, 0).path && below.offset >= first,
            "{way}: {below:?}"
        );
        assert_eq!(
            press(&mut e, previous),
            in_cell(1, 3),
            "{way}: the column is kept"
        );
        /* Out of the cell, to the one that stands there. */
        let beside = if way == "btLr" { 0 } else { 2 };
        assert_eq!(
            press(&mut e, previous).path,
            in_cell(beside, 0).path,
            "{way}"
        );
    }
}

/// Coming from above the caret enters at the end of the line that is there,
/// and goes on along it.
#[test]
fn the_caret_walks_through_a_turned_cell() {
    use MoveDirection::Down;
    let mut e = doc("tbRl");
    let geom = e.document_geometry().expect("lines");
    let cell = cell_box(&geom);
    let top = BridgeLogicalPos {
        path: bpos_top(0, 0).path,
        offset: 6,
    };
    select(&mut e, &top, &top);
    /* The column of the caret, in the middle of the turned cell. */
    e.selection.as_mut().expect("a selection").ideal_x = Some(cell.x1 - 12.0);
    let entered = press(&mut e, Down);
    assert_eq!(entered, in_cell(1, 0), "at the top of the first line");
    assert_eq!(press(&mut e, Down), in_cell(1, 1));
}

/// A turned cell that holds a table of two columns, 80 pt in all, in a row
/// 120 pt high.
fn doc_with_a_table() -> Engine {
    let inner = r#"<w:tbl><w:tblPr><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="800"/><w:gridCol w:w="800"/></w:tblGrid><w:tr><w:tc><w:tcPr/><w:p><w:r><w:t>aa</w:t></w:r></w:p></w:tc><w:tc><w:tcPr/><w:p><w:r><w:t>bb</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"#;
    open(&format!(
        r#"<w:tbl><w:tblPr><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="1600"/></w:tblGrid><w:tr><w:trPr><w:trHeight w:val="2400" w:hRule="atLeast"/></w:trPr><w:tc><w:tcPr><w:textDirection w:val="btLr"/></w:tcPr>{inner}</w:tc></w:tr></w:tbl><w:p/>"#
    ))
}

/// Nested in a turned cell, a table is hit where it is painted.
#[test]
fn a_table_in_a_turned_cell_turns_with_it() {
    let e = doc_with_a_table();
    let geom = e.document_geometry().expect("lines");
    let of = |text: u32| {
        geom.iter()
            .find(|l| matches!(l.path.steps.get(3), Some(&BridgePathStep::Cell { col, .. }) if col == text))
            .expect("an inner line")
    };
    let (a, b) = (of(0), of(1));
    let (outer, a, b) = (a.cells[0], a.cells[1], b.cells[1]);
    assert!(
        b.y1 <= a.y0 + 0.1 && (a.x0 - b.x0).abs() < 0.1,
        "{a:?} under {b:?}"
    );
    let column = (a.y1 - a.y0) / e.scale();
    assert!(
        (column - 40.0).abs() < 0.1,
        "its columns lie along the height: {column}"
    );
    for cell in [a, b] {
        assert!(cell.x0 >= outer.x0 - 0.1 && cell.y0 >= outer.y0 - 0.1);
        let hit = hit_test_geom(&geom, (cell.x0 + cell.x1) / 2.0, (cell.y0 + cell.y1) / 2.0);
        let col = u32::from(cell == b);
        assert!(
            matches!(hit.path.steps[3], BridgePathStep::Cell { col: c, .. } if c == col),
            "{hit:?}"
        );
    }
}

/// A table with such a cell is known again at the next layout: it comes out
/// of the cache, and no note calls the cache broken. So does one whose turned
/// cell holds a table that is shorter than the row is high.
#[test]
fn a_table_with_a_turned_cell_comes_out_of_the_cache() {
    let hits = || table_cache::TABLE_CACHE_HITS.with(std::cell::Cell::get);
    for (what, e) in [
        ("up", doc("btLr")),
        ("down", doc("tbRl")),
        ("with a table", doc_with_a_table()),
    ] {
        let lay = || {
            let before = hits();
            let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("lays out");
            let notes = info.degradations;
            assert!(notes.is_empty(), "{what}: {notes:?}");
            (pages, hits() - before)
        };
        let (first, _) = lay();
        assert_eq!(lay(), (first, 1), "{what}");
    }
}
