//! Issue #757 (oracle row C9) — with EVERY cell of a table selected (a live
//! `TABLE_CELLS` rectangle over the whole table, at any depth), Backspace
//! deletes the TABLE and Delete clears its cells. A whole row, or any
//! smaller rectangle, is cleared by both (row C8: Google Docs does what we
//! do — the owner keeps it). Cut is the copy, then the Backspace the shell
//! sends, so it removes the table; typing over the selection clears it and
//! fills the first cell. In review mode every row is marked deleted (the
//! #365 path). Tree-level rules: `engine::whole_table_delete_tests`; the
//! real-UI twin is `ts/e2e/table-whole-delete.spec.ts`.

use super::story_tab_tests::{apply, engine_with, header_rid};
use super::*;
use bridge::HeaderFooterArea;

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn para(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.to_string(),
        ..Default::default()
    })
}

fn cell(blocks: Vec<engine::Block>) -> engine::TableCell {
    engine::TableCell {
        blocks,
        ..Default::default()
    }
}

fn table(rows: Vec<Vec<engine::TableCell>>) -> engine::Block {
    engine::Block::Table(engine::Table {
        grid: vec![
            2000;
            rows[0]
                .iter()
                .map(|c| c.props.grid_span.max(1) as usize)
                .sum()
        ],
        rows: rows
            .into_iter()
            .map(|cells| engine::TableRow {
                cells,
                ..Default::default()
            })
            .collect(),
        dirty: true,
        ..Default::default()
    })
}

fn grid(texts: &[&[&str]]) -> engine::Block {
    table(
        texts
            .iter()
            .map(|row| row.iter().map(|t| cell(vec![para(t)])).collect())
            .collect(),
    )
}

fn three_by_three() -> engine::Block {
    grid(&[
        &["a1", "a2", "a3"],
        &["b1", "b2", "b3"],
        &["c1", "c2", "c3"],
    ])
}

fn doc_of(blocks: Vec<engine::Block>) -> DocumentTree {
    let mut d = DocumentTree::new();
    d.blocks.clear();
    for b in blocks {
        d.blocks.push_back(b);
    }
    d
}

fn b(idx: u32) -> BridgePathStep {
    BridgePathStep::Block { idx }
}

fn c(row: u32, col: u32) -> BridgePathStep {
    BridgePathStep::Cell { row, col }
}

fn pos(steps: &[BridgePathStep], offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: steps.to_vec(),
        },
        offset,
    }
}

/// Select from `anchor` to `caret` (two cells of one table).
fn select(e: &mut Engine, anchor: BridgeLogicalPos, caret: BridgeLogicalPos) {
    ok(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: anchor,
                end: caret.clone(),
            },
            caret,
        },
    );
    assert!(
        matches!(
            e.selection.as_ref().map(|s| &s.kind),
            Some(SelectionKind::TableCells { .. })
        ),
        "a cell rectangle"
    );
}

fn press(e: &mut Engine, forward: bool) {
    ok(
        e,
        Command::DeleteAtCaret {
            forward,
            by_word: false,
        },
    );
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    let s = e.selection.clone().expect("a selection");
    assert_eq!(s.anchor, s.caret, "a collapsed caret");
    s.caret
}

fn shape(blocks: &[engine::Block]) -> String {
    blocks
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
                        .map(|cl| shape(&cl.blocks))
                        .collect::<Vec<_>>()
                        .join(" | "))
                    .collect::<Vec<_>>()
                    .join(" / ")
            ),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn body(e: &Engine) -> String {
    let blocks: Vec<engine::Block> = e.undo.current().blocks.iter().cloned().collect();
    shape(&blocks)
}

/// `Before`, the oracle's 3 x 3 table, `After`.
fn oracle() -> Engine {
    engine_with(doc_of(vec![
        para("Before"),
        three_by_three(),
        para("After"),
    ]))
}

const ORIGINAL: &str =
    r#""Before", ["a1" | "a2" | "a3" / "b1" | "b2" | "b3" / "c1" | "c2" | "c3"], "After""#;

