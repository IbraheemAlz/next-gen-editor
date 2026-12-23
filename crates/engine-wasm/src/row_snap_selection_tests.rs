//! Issue #615 — the ENGINE's selection snaps to whole table rows when its
//! ends lie in different containers (`Engine::store_selection`, the one
//! normalisation behind `SetSelection`, `ExtendSelection[ToPoint]`,
//! Shift+arrows, `SelectUnitsInPage`, Tab and the re-clamp), so the
//! overlay, the clipboard and every command see the snapped range; Delete
//! clears the rows, Backspace and Cut (the shell sends Cut as a Backspace
//! after the copy) remove them. The reference is Word for the web
//! (2026-12-23): `Before` + a 3 x 3 table (`a1 a2 a3 / b1 b2 b3 / c1 c2 c3`),
//! caret at the start of `Before`, Shift+click inside `b2`. The tree-level
//! rules are pinned in `engine::row_snap_tests`; the real-UI twin is
//! `ts/e2e/table-row-snap.spec.ts`.

use super::*;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn para(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.to_string(),
        ..Default::default()
    })
}

fn grid(texts: &[&[&str]]) -> engine::Block {
    engine::Block::Table(engine::Table {
        grid: vec![2000; texts[0].len()],
        rows: texts
            .iter()
            .map(|row| engine::TableRow {
                cells: row
                    .iter()
                    .map(|t| engine::TableCell {
                        blocks: vec![para(t)],
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            })
            .collect(),
        dirty: true,
        ..Default::default()
    })
}

/// `Before`, the oracle's 3 x 3 table, `After`.
fn oracle() -> DocumentTree {
    let mut d = DocumentTree::new();
    d.blocks.clear();
    d.blocks.push_back(para("Before"));
    d.blocks.push_back(grid(&[
        &["a1", "a2", "a3"],
        &["b1", "b2", "b3"],
        &["c1", "c2", "c3"],
    ]));
    d.blocks.push_back(para("After"));
    d
}

fn top(idx: u32, offset: u32) -> BridgeLogicalPos {
    bpos_top(idx, offset)
}

/// Cell `(row, col)` of the table at body block 1, offset `offset`.
fn cell(row: u32, col: u32, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 1 },
                BridgePathStep::Cell { row, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset,
    }
}

fn engine() -> Engine {
    let mut e = tests::test_engine_with_doc(oracle());
    e.selection = Some(SelectionState {
        anchor: top(0, 0),
        caret: top(0, 0),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
    e
}

/// `SetSelection` from `anchor` to `caret`; the reply's range.
fn select(e: &mut Engine, anchor: BridgeLogicalPos, caret: BridgeLogicalPos) -> BridgeLogicalRange {
    match apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: anchor,
                end: caret.clone(),
            },
            caret,
        },
    ) {
        Event::SelectionChanged { range, .. } => range,
        other => panic!("SetSelection: {other:?}"),
    }
}

fn shift(e: &mut Engine, direction: MoveDirection) -> BridgeLogicalRange {
    match apply(
        e,
        Command::MoveCaret {
            direction,
            extend: true,
        },
    ) {
        Event::SelectionChanged { range, .. } => range,
        other => panic!("MoveCaret: {other:?}"),
    }
}

fn ends(e: &Engine) -> (BridgeLogicalPos, BridgeLogicalPos) {
    let s = e.selection.as_ref().expect("a selection");
    (s.anchor.clone(), s.caret.clone())
}

fn copy_plain(e: &mut Engine) -> String {
    match apply(
        e,
        Command::GetSelectionAsClipboard {
            include_docx: Some(false),
        },
    ) {
        Event::ClipboardPayload { plain, .. } => plain,
        other => panic!("GetSelectionAsClipboard: {other:?}"),
    }
}

fn key_delete(e: &mut Engine, forward: bool) {
    match apply(
        e,
        Command::DeleteAtCaret {
            forward,
            by_word: false,
        },
    ) {
        Event::SelectionChanged { .. } => {}
        other => panic!("DeleteAtCaret: {other:?}"),
    }
}

