//! Issue #618 — Delete, Backspace and a replace over a cell rectangle with
//! review mode on mark the text of exactly the selected cells deleted. They
//! used to go through the document-order range between the rectangle's
//! corners, which for corners in two rows marked both rows deleted whole
//! (issue #365), the cells beside the rectangle included. Accepted, each of
//! them now ends like the same key with review mode off.
//!
//! The real-UI twin is `ts/e2e/tracked-cell-rectangle.spec.ts`.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use engine::RevisionKind;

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
        grid: vec![2000; 3],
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

/// `intro`, the 3x3 table `rows`, `outro`; review mode on.
fn engine_over(rows: Vec<Vec<engine::TableCell>>) -> Engine {
    let doc = DocumentTree::from_blocks([para("intro"), table(rows), para("outro")]);
    let mut e = engine_with(doc);
    toggle(&mut e, true);
    e
}

fn letters() -> Vec<Vec<engine::TableCell>> {
    ["abc", "def", "ghi"]
        .iter()
        .map(|row| {
            row.chars()
                .map(|c| cell(vec![para(&c.to_string())]))
                .collect()
        })
        .collect()
}

fn ok(e: &mut Engine, cmd: Command) {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

fn toggle(e: &mut Engine, enabled: bool) {
    ok(e, Command::ToggleTrackChanges { enabled });
}

fn at(row: u32, col: u32, block: u32, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 1 },
                BridgePathStep::Cell { row, col },
                BridgePathStep::Block { idx: block },
            ],
        },
        offset,
    }
}

/// Drag from the end of the text of one cell to the end of another's.
fn drag(e: &mut Engine, from: BridgeLogicalPos, to: BridgeLogicalPos) {
    ok(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: from,
                end: to.clone(),
            },
            caret: to,
        },
    );
    let kind = e.selection.as_ref().map(|s| &s.kind);
    assert!(
        matches!(kind, Some(SelectionKind::TableCells { .. })),
        "a cell rectangle"
    );
}

fn key(e: &mut Engine, forward: bool) {
    ok(
        e,
        Command::DeleteAtCaret {
            forward,
            by_word: false,
        },
    );
}

/// The table, one string per row: cells joined with `|`, a cell's
/// paragraphs with `/`, every byte some change marks deleted as `-x-`.
fn rows(e: &Engine) -> Vec<String> {
    let doc = e.undo.current();
    let t = doc.blocks[1].as_table().expect("the table");
    let shown = |p: &engine::Paragraph| {
        let mut out = String::new();
        for (i, c) in p.text.char_indices() {
            let i = i as u32;
            let of = |k: RevisionKind| {
                p.revisions
                    .iter()
                    .any(|r| r.kind == k && r.start <= i && i < r.end)
            };
            match (of(RevisionKind::Delete), of(RevisionKind::Insert)) {
                (true, _) => out.extend(['-', c, '-']),
                (_, true) => out.extend(['+', c, '+']),
                _ => out.push(c),
            }
        }
        if p.mark_revisions
            .iter()
            .any(|r| r.kind == RevisionKind::Delete)
        {
            out.push('¶');
        }
        out
    };
    t.rows
        .iter()
        .map(|r| {
            assert!(r.props.revisions.is_empty(), "no row is marked");
            let cells: Vec<String> = r
                .cells
                .iter()
                .map(|c| {
                    let paras: Vec<String> = c
                        .blocks
                        .iter()
                        .map(|b| b.as_paragraph().map_or("[table]".to_string(), shown))
                        .collect();
                    paras.join("/")
                })
                .collect();
            cells.join("|")
        })
        .collect()
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    e.selection.clone().expect("a selection").caret
}