fn at(row: u32, col: u32, offset: u32) -> BridgeLogicalPos {
    pos(&[b(1), c(row, col), b(0)], offset)
}

#[test]
fn backspace_deletes_the_table_and_delete_clears_it() {
    /* Whichever corner the drag starts from. */
    for (from, to) in [
        (at(0, 0, 0), at(2, 2, 2)),
        (at(2, 2, 1), at(0, 0, 1)),
        (at(0, 2, 0), at(2, 0, 0)),
    ] {
        let mut e = oracle();
        select(&mut e, from.clone(), to.clone());
        press(&mut e, false);
        assert_eq!(body(&e), r#""Before", "After""#, "{from:?}..{to:?}");
        assert_eq!(caret(&e), bpos_top(1, 0), "at the start of `After`");
        /* One undo step brings the table and its selection back. */
        ok(&mut e, Command::Undo);
        assert_eq!(body(&e), ORIGINAL);
        let sel = e.selection.clone().expect("a selection");
        assert_eq!((sel.anchor, sel.caret), (from.clone(), to.clone()));
        ok(&mut e, Command::Redo);
        assert_eq!(body(&e), r#""Before", "After""#);

        let mut e = oracle();
        select(&mut e, from, to);
        press(&mut e, true);
        assert_eq!(
            body(&e),
            r#""Before", ["" | "" | "" / "" | "" | "" / "" | "" | ""], "After""#
        );
        assert_eq!(caret(&e), at(0, 0, 0));
    }
}

/// Anything less than every cell is cleared by both keys (row C8 and the
/// partial rectangles).
#[test]
fn a_smaller_rectangle_is_cleared_by_both_keys() {
    for forward in [false, true] {
        for (to, cleared) in [
            (
                at(0, 2, 2),
                r#"["" | "" | "" / "b1" | "b2" | "b3" / "c1" | "c2" | "c3"]"#,
            ),
            (
                at(1, 2, 2),
                r#"["" | "" | "" / "" | "" | "" / "c1" | "c2" | "c3"]"#,
            ),
            (
                at(2, 1, 2),
                r#"["" | "" | "a3" / "" | "" | "b3" / "" | "" | "c3"]"#,
            ),
        ] {
            let mut e = oracle();
            select(&mut e, at(0, 0, 0), to);
            press(&mut e, forward);
            assert_eq!(
                body(&e),
                format!(r#""Before", {cleared}, "After""#),
                "forward={forward}"
            );
        }
    }
}

/// Typing, a paste and Enter replace what the cells hold: the table stays.
#[test]
fn a_replacement_keeps_the_table() {
    for cmd in [
        Command::InsertText {
            at: None,
            text: "Z".into(),
        },
        Command::PastePlain { text: "Z".into() },
    ] {
        let mut e = oracle();
        select(&mut e, at(0, 0, 0), at(2, 2, 2));
        ok(&mut e, cmd);
        assert_eq!(
            body(&e),
            r#""Before", ["Z" | "" | "" / "" | "" | "" / "" | "" | ""], "After""#
        );
    }
}

/// Cut = the copy, then the Backspace the shell sends (#650): the clipboard
/// holds the cells' text, the document no longer holds the table.
#[test]
fn cut_removes_the_table() {
    let mut e = oracle();
    select(&mut e, at(0, 0, 0), at(2, 2, 2));
    match ok(
        &mut e,
        Command::GetSelectionAsClipboard {
            include_docx: Some(false),
        },
    ) {
        /* (The rich flavours of a cell rectangle: #617.) */
        Event::ClipboardPayload { plain, .. } => {
            assert_eq!(plain, "a1\ta2\ta3\nb1\tb2\tb3\nc1\tc2\tc3");
        }
        other => panic!("{other:?}"),
    }
    press(&mut e, false);
    assert_eq!(body(&e), r#""Before", "After""#);
}

#[test]
fn a_table_with_nothing_beside_it_leaves_an_empty_paragraph() {
    let mut e = engine_with(doc_of(vec![three_by_three()]));
    select(
        &mut e,
        pos(&[b(0), c(0, 0), b(0)], 0),
        pos(&[b(0), c(2, 2), b(0)], 2),
    );
    press(&mut e, false);
    assert_eq!(body(&e), r#""""#);
    assert_eq!(caret(&e), bpos_top(0, 0));
}

/// Merged cells: the rectangle is in grid columns.
#[test]
fn a_table_with_merged_cells_goes_too() {
    let mut wide = cell(vec![para("wide")]);
    wide.props.grid_span = 2;
    let mut tall = cell(vec![para("tall")]);
    tall.props.v_merge = engine::VMergeRole::Restart;
    let mut below = cell(vec![para("")]);
    below.props.v_merge = engine::VMergeRole::Continue;
    /* tall | wide wide
    ^    | x    | y */
    let t = table(vec![
        vec![tall, wide],
        vec![below, cell(vec![para("x")]), cell(vec![para("y")])],
    ]);
    for tracking in [false, true] {
        let mut e = engine_with(doc_of(vec![para("Before"), t.clone(), para("After")]));
        ok(&mut e, Command::ToggleTrackChanges { enabled: tracking });
        /* Both corners in row 0; the merge pulls row 1 in. */
        select(&mut e, at(0, 0, 0), at(0, 1, 4));
        press(&mut e, false);
        let accepted = e.undo.current().resolve_all_revisions(true);
        let blocks: Vec<engine::Block> = accepted.blocks.iter().cloned().collect();
        assert_eq!(
            shape(&blocks),
            r#""Before", "After""#,
            "tracking={tracking}"
        );
    }
}

/// A table nested in a cell leaves that cell; the outer table stays.
#[test]
fn a_nested_table_leaves_its_cell() {
    let mut e = engine_with(doc_of(vec![
        para("Before"),
        table(vec![vec![
            cell(vec![
                para("x"),
                grid(&[&["n1", "n2"], &["n3", "n4"]]),
                para("y"),
            ]),
            cell(vec![para("B")]),
        ]]),
        para("After"),
    ]));
    let n = |r, col, o| pos(&[b(1), c(0, 0), b(1), c(r, col), b(0)], o);
    select(&mut e, n(0, 0, 0), n(1, 1, 2));
    press(&mut e, true);
    assert_eq!(
        body(&e),
        r#""Before", ["x", ["" | "" / "" | ""], "y" | "B"], "After""#
    );
    ok(&mut e, Command::Undo);
    press(&mut e, false);
    assert_eq!(body(&e), r#""Before", ["x", "y" | "B"], "After""#);
    assert_eq!(caret(&e), pos(&[b(1), c(0, 0), b(1)], 0));
}

/// A header's table: the same rule over the story tree.
#[test]
fn a_header_table_goes_too() {
    let mut e = engine_with(DocumentTree::from_text("body text"));
    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    let rid = header_rid(&e);
    let doc = e.undo.current().with_updated_header_part(
        &rid,
        vec![
            para("Head"),
            grid(&[&["h1", "h2"], &["h3", "h4"]]),
            para("tail"),
        ],
    );
    e.undo = UndoStack::new(doc, 100);
    let header = |e: &Engine| shape(&e.undo.current().headers[&rid]);
    select(&mut e, at(0, 0, 0), at(1, 1, 2));
    press(&mut e, true);
    assert_eq!(header(&e), r#""Head", ["" | "" / "" | ""], "tail""#);
    ok(&mut e, Command::Undo);
    select(&mut e, at(0, 0, 0), at(1, 1, 2));
    press(&mut e, false);
    assert_eq!(header(&e), r#""Head", "tail""#);
    assert_eq!(caret(&e), bpos_top(1, 0));
    assert!(e.story_active());
    assert_eq!(body(&e), r#""body text""#);
}

/// Review mode: every row marked deleted, one-row tables included;
/// accepting removes the table, rejecting keeps it.
#[test]
fn review_mode_marks_every_row_deleted() {
    for t in [three_by_three(), grid(&[&["a1", "a2"]])] {
        let engine::Block::Table(tb) = &t else {
            unreachable!()
        };
        let (last_row, last_col) = (tb.rows.len() as u32 - 1, tb.grid.len() as u32 - 1);
        let mut e = engine_with(doc_of(vec![para("Before"), t.clone(), para("After")]));
        let before = body(&e);
        ok(&mut e, Command::ToggleTrackChanges { enabled: true });
        select(&mut e, at(0, 0, 0), at(last_row, last_col, 2));
        press(&mut e, false);
        assert_eq!(body(&e), before, "nothing removed yet");
        let doc = e.undo.current().clone();
        let engine::Block::Table(marked) = &doc.blocks[1] else {
            panic!("the table stays");
        };
        assert!(
            marked.rows.iter().all(|r| r
                .props
                .revisions
                .iter()
                .any(|x| x.kind == engine::RevisionKind::Delete)),
            "every row is marked"
        );
        assert_eq!(caret(&e), at(last_row, last_col, 2), "the end of it");
        let resolved = |accept: bool| {
            let blocks: Vec<engine::Block> = doc
                .resolve_all_revisions(accept)
                .blocks
                .iter()
                .cloned()
                .collect();
            shape(&blocks)
        };
        assert_eq!(resolved(true), r#""Before", "After""#);
        assert_eq!(resolved(false), before);
    }
}

/// The table inserted in review mode was never in the original: Backspace
/// over it removes it at once.
#[test]
fn the_reviewers_own_table_goes_outright() {
    let mut e = engine_with(doc_of(vec![para("Before"), para("After")]));
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    ok(
        &mut e,
        Command::InsertTable {
            at: BridgeBlockPath::top(1),
            rows: 2,
            cols: 2,
        },
    );
    select(&mut e, at(0, 0, 0), at(1, 1, 0));
    press(&mut e, false);
    assert_eq!(body(&e), r#""Before", "After""#);
    assert_eq!(caret(&e), bpos_top(1, 0));
}

/// `fuzz-native` — every shape above keeps the `rpc_command` invariants
/// through the edit, undo and redo.
#[cfg(feature = "fuzz-native")]
#[test]
fn whole_table_deletes_keep_the_fuzz_invariants() {
    let nested = table(vec![vec![
        cell(vec![grid(&[&["n1", "n2"], &["n3", "n4"]])]),
        cell(vec![para("B")]),
    ]]);
    let n = |r, col| pos(&[b(0), c(0, 0), b(0), c(r, col), b(0)], 0);
    let o = |r, col| pos(&[b(0), c(r, col), b(0)], 0);
    let cases = [
        (vec![three_by_three()], o(0, 0), o(2, 2)),
        (vec![three_by_three(), three_by_three()], o(0, 0), o(2, 2)),
        (vec![nested.clone(), para("x")], n(0, 0), n(1, 1)),
        (vec![nested, para("x")], n(0, 0), o(0, 1)),
    ];
    for tracking in [false, true] {
        for (blocks, start, end) in &cases {
            let mut e = Engine::new_headless(doc_of(blocks.clone()));
            let _ = e.apply_sync(Command::ToggleTrackChanges { enabled: tracking });
            for cmd in [
                Command::SetSelection {
                    range: BridgeLogicalRange {
                        start: start.clone(),
                        end: end.clone(),
                    },
                    caret: end.clone(),
                },
                Command::DeleteAtCaret {
                    forward: false,
                    by_word: false,
                },
                Command::Undo,
                Command::Redo,
            ] {
                let reply = e.apply_sync(cmd.clone());
                assert!(!matches!(reply, Event::Error { .. }), "{cmd:?}: {reply:?}");
                e.check_invariants_for_fuzzing()
                    .unwrap_or_else(|err| panic!("{cmd:?} (tracking {tracking}): {err}"));
            }
        }
    }
}
