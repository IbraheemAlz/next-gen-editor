//! Issue #1072 — Up, Down and clicks in a table that goes over pages: under
//! the copies of its heading row, through the columns of a page, along mirrored
//! margins, through a cut row and beside a merged cell.
//!
//! Every test sends real `Command`s to a laid-out document and reads the caret
//! off the replies.

use super::*;

const ROWS: u32 = 120;
const COLS: u32 = 3;

pub(super) fn apply(e: &mut Engine, cmd: Command) -> Event {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut answer = Box::pin(e.apply(cmd));
    match answer.as_mut().poll(&mut cx) {
        Poll::Ready(evt) => {
            assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
            evt
        }
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn text_cell(text: String) -> engine::TableCell {
    engine::TableCell {
        blocks: [seeded_document(&text).blocks[0].clone()]
            .into_iter()
            .collect(),
        ..Default::default()
    }
}

/// "above", a table of [`ROWS`] rows whose cells say where they are, "below".
fn doc(heading: bool) -> DocumentTree {
    let mut doc = seeded_document("above");
    let row = |r: u32| {
        let mut row = engine::TableRow {
            cells: (0..COLS).map(|c| text_cell(format!("r{r}c{c}"))).collect(),
            ..Default::default()
        };
        row.props.header = heading && r == 0;
        row
    };
    doc.blocks.push_back(engine::Block::Table(engine::Table {
        rows: (0..ROWS).map(row).collect(),
        grid: vec![1200; COLS as usize],
        ..Default::default()
    }));
    doc.blocks
        .push_back(seeded_document("below").blocks[0].clone());
    doc
}

fn table_of(doc: &mut DocumentTree) -> &mut engine::Table {
    match doc.blocks.get_mut(1) {
        Some(engine::Block::Table(t)) => t,
        other => panic!("{other:?}"),
    }
}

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

/// `(row, column)`, or `None` outside the table.
fn place(pos: &BridgeLogicalPos) -> Option<(u32, u32)> {
    match pos.path.steps.get(1) {
        Some(&BridgePathStep::Cell { row, col }) => Some((row, col)),
        _ => None,
    }
}

/// The selection a reply says, and the caret's rectangle.
pub(super) fn selected(
    evt: Event,
) -> (
    BridgeLogicalRange,
    SelectionKind,
    Vec<BridgeRect>,
    BridgeRect,
) {
    match evt {
        Event::SelectionChanged {
            range,
            selection_kind: kind,
            rects,
            caret,
            ..
        } => (range, kind, rects, caret),
        other => panic!("{other:?}"),
    }
}

pub(super) fn park(e: &mut Engine, pos: BridgeLogicalPos) -> BridgeRect {
    let range = BridgeLogicalRange {
        start: pos.clone(),
        end: pos.clone(),
    };
    selected(apply(e, Command::SetSelection { range, caret: pos })).3
}

pub(super) fn step(e: &mut Engine, direction: MoveDirection) -> BridgeLogicalPos {
    let cmd = Command::MoveCaret {
        direction,
        extend: false,
    };
    selected(apply(e, cmd)).0.end
}

/// The rows and columns `n` steps go through.
fn walk(e: &mut Engine, direction: MoveDirection, n: u32) -> Vec<Option<(u32, u32)>> {
    (0..n).map(|_| place(&step(e, direction))).collect()
}

/// From the first row to the last one, row by row in one column of cells, out
/// at the end, and the same way back.
fn goes_through(e: &mut Engine, what: &str) {
    for col in 0..COLS {
        park(e, cell(0, col, 1));
        let mut there: Vec<_> = (1..ROWS).map(|r| Some((r, col))).collect();
        there.push(None);
        assert_eq!(walk(e, MoveDirection::Down, ROWS), there, "{what}: down");
        let mut back: Vec<_> = (0..ROWS).rev().map(|r| Some((r, col))).collect();
        back.push(None);
        assert_eq!(walk(e, MoveDirection::Up, ROWS + 1), back, "{what}: up");
    }
}

/// The pages of the last layout.
fn pages<T>(e: &Engine, read: impl FnOnce(&[PageBox]) -> T) -> T {
    e.document_geometry().expect("laid out");
    let snap = e.layout_snapshot.borrow();
    read(&snap.as_ref().expect("a layout").pages)
}

/// The rows of the table each page has, `(source row, a copy)`.
fn rows_by_page(e: &Engine) -> Vec<Vec<(u32, bool)>> {
    pages(e, |pages| {
        let tables = |p: &PageBox| {
            let rows = p.blocks.iter().filter_map(LayoutBlock::as_table);
            rows.flat_map(|t| &t.rows)
                .map(|r| (r.source_row, r.repeated))
                .collect()
        };
        pages.iter().map(tables).collect()
    })
}

#[test]
fn a_heading_row_on_every_page_is_not_in_the_way() {
    for heading in [false, true] {
        let mut e = tests::test_engine_with_doc(doc(heading));
        let shown = rows_by_page(&e);
        assert!(shown.len() > 2, "{} pages", shown.len());
        let copies = shown.iter().flatten().filter(|r| r.1).count();
        assert_eq!(copies, if heading { shown.len() - 1 } else { 0 });
        goes_through(&mut e, if heading { "heading row" } else { "plain" });
    }
}

#[test]
fn shift_down_takes_the_rows_it_passes_and_delete_no_other() {
    let mut e = tests::test_engine_with_doc(doc(true));
    let last = rows_by_page(&e)[0].last().expect("a row on page 1").0;
    let first = last - 2;
    park(&mut e, cell(first, 1, 0));
    for n in 1..=6 {
        let cmd = Command::MoveCaret {
            direction: MoveDirection::Down,
            extend: true,
        };
        let kind = selected(apply(&mut e, cmd)).1;
        let SelectionKind::TableCells {
            from_row, to_row, ..
        } = kind
        else {
            panic!("{kind:?}")
        };
        assert_eq!((from_row, to_row), (first, first + n));
    }
    apply(
        &mut e,
        Command::DeleteTableSelection {
            axis: bridge::TableAxis::Rows,
        },
    );
    let mut after = e.undo.current().clone();
    let left: Vec<String> = table_of(&mut after)
        .rows
        .iter()
        .filter_map(|r| {
            r.cells[0]
                .blocks
                .first()?
                .as_paragraph()
                .map(|p| p.text.clone())
        })
        .collect();
    let kept = (0..ROWS).filter(|r| !(first..=first + 6).contains(r));
    assert_eq!(left, kept.map(|r| format!("r{r}c0")).collect::<Vec<_>>());
}

#[test]
fn a_press_on_a_copy_goes_to_the_row_below_it_on_that_page() {
    let mut e = tests::test_engine_with_doc(doc(true));
    let below = rows_by_page(&e)[1][1].0;
    /* The middle of each cell of the copy on page 2. */
    let middles: Vec<BridgePoint> = pages(&e, |pages| {
        let page = &pages[1];
        let table = page.blocks[0].as_table().expect("the table goes on");
        let row = &table.rows[0];
        assert!(row.repeated);
        let left = page.margins.left + table.origin.x + row.origin.x;
        let top = page.body_top() + table.origin.y + row.origin.y;
        let middle = |c: &TableCellBox| BridgePoint {
            x: left + c.origin.x + c.size.width / 2.0,
            y: top + row.size.height / 2.0,
        };
        row.cells.iter().map(middle).collect()
    });
    for (col, at) in middles.into_iter().enumerate() {
        let press = Command::PlaceCaretAtPoint { page: 1, at };
        let (range, _, _, caret) = selected(apply(&mut e, press));
        assert_eq!(place(&range.end), Some((below, col as u32)));
        let second = pages(&e, |p| p[0].size.height);
        assert!(caret.y > second, "the caret is on page 2: {caret:?}");
        /* The copy above it is no place for Up either. */
        let up = step(&mut e, MoveDirection::Up);
        assert_eq!(place(&up), Some((below - 1, col as u32)));
    }
}

#[test]
fn a_drag_over_a_copy_never_turns_back() {
    let mut e = tests::test_engine_with_doc(doc(true));
    let shown = rows_by_page(&e);
    let last = shown[0].last().expect("a row on page 1").0;
    park(&mut e, cell(last - 1, 0, 0));
    let (x, top) = pages(&e, |p| (p[1].margins.left + 20.0, p[1].margins.top));
    let mut end = last;
    for n in 0..30 {
        let at = BridgePoint {
            x,
            y: top + 4.0 * n as f32,
        };
        let drag = Command::ExtendSelectionToPoint { page: 1, at };
        let kind = selected(apply(&mut e, drag)).1;
        let SelectionKind::TableCells {
            from_row, to_row, ..
        } = kind
        else {
            panic!("{kind:?}")
        };
        assert_eq!(from_row, last - 1);
        assert!(to_row >= end, "row {to_row} after row {end}");
        end = to_row;
    }
    assert!(end > last + 2, "the drag went on to row {end}");
}

#[test]
fn a_selected_heading_row_is_highlighted_where_it_is_edited() {
    let mut e = tests::test_engine_with_doc(doc(true));
    let ends = BridgeLogicalRange {
        start: cell(0, 0, 0),
        end: cell(0, COLS - 1, 0),
    };
    let caret = ends.end.clone();
    let select = Command::SetSelection { range: ends, caret };
    let rects = selected(apply(&mut e, select)).2;
    assert_eq!(rects.len(), COLS as usize, "{rects:?}");
    let first = pages(&e, |p| p[0].size.height);
    assert!(rects.iter().all(|r| r.y < first), "{rects:?}");
}

/// Epic #555 row 40 — the columns of a page come one after the other and
/// before the next page, each in the same column of cells.
#[test]
fn up_and_down_take_the_columns_of_a_page_in_order() {
    for heading in [false, true] {
        let mut doc = doc(heading);
        doc.body_section.columns = engine::ColumnSpec::equal(2, 36.0);
        let mut e = tests::test_engine_with_doc(doc);
        let parts: Vec<usize> = pages(&e, |pages| {
            let tables = |p: &PageBox| p.blocks.iter().filter_map(LayoutBlock::as_table).count();
            pages.iter().map(tables).collect()
        });
        assert_eq!(parts[0], 2, "both columns of page 1: {parts:?}");
        assert!(parts[1] > 0, "and page 2: {parts:?}");
        goes_through(&mut e, "two columns");
    }
}

/// So does the text of a merged cell, whose rows go on in the next column.
#[test]
fn a_merged_cell_goes_on_in_the_next_column() {
    const LINES: u32 = 70;
    const LAST: u32 = 80;
    let mut doc = doc(false);
    doc.body_section.columns = engine::ColumnSpec::equal(2, 36.0);
    let t = table_of(&mut doc);
    for r in 2..=LAST {
        let merged = &mut t.rows.get_mut(r as usize).expect("a row").cells[0];
        merged.props.v_merge = engine::VMergeRole::Continue;
    }
    let lines: Vec<String> = (0..LINES).map(|n| format!("line {n}")).collect();
    let first = &mut t.rows.get_mut(2).expect("a row").cells[0];
    first.props.v_merge = engine::VMergeRole::Restart;
    first.blocks = text_cell(lines.join("\u{2028}")).blocks;
    let mut e = tests::test_engine_with_doc(doc);
    let cut = pages(&e, |pages| {
        let tables = pages[0].blocks.iter().filter_map(LayoutBlock::as_table);
        let first: Vec<u32> = tables.map(|t| t.rows[0].source_row).collect();
        first
    });
    assert!(cut.len() == 2 && (3..LAST).contains(&cut[1]), "{cut:?}");
    park(&mut e, cell(1, 0, 1));
    let mut there = vec![Some((2, 0)); LINES as usize];
    there.push(Some((LAST + 1, 0)));
    assert_eq!(walk(&mut e, MoveDirection::Down, LINES + 1), there);
    let mut back = vec![Some((2, 0)); LINES as usize];
    back.push(Some((1, 0)));
    assert_eq!(walk(&mut e, MoveDirection::Up, LINES + 1), back);
    /* The cells beside it go row by row. */
    park(&mut e, cell(1, 1, 1));
    let rows: Vec<_> = (2..=LAST + 1).map(|r| Some((r, 1))).collect();
    assert_eq!(walk(&mut e, MoveDirection::Down, LAST), rows);
}

/// The same columns of cells stand further left on every other page.
#[test]
fn down_keeps_its_cells_beside_mirrored_margins() {
    for heading in [false, true] {
        let mut doc = doc(heading);
        doc.settings.mirror_margins = true;
        doc.body_section.geometry.margin_left = 130.0;
        doc.body_section.geometry.margin_right = 40.0;
        let mut e = tests::test_engine_with_doc(doc);
        let left = pages(&e, |p| (p[0].margins.left, p[1].margins.left));
        assert!(left.0 > left.1 + 60.0, "more than a cell apart: {left:?}");
        goes_through(&mut e, "mirrored margins");
    }
}

/// A cell that ends above the cut is still the one under the column: Down goes
/// to the row below, not into the neighbour's rest on the next page.
#[test]
fn down_from_a_short_cell_passes_the_rest_of_its_neighbour() {
    let mut doc = doc(false);
    let lines: Vec<String> = (0..70).map(|n| format!("line {n}")).collect();
    table_of(&mut doc).rows.get_mut(3).expect("row 3").cells[1] = text_cell(lines.join("\u{2028}"));
    let mut e = tests::test_engine_with_doc(doc);
    let shown = rows_by_page(&e);
    let cut = shown.iter().filter(|p| p.iter().any(|r| r.0 == 3)).count();
    assert_eq!(cut, 2, "row 3 is on two pages: {shown:?}");
    park(&mut e, cell(2, 0, 1));
    assert_eq!(
        walk(&mut e, MoveDirection::Down, 3),
        [Some((3, 0)), Some((4, 0)), Some((5, 0))]
    );
    assert_eq!(
        walk(&mut e, MoveDirection::Up, 3),
        [Some((4, 0)), Some((3, 0)), Some((2, 0))]
    );
    /* In the tall cell itself every line is a stop, over the page end too. */
    park(&mut e, cell(3, 1, 1));
    let tall = walk(&mut e, MoveDirection::Down, 70);
    assert_eq!(tall[..69], vec![Some((3, 1)); 69]);
    assert_eq!(tall[69], Some((4, 1)));
}

/// A merged cell reaches over its rows: below it is the row behind the merge.
#[test]
fn down_from_a_merged_cell_goes_below_the_merge() {
    let mut doc = doc(false);
    for r in 2..5 {
        let row = table_of(&mut doc).rows.get_mut(r).expect("a row");
        row.cells[0].props.v_merge = match r {
            2 => engine::VMergeRole::Restart,
            _ => engine::VMergeRole::Continue,
        };
    }
    let mut e = tests::test_engine_with_doc(doc);
    park(&mut e, cell(1, 0, 1));
    assert_eq!(
        walk(&mut e, MoveDirection::Down, 3),
        [Some((2, 0)), Some((5, 0)), Some((6, 0))]
    );
    assert_eq!(
        walk(&mut e, MoveDirection::Up, 3),
        [Some((5, 0)), Some((2, 0)), Some((1, 0))]
    );
    /* The cells beside it go row by row. */
    park(&mut e, cell(1, 1, 1));
    assert_eq!(
        walk(&mut e, MoveDirection::Down, 5),
        (2..7).map(|r| Some((r, 1))).collect::<Vec<_>>()
    );
}

/// Issue #1251 — a merged cell taller than a page goes on beside rows that are
/// not its own; its text there is as good a place as any.
#[test]
fn the_rest_of_a_merged_cell_is_a_place_like_any_other() {
    /* One paragraph of many lines, and many of one line each. */
    for one in [true, false] {
        rest_of_a_merged_cell(one);
    }
}

fn rest_of_a_merged_cell(one_paragraph: bool) {
    const LINES: u32 = 70;
    const LAST: u32 = 80;
    let mut doc = doc(false);
    let t = table_of(&mut doc);
    for r in 2..=LAST {
        let merged = &mut t.rows.get_mut(r as usize).expect("a row").cells[0];
        merged.props.v_merge = engine::VMergeRole::Continue;
    }
    let lines: Vec<String> = (0..LINES).map(|n| format!("line {n}")).collect();
    let first = &mut t.rows.get_mut(2).expect("a row").cells[0];
    first.props.v_merge = engine::VMergeRole::Restart;
    first.blocks = if one_paragraph {
        text_cell(lines.join("\u{2028}")).blocks
    } else {
        let cells = lines.iter().map(|l| text_cell(l.clone()));
        cells.flat_map(|c| c.blocks).collect()
    };
    /* The start of a line. */
    let at = |line: u32| {
        if one_paragraph {
            let before = &lines[..line as usize];
            return cell(2, 0, before.iter().map(|l| l.len() as u32 + 3).sum());
        }
        let mut pos = cell(2, 0, 0);
        pos.path.steps.pop();
        pos.path.steps.push(BridgePathStep::Block { idx: line });
        pos
    };
    let mut e = tests::test_engine_with_doc(doc);
    let shown = rows_by_page(&e);
    let rest = shown.iter().position(|p| p[0].0 > 2).expect("a cut");
    assert!(shown[rest][0].0 < LAST, "the cut is in the merge");
    let page = pages(&e, |p| p[..rest].iter().map(|p| p.size.height).sum::<f32>());
    /* A caret, and the steps from it. */
    assert!(park(&mut e, at(20)).y < page);
    let caret = park(&mut e, at(60));
    assert!(caret.y > page, "{caret:?}");
    assert_eq!(step(&mut e, MoveDirection::Down), at(61));
    assert_eq!(step(&mut e, MoveDirection::Up), at(60));
    park(&mut e, at(LINES - 1));
    let below = walk(&mut e, MoveDirection::Down, 1);
    assert_eq!(below, [Some((LAST + 1, 0))], "below the merge");
    assert_eq!(step(&mut e, MoveDirection::Up), at(LINES - 1));
    /* A selection in the rest, and one over the page's end. */
    for (from, rows, first_y) in [(60, 5, page), (30, 35, 0.0)] {
        let range = BridgeLogicalRange {
            start: at(from),
            end: at(from + rows),
        };
        let caret = range.end.clone();
        let rects = selected(apply(&mut e, Command::SetSelection { range, caret })).2;
        assert_eq!(rects.len(), rows as usize, "{rects:?}");
        assert!(rects.iter().all(|r| r.y > first_y), "{rects:?}");
        assert!(rects.last().expect("some").y > page, "{rects:?}");
    }
}

/// A match is marked wherever a reader sees the word, on the copies too.
#[test]
fn find_marks_the_heading_row_on_every_page() {
    let mut e = tests::test_engine_with_doc(doc(true));
    let shown = rows_by_page(&e).len() as u32;
    let find = Command::GetFindHighlights {
        query: bridge::FindQuery {
            text: "r0c1".into(),
            ..Default::default()
        },
        first_page: 0,
        last_page: shown,
    };
    let Event::FindHighlights { pages, .. } = apply(&mut e, find) else {
        panic!("no highlights")
    };
    let marked: Vec<_> = pages.iter().map(|p| (p.page, p.rects.len())).collect();
    assert_eq!(marked, (0..shown).map(|k| (k, 1)).collect::<Vec<_>>());
}