#[test]
fn a_rectangle_marks_the_text_of_its_own_cells_only() {
    for forward in [true, false] {
        let mut e = engine_over(letters());
        let depth = e.undo.depth();
        drag(&mut e, at(0, 1, 0, 0), at(1, 2, 0, 1));
        key(&mut e, forward);
        assert_eq!(rows(&e), ["a|-b-|-c-", "d|-e-|-f-", "g|h|i"]);
        assert_eq!(e.undo.depth(), depth + 1, "one undo step");
        assert_eq!(
            caret(&e),
            at(0, 1, 0, 0),
            "where the plain Delete leaves it"
        );
        /* Accepted, it is the untracked Delete. */
        ok(&mut e, Command::AcceptAllRevisions);
        assert_eq!(rows(&e), ["a||", "d||", "g|h|i"]);
        let mut plain = engine_over(letters());
        toggle(&mut plain, false);
        drag(&mut plain, at(0, 1, 0, 0), at(1, 2, 0, 1));
        key(&mut plain, forward);
        assert_eq!(rows(&plain), rows(&e));
        ok(&mut e, Command::Undo);
        ok(&mut e, Command::RejectAllRevisions);
        assert_eq!(rows(&e), ["a|b|c", "d|e|f", "g|h|i"]);
    }
}

/// The corners are the drag's, not the document order's: dragged from the
/// top right to the bottom left the rectangle is the same.
#[test]
fn a_rectangle_dragged_the_other_way_is_the_same_rectangle() {
    let mut e = engine_over(letters());
    drag(&mut e, at(0, 1, 0, 1), at(2, 0, 0, 1));
    key(&mut e, true);
    assert_eq!(rows(&e), ["-a-|-b-|c", "-d-|-e-|f", "-g-|-h-|i"]);
}

/// Whole rows selected as cells keep their rows, as the plain key does.
#[test]
fn whole_rows_keep_their_rows() {
    for forward in [true, false] {
        let mut e = engine_over(letters());
        drag(&mut e, at(0, 0, 0, 0), at(1, 2, 0, 1));
        key(&mut e, forward);
        assert_eq!(rows(&e), ["-a-|-b-|-c-", "-d-|-e-|-f-", "g|h|i"]);
        ok(&mut e, Command::AcceptAllRevisions);
        assert_eq!(rows(&e), ["||", "||", "g|h|i"]);
    }
}

/// Every replace of a rectangle puts its text in the first cell of the
/// RECTANGLE (the document-order first position can be another one).
#[test]
fn a_replace_lands_in_the_rectangles_first_cell() {
    let mut e = engine_over(letters());
    drag(&mut e, at(0, 1, 0, 1), at(1, 0, 0, 1));
    ok(
        &mut e,
        Command::InsertText {
            at: None,
            text: "Z".into(),
        },
    );
    assert_eq!(rows(&e), ["+Z+-a-|-b-|c", "-d-|-e-|f", "g|h|i"]);
    assert_eq!(caret(&e), at(0, 0, 0, 1));

    let mut e = engine_over(letters());
    drag(&mut e, at(0, 1, 0, 1), at(1, 0, 0, 1));
    ok(
        &mut e,
        Command::PastePlain {
            text: "x\ny".into(),
        },
    );
    assert_eq!(rows(&e)[0], "+x+/+y+-a-|-b-|c");

    let mut e = engine_over(letters());
    drag(&mut e, at(0, 1, 0, 1), at(1, 0, 0, 1));
    ok(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(rows(&e)[0], "/-a-|-b-|c");
}

/// The reviewer's own pending text goes outright; a cell of several
/// paragraphs loses their marks but its last.
#[test]
fn own_text_goes_and_paragraphs_merge() {
    let mut cells = letters();
    cells[0][1] = cell(vec![para("one"), para("two")]);
    let mut e = engine_over(cells);
    let c = at(0, 2, 0, 1);
    ok(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: c.clone(),
                end: c.clone(),
            },
            caret: c,
        },
    );
    ok(
        &mut e,
        Command::InsertText {
            at: None,
            text: "own".into(),
        },
    );
    assert_eq!(rows(&e)[0], "a|one/two|c+o++w++n+");
    drag(&mut e, at(0, 1, 0, 0), at(1, 2, 0, 1));
    key(&mut e, true);
    assert_eq!(
        rows(&e),
        ["a|-o--n--e-¶/-t--w--o-|-c-", "d|-e-|-f-", "g|h|i"]
    );
    ok(&mut e, Command::AcceptAllRevisions);
    assert_eq!(rows(&e), ["a||", "d||", "g|h|i"]);
}