/// The body as text: paragraphs quoted, a table as `[row / row]`.
fn body(e: &Engine) -> String {
    e.undo
        .current()
        .blocks
        .iter()
        .map(|blk| match blk {
            engine::Block::Paragraph(p) => format!("{:?}", p.text),
            engine::Block::Table(t) => format!(
                "[{}]",
                t.rows
                    .iter()
                    .map(|r| r
                        .cells
                        .iter()
                        .map(|c| format!(
                            "{:?}",
                            c.blocks[0].as_paragraph().map_or("?", |p| &p.text)
                        ))
                        .collect::<Vec<_>>()
                        .join(" | "))
                    .collect::<Vec<_>>()
                    .join(" / ")
            ),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

const ORIGINAL: &str =
    r#""Before", ["a1" | "a2" | "a3" / "b1" | "b2" | "b3" / "c1" | "c2" | "c3"], "After""#;

#[test]
fn a_selection_from_the_body_into_a_cell_snaps_to_whole_rows() {
    let mut e = engine();
    let range = select(&mut e, top(0, 0), cell(1, 1, 1));
    assert_eq!(range.start, top(0, 0));
    assert_eq!(range.end, cell(1, 2, 2), "the end of row 2 (after `b3`)");
    assert_eq!(ends(&e), (top(0, 0), cell(1, 2, 2)), "the stored selection");
    assert!(
        matches!(
            e.selection.as_ref().map(|s| &s.kind),
            Some(SelectionKind::Linear)
        ),
        "a linear selection, not a cell rectangle"
    );
    /* The clipboard reads the whole rows, a3 and b3 included. */
    assert_eq!(copy_plain(&mut e), "Before\na1\ta2\ta3\nb1\tb2\tb3");
    /* Backward (anchor in the cell): the start snaps to the row's start,
    the anchor keeps its role. */
    let range = select(&mut e, cell(1, 1, 1), top(2, 2));
    assert_eq!(range.start, cell(1, 0, 0), "the start of row 2");
    assert_eq!(ends(&e), (cell(1, 0, 0), top(2, 2)));
}

#[test]
fn every_covered_cell_line_paints_its_full_width() {
    let mut e = engine();
    let rects = match apply(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: top(0, 0),
                end: cell(1, 1, 1),
            },
            caret: cell(1, 1, 1),
        },
    ) {
        Event::SelectionChanged { rects, .. } => rects,
        other => panic!("{other:?}"),
    };
    let geom = e.document_geometry().expect("geometry");
    for row in 0..3u32 {
        for col in 0..3u32 {
            let path = cell(row, col, 0).path;
            let line = geom
                .iter()
                .find(|l| l.path == path)
                .expect("a line per cell");
            let filled = rects
                .iter()
                .any(|r| r.x == line.hit_left && r.w == line.hit_width && r.y == line.y_top);
            assert_eq!(filled, row < 2, "cell ({row},{col}) filled: {filled}");
        }
    }
}

#[test]
fn delete_clears_the_rows_and_removes_the_covered_paragraph() {
    let mut e = engine();
    select(&mut e, top(0, 0), cell(1, 1, 1));
    key_delete(&mut e, true);
    assert_eq!(
        body(&e),
        r#"["" | "" | "" / "" | "" | "" / "c1" | "c2" | "c3"], "After""#
    );
    let home = BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 0 },
                BridgePathStep::Cell { row: 0, col: 0 },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset: 0,
    };
    assert_eq!(ends(&e), (home.clone(), home), "the caret in a1");
    let _ = apply(&mut e, Command::Undo);
    assert_eq!(body(&e), ORIGINAL, "one undo step");
}

