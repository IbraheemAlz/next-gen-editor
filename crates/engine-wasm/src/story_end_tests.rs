//! Issues #637 / #638 — the end of a story that ENDS in a table.
//!
//! Ctrl+End, Select All and Shift+Down past the last line resolved to the
//! last TOP-LEVEL paragraph anywhere in the story, so in `[paragraph,
//! table]` they stopped above the table; and in a table-only story they
//! could land in a vertically merged continuation cell, which is never
//! laid out (the caret was drawn on the story's first line while typing
//! went into an invisible paragraph).
//!
//! Every test drives real `Command`s through `Engine::apply`; the real-UI
//! twin is `ts/e2e/story-end-table.spec.ts`.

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

/// Apply `cmd`; the selection it leaves and the caret rect.
fn apply(e: &mut Engine, cmd: Command) -> (BridgeLogicalRange, BridgeRect) {
    match block_on(e.apply(cmd)) {
        Event::SelectionChanged { range, caret, .. } => (range, caret),
        other => panic!("expected SelectionChanged, got {other:?}"),
    }
}

fn para(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.to_string(),
        ..Default::default()
    })
}

fn cell(text: &str, v_merge: engine::VMergeRole) -> engine::TableCell {
    engine::TableCell {
        props: engine::CellProperties {
            v_merge,
            ..Default::default()
        },
        blocks: vec![para(text)],
        ..Default::default()
    }
}

/// `a0 | logo` over `a1 | (merged)`; `merged == false` puts `b1` there.
fn table(merged: bool) -> engine::Block {
    use engine::VMergeRole::{Continue, None, Restart};
    let right = if merged {
        [cell("logo", Restart), cell("", Continue)]
    } else {
        [cell("b0", None), cell("b1", None)]
    };
    let [r0, r1] = right;
    engine::Block::Table(engine::Table {
        grid: vec![3000, 3000],
        rows: vec![
            engine::TableRow {
                cells: vec![cell("a0", None), r0],
                ..Default::default()
            },
            engine::TableRow {
                cells: vec![cell("a1", None), r1],
                ..Default::default()
            },
        ]
        .into(),
        dirty: true,
        ..Default::default()
    })
}

fn body(blocks: Vec<engine::Block>) -> Engine {
    let mut doc = DocumentTree::new();
    doc.blocks = blocks.into_iter().collect();
    tests::test_engine_with_doc(doc)
}

/// An engine editing a header part made of `blocks`.
fn header(blocks: Vec<engine::Block>) -> Engine {
    let doc = DocumentTree::from_text("body")
        .with_updated_header_part("ngeHf1", blocks)
        .set_section_hf_default_ref_at(
            engine::LogicalPos::new(engine::BlockPath::top(0), 0),
            true,
            "ngeHf1",
        );
    let mut e = tests::test_engine_with_doc(doc);
    let _ = block_on(e.apply(Command::EnterHeaderFooter {
        page: 0,
        area: bridge::HeaderFooterArea::Header,
        slot: None,
    }));
    assert!(e.story_active());
    e
}

fn cell_pos(block: u32, row: u32, col: u32, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: block },
                BridgePathStep::Cell { row, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset,
    }
}

fn press(
    e: &mut Engine,
    direction: MoveDirection,
    extend: bool,
) -> (BridgeLogicalRange, BridgeRect) {
    apply(e, Command::MoveCaret { direction, extend })
}

/// Ctrl+End lands at the end of the trailing table's last laid-out cell,
/// the caret is DRAWN there (on that cell's line, below the story's first
/// one), and typing goes where the caret is.
fn assert_ctrl_end(mut e: Engine, table_at: u32, end: BridgeLogicalPos, what: &str) {
    press(&mut e, MoveDirection::DocHome, false);
    let (range, caret) = press(&mut e, MoveDirection::DocEnd, false);
    assert_eq!(range.start, end, "{what}");
    assert_eq!(range.end, end, "{what}");
    let first = apply(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: cell_pos(table_at, 0, 0, 0),
                end: cell_pos(table_at, 0, 0, 0),
            },
            caret: cell_pos(table_at, 0, 0, 0),
        },
    )
    .1;
    assert!(
        caret.y > first.y + first.h / 2.0,
        "{what}: the caret is on the last row: {caret:?} vs {first:?}"
    );
    press(&mut e, MoveDirection::DocEnd, false);
    let (range, _) = apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "!".into(),
        },
    );
    assert_eq!(range.start.path, end.path, "{what}");
    let text = e.with_selection_doc(|d| {
        d.paragraph_at_path(&bridge_to_engine_path(end.path.clone()))
            .map(|p| p.text.clone())
    });
    assert!(text.is_some_and(|t| t.ends_with('!')), "{what}");
}