/// A merged cell is one cell of the rectangle: the columns are the grid's.
#[test]
fn a_merged_cell_counts_as_one() {
    let mut cells = letters();
    cells[0].remove(1);
    cells[0][0].props.grid_span = 2;
    let mut e = engine_over(cells);
    /* Row 0 is `a` (columns 0-1) and `c`; the rectangle is column 2. */
    drag(&mut e, at(0, 1, 0, 0), at(1, 2, 0, 1));
    key(&mut e, true);
    assert_eq!(rows(&e), ["a|-c-", "d|e|-f-", "g|h|i"]);
}

/// A Tab-selected cell whose only content is a nested table: the selection
/// reads as the nested table's rectangle, but it is that CELL's content,
/// and the nested table goes with it.
#[test]
fn a_cell_holding_only_a_nested_table_loses_it() {
    let nested = || {
        engine::Block::Table(engine::Table {
            grid: vec![1000; 2],
            rows: vec![engine::TableRow {
                cells: vec![cell(vec![para("n1")]), cell(vec![para("n2")])],
                ..Default::default()
            }]
            .into(),
            dirty: true,
            ..Default::default()
        })
    };
    let mut cells = letters();
    cells[0][1] = cell(vec![nested()]);
    let mut e = engine_over(cells);
    let c = at(0, 0, 0, 0);
    ok(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: c.clone(),
                end: c.clone(),
            },
            caret: c,
        },
    );
    ok(
        &mut e,
        Command::MoveCaret {
            direction: MoveDirection::NextCell,
            extend: false,
        },
    );
    key(&mut e, true);
    ok(&mut e, Command::AcceptAllRevisions);
    assert_eq!(rows(&e), ["a||c", "d|e|f", "g|h|i"]);
}

/// The rectangle of a table in a header, through the story's own path.
#[test]
fn a_rectangle_in_a_header_marks_its_cells() {
    let (mut e, rid) = super::story_tab_tests::header_table_engine();
    let home = caret(&e);
    let mut other = home.clone();
    other.path.steps[1] = BridgePathStep::Cell { row: 0, col: 1 };
    for (pos, text) in [(&home, "left"), (&other, "right")] {
        let (start, end) = (pos.clone(), pos.clone());
        let caret = pos.clone();
        let range = BridgeLogicalRange { start, end };
        ok(&mut e, Command::SetSelection { range, caret });
        let text = text.to_string();
        ok(&mut e, Command::InsertText { at: None, text });
    }
    toggle(&mut e, true);
    let header = engine::StoryRef::of(engine::StoryRoot::Header(rid.clone()));
    let marked = |e: &Engine| -> Vec<(bool, RevisionKind)> {
        let doc = e.undo.current();
        let entries = doc.revision_entries();
        assert!(entries.iter().all(|r| r.at.story == header));
        entries
            .iter()
            .map(|r| {
                let row = matches!(r.at.slot, engine::RevisionSlot::Row { .. });
                (row, r.revision.kind)
            })
            .collect()
    };
    drag(&mut e, home.clone(), other.clone());
    key(&mut e, true);
    assert_eq!(marked(&e), vec![(false, RevisionKind::Delete); 2]);
    ok(&mut e, Command::Undo);

    /* These are ALL its cells: Backspace is the table's (#757), recorded
    there as in the body - the row, then its cells' text. */
    drag(&mut e, home, other);
    key(&mut e, false);
    assert_eq!(
        marked(&e),
        vec![
            (true, RevisionKind::Delete),
            (false, RevisionKind::Delete),
            (false, RevisionKind::Delete)
        ]
    );
    ok(&mut e, Command::AcceptAllRevisions);
    let left = &e.undo.current().headers[&rid];
    assert!(left.iter().all(|b| b.as_paragraph().is_some()), "no table");
}
