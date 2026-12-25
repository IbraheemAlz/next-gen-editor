//! Issue #615 — the ENGINE's selection snaps to whole table rows when its
//! ends lie in different containers (`Engine::store_selection`, the one
//! normalisation behind `SetSelection`, `ExtendSelection[ToPoint]`,
//! Shift+arrows, `SelectUnitsInPage`, Tab and the re-clamp), so the
//! overlay, the clipboard and every command see the snapped range; Delete
//! clears the rows, Backspace and Cut (the shell sends Cut as a Backspace
//! after the copy) remove them, and a replace (typing, a paste, Enter, an
//! IME commit) clears them too (#756). The reference is Word for the web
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
fn every_covered_cell_is_highlighted_whole() {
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
            let cell = line.cells[0];
            let filled = rects.iter().any(|r| {
                [r.x, r.y, r.x + r.w, r.y + r.h]
                    == [cell.x0, cell.y0, cell.x1, cell.y1].map(f32::round)
            });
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

/// The four ways to REPLACE the selection, each inserting `X`.
const REPLACES: [&str; 5] = ["typing", "IME", "paste", "HTML paste", "ReplaceRange"];

fn replace_with_x(e: &mut Engine, how: &str) {
    let cmds = match how {
        "typing" => vec![Command::InsertText {
            at: None,
            text: "X".into(),
        }],
        "IME" => vec![
            Command::BeginComposition { at: None },
            Command::UpdateComposition {
                text: "X".into(),
                target_range: None,
            },
            Command::EndComposition { commit: true },
        ],
        "paste" => vec![Command::PastePlain { text: "X".into() }],
        "HTML paste" => vec![Command::PasteHtml {
            html: "<p>X</p>".into(),
            media: Vec::new(),
        }],
        _ => {
            let (start, end) = ends(e);
            vec![Command::ReplaceRange {
                range: BridgeLogicalRange { start, end },
                text: "X".into(),
            }]
        }
    };
    for cmd in cmds {
        let _ = apply(e, cmd);
    }
}

/// Issue #756 (Word for the web, 2026-12-24) — a REPLACE of the snapped
/// selection clears the rows and keeps them, as Delete does. From the START
/// of `Before` the paragraph goes and the text stands in the first cell;
/// from its middle the text follows what is left of it. One Undo brings
/// the text, the rows and the selection back.
#[test]
fn a_replace_clears_the_rows_and_goes_where_the_range_starts() {
    for how in REPLACES {
        for (from, want) in [
            (
                0,
                r#"["X" | "" | "" / "" | "" | "" / "c1" | "c2" | "c3"], "After""#,
            ),
            (
                3,
                r#""BefX", ["" | "" | "" / "" | "" | "" / "c1" | "c2" | "c3"], "After""#,
            ),
        ] {
            let mut e = engine();
            select(&mut e, top(0, from), cell(1, 1, 1));
            replace_with_x(&mut e, how);
            assert_eq!(body(&e), want, "{how} from {from}");
            let (anchor, caret) = ends(&e);
            assert_eq!(anchor, caret, "{how}: a collapsed caret");
            assert_eq!(caret.offset, from + 1, "{how}: right behind the X");
            let _ = apply(&mut e, Command::Undo);
            assert_eq!(body(&e), ORIGINAL, "{how}: one undo step");
            assert_eq!(ends(&e), (top(0, from), cell(1, 2, 2)), "{how}: selected");
        }
        /* From a cell into the text after the table. */
        let mut e = engine();
        select(&mut e, cell(1, 1, 1), top(2, 2));
        replace_with_x(&mut e, how);
        assert_eq!(
            body(&e),
            r#""Before", ["a1" | "a2" | "a3" / "X" | "" | "" / "" | "" | ""], "ter""#,
            "{how} from a cell"
        );
    }
}

/// Enter over the snapped rows: cleared, the break where the range starts.
#[test]
fn enter_over_the_rows_clears_them() {
    let mut e = engine();
    select(&mut e, top(0, 3), cell(1, 1, 1));
    let _ = apply(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(
        body(&e),
        r#""Bef", "", ["" | "" | "" / "" | "" | "" / "c1" | "c2" | "c3"], "After""#
    );
    assert_eq!(ends(&e), (top(1, 0), top(1, 0)));
    let _ = apply(&mut e, Command::Undo);
    assert_eq!(body(&e), ORIGINAL);
    /* From the start of `Before`: the break lands in the first cell. */
    select(&mut e, top(0, 0), cell(1, 1, 1));
    let _ = apply(&mut e, Command::SplitParagraph { at: None });
    let engine::Block::Table(t) = &e.undo.current().blocks[0] else {
        panic!("the table leads the document");
    };
    assert_eq!(t.rows.len(), 3, "the rows stay");
    assert_eq!(t.rows[0].cells[0].blocks.len(), 2, "two empty paragraphs");
}

/// Select All in a document that ENDS in a table runs past the table
/// (issue #637): typing over it leaves the typed text alone.
#[test]
fn typing_over_select_all_still_replaces_a_table_that_ends_the_document() {
    let mut e = engine();
    let mut d = oracle();
    d.blocks.pop_back();
    e.undo = UndoStack::new(d, 100);
    let _ = apply(&mut e, Command::SelectAll);
    replace_with_x(&mut e, "typing");
    assert_eq!(body(&e), r#""X""#);
}

/// Issue #756 — review mode: a replace records the rows' cell text as
/// deleted and marks no row; the text goes in where the range starts.
/// Accepting leaves cleared rows, rejecting the document as it was.
#[test]
fn a_replace_in_review_mode_marks_the_cells_text() {
    for how in REPLACES {
        let mut e = engine();
        let _ = apply(&mut e, Command::ToggleTrackChanges { enabled: true });
        select(&mut e, top(0, 3), cell(1, 1, 1));
        replace_with_x(&mut e, how);
        let doc = e.undo.current();
        let engine::Block::Table(t) = &doc.blocks[1] else {
            panic!("{how}: the table stays");
        };
        assert!(
            t.rows.iter().all(|r| r.props.revisions.is_empty()),
            "{how}: no row is marked deleted"
        );
        let text = |accept: bool| {
            let mut e = engine();
            e.undo = UndoStack::new(doc.resolve_all_revisions(accept), 100);
            body(&e)
        };
        assert_eq!(
            text(true),
            r#""BefX", ["" | "" | "" / "" | "" | "" / "c1" | "c2" | "c3"], "After""#,
            "{how}: accepted"
        );
        assert_eq!(text(false), ORIGINAL, "{how}: rejected");
    }
}

/// The same in every story: a header, a footnote and a text box holding
/// `Before` and a 2 x 2 table.
#[test]
fn a_replace_clears_the_rows_in_every_story() {
    let enter: [(&str, Command); 3] = [
        (
            "header",
            Command::EnterHeaderFooter {
                page: 0,
                area: bridge::HeaderFooterArea::Header,
                slot: None,
            },
        ),
        (
            "footnote",
            Command::InsertFootnote {
                at: Some(top(0, 6)),
            },
        ),
        (
            "text box",
            Command::InsertTextBox {
                at: Some(top(0, 6)),
                width_emu: 1_828_800,
                height_emu: 914_400,
            },
        ),
    ];
    for (door, cmd) in enter {
        for tracking in [false, true] {
            let mut e = engine();
            let _ = apply(&mut e, cmd.clone());
            let part = e.active_story.part().expect("inside a story");
            let blocks = vec![para("Before"), grid(&[&["a1", "a2"], &["b1", "b2"]])];
            let mut edited = e.story_doc().expect("the story's tree");
            edited.blocks = blocks.into_iter().collect();
            e.undo = UndoStack::new(write_story(e.undo.current(), &part, &edited), 100);
            e.tracking_changes = tracking;
            select(&mut e, top(0, 0), cell(0, 1, 1));
            replace_with_x(&mut e, "typing");
            let doc = e.undo.current().resolve_all_revisions(true);
            e.undo = UndoStack::new(doc, 100);
            let got = e.with_selection_doc(|d| {
                let mut shown = engine();
                shown.undo = UndoStack::new(d.clone(), 100);
                body(&shown)
            });
            /* A tracked replace keeps the struck paragraph the text went
            into, so once accepted it still stands above the table. */
            let want = if tracking {
                r#""X", ["" | "" / "b1" | "b2"]"#
            } else {
                r#"["X" | "" / "b1" | "b2"]"#
            };
            assert_eq!(got, want, "{door} tracking={tracking}");
        }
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

/// Issue #788 — the reply counts the words of what is selected (snapped rows,
/// a cell rectangle, a story's own text) and carries nothing for a caret, so
/// typing costs no count.
#[test]
fn the_reply_counts_the_selected_words() {
    fn words(evt: Event) -> Option<u32> {
        match evt {
            Event::SelectionChanged {
                selection_words, ..
            } => selection_words,
            other => panic!("{other:?}"),
        }
    }
    let mut e = engine();
    assert_eq!(
        words(apply(&mut e, Command::SelectAll)),
        Some(1 + 9 + 1),
        "Before, nine cells, After"
    );
    let home = Command::MoveCaret {
        direction: MoveDirection::DocHome,
        extend: false,
    };
    assert_eq!(words(apply(&mut e, home)), None);

    /* From `Before` into b2: rows 1 and 2 are selected whole. */
    select(&mut e, top(0, 0), cell(1, 1, 1));
    assert_eq!(words(e.selection_changed()), Some(1 + 6));
    /* From a1 to b2: four cells, not the six the document order passes. */
    select(&mut e, cell(0, 0, 0), cell(1, 1, 2));
    assert_eq!(words(e.selection_changed()), Some(4));
}