#[test]
fn ctrl_end_reaches_a_trailing_table() {
    for (what, make) in [
        ("body", body as fn(Vec<engine::Block>) -> Engine),
        ("header", header),
    ] {
        let e = make(vec![para("lead"), table(false)]);
        assert_ctrl_end(e, 1, cell_pos(1, 1, 1, 2), what);
        /* The right-hand column is merged: its continuation is skipped. */
        let e = make(vec![para("lead"), table(true)]);
        assert_ctrl_end(e, 1, cell_pos(1, 1, 0, 2), what);
        /* A table-only story (the letterhead header). */
        let e = make(vec![table(true)]);
        assert_ctrl_end(e, 0, cell_pos(0, 1, 0, 2), what);
    }
}

/// Select All covers the trailing table: its text is in the clipboard
/// payload, and Delete leaves one empty paragraph (undo brings all back).
#[test]
fn select_all_covers_a_trailing_table() {
    for merged in [false, true] {
        let mut e = body(vec![para("lead"), table(merged)]);
        let (range, _) = apply(&mut e, Command::SelectAll);
        let last = if merged {
            cell_pos(1, 1, 0, 2)
        } else {
            cell_pos(1, 1, 1, 2)
        };
        assert_eq!(range.start, bpos_top(0, 0));
        assert_eq!(range.end, last);
        let Event::ClipboardPayload { plain, .. } =
            block_on(e.apply(Command::GetSelectionAsClipboard { include_docx: None }))
        else {
            panic!("expected a clipboard payload");
        };
        for t in ["lead", "a0", "a1"] {
            assert!(plain.contains(t), "{t} in {plain:?}");
        }
        apply(
            &mut e,
            Command::DeleteAtCaret {
                forward: true,
                by_word: false,
            },
        );
        let doc = e.undo.current();
        assert_eq!(doc.blocks.len(), 1, "merged {merged}");
        assert_eq!(doc.to_plain_text(), "");
        let _ = block_on(e.apply(Command::Undo));
        assert_eq!(e.undo.current().blocks.len(), 2);
    }
}

/// Issue #615 still holds for a selection that merely REACHES the last
/// cell (a drag, Shift+Ctrl+End): Delete clears the rows it entered.
#[test]
fn a_range_that_only_reaches_the_table_end_clears_its_rows() {
    let mut e = body(vec![para("lead"), table(false)]);
    press(&mut e, MoveDirection::DocHome, false);
    let (range, _) = press(&mut e, MoveDirection::DocEnd, true);
    assert_eq!(range.end, cell_pos(1, 1, 1, 2));
    apply(
        &mut e,
        Command::DeleteAtCaret {
            forward: true,
            by_word: false,
        },
    );
    let doc = e.undo.current();
    let engine::Block::Table(t) = &doc.blocks[0] else {
        panic!("the table stays: {:?}", doc.blocks);
    };
    assert_eq!(t.rows.len(), 2);
    assert_eq!(doc.to_plain_text().trim(), "");
}

/// Epic #555 row 18 — Shift+Down on the story's last line extends to the
/// story's END, not back to the paragraph above the table.
#[test]
fn shift_down_on_the_last_line_extends_to_the_table_end() {
    let mut e = body(vec![para("lead"), table(false)]);
    let from = cell_pos(1, 1, 1, 0);
    apply(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: from.clone(),
                end: from.clone(),
            },
            caret: from.clone(),
        },
    );
    let (range, _) = press(&mut e, MoveDirection::Down, true);
    assert_eq!((range.start, range.end), (from, cell_pos(1, 1, 1, 2)));
}