#[test]
fn backspace_and_cut_remove_the_rows() {
    /* Cut = the copy, then the Backspace the shell dispatches. */
    for cut in [false, true] {
        let mut e = engine();
        select(&mut e, top(0, 0), cell(1, 1, 1));
        if cut {
            assert_eq!(copy_plain(&mut e), "Before\na1\ta2\ta3\nb1\tb2\tb3");
        }
        key_delete(&mut e, false);
        assert_eq!(body(&e), r#"["c1" | "c2" | "c3"], "After""#, "cut={cut}");
        let _ = apply(&mut e, Command::Undo);
        assert_eq!(body(&e), ORIGINAL);
    }
}

#[test]
fn shift_down_from_the_body_selects_the_first_row_whole() {
    let mut e = engine();
    let range = shift(&mut e, MoveDirection::Down);
    assert_eq!(range.start, top(0, 0));
    assert_eq!(range.end, cell(0, 2, 2), "the end of row 1 (after `a3`)");
    let range = shift(&mut e, MoveDirection::Down);
    assert_eq!(range.end, cell(1, 2, 2), "then row 2");
}

#[test]
fn shift_arrows_extend_from_the_placed_end_never_trapped_at_the_row_edge() {
    let mut e = engine();
    select(&mut e, top(0, 0), cell(1, 0, 1));
    assert_eq!(ends(&e).1, cell(1, 2, 2));
    /* Shift+Left moves the end the user placed (`b|1` → `|b1`): still in
    row 2, still snapped to its end — the snapped edge would have stepped
    back into `b3` and snapped straight back for ever. */
    let range = shift(&mut e, MoveDirection::Left);
    assert_eq!(range.end, cell(1, 2, 2));
    /* An echo of the snapped selection (the shell re-sending it) keeps
    the placed end. */
    let (a, c) = ends(&e);
    select(&mut e, a, c);
    /* Once more: the end leaves row 2 for the end of `a3`, row 1. */
    let range = shift(&mut e, MoveDirection::Left);
    assert_eq!(range.end, cell(0, 2, 2), "row 1 only");
}

#[test]
fn shift_click_extends_from_the_placed_anchor() {
    /* Anchor in `b2`, extended into `After`: snapped to row 2's start;
    extended back into `b3`, the selection is the cells `b2 .. b3` of the
    anchor the user placed — not from the snapped row start. */
    let mut e = engine();
    select(&mut e, cell(1, 1, 1), cell(1, 1, 1));
    let evt = apply(
        &mut e,
        Command::ExtendSelection {
            to: top(2, 2),
            modifier: bridge::SelectionModifier::Shift,
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }));
    assert_eq!(ends(&e).0, cell(1, 0, 0), "snapped to row 2's start");
    let _ = apply(
        &mut e,
        Command::ExtendSelection {
            to: cell(1, 2, 1),
            modifier: bridge::SelectionModifier::Shift,
        },
    );
    let s = e.selection.clone().expect("a selection");
    assert_eq!(s.anchor, cell(1, 1, 1), "the placed anchor is back");
    assert!(
        matches!(
            s.kind,
            SelectionKind::TableCells {
                from_row: 1,
                from_col: 1,
                to_row: 1,
                to_col: 2,
                ..
            }
        ),
        "{:?}",
        s.kind
    );
}

#[test]
fn a_selection_inside_one_table_is_not_snapped() {
    let mut e = engine();
    let range = select(&mut e, cell(0, 1, 1), cell(1, 1, 1));
    assert_eq!((range.start, range.end), (cell(0, 1, 1), cell(1, 1, 1)));
    assert!(matches!(
        e.selection.as_ref().map(|s| &s.kind),
        Some(SelectionKind::TableCells { .. })
    ));
}

/// Review mode, Delete over the snapped rows: their cells' text is marked
/// deleted, the rows are not; nothing is removed.
#[test]
fn review_mode_delete_marks_the_rows_cells_text() {
    let mut e = engine();
    let _ = apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    select(&mut e, top(0, 0), cell(1, 1, 1));
    key_delete(&mut e, true);
    assert_eq!(body(&e), ORIGINAL, "nothing removed");
    let doc = e.undo.current();
    let engine::Block::Table(t) = &doc.blocks[1] else {
        panic!("the table stays");
    };
    for (r, row) in t.rows.iter().enumerate() {
        assert!(row.props.revisions.is_empty(), "row {r} not marked");
        let marked = row.cells.iter().all(|c| {
            c.blocks[0].as_paragraph().is_some_and(|p| {
                p.revisions
                    .iter()
                    .any(|x| x.kind == engine::RevisionKind::Delete)
            })
        });
        assert_eq!(marked, r < 2, "row {r} text marked: {marked}");
    }
}
