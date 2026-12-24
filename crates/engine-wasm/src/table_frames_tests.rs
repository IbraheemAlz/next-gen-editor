//! Issue #1175 — what the pointer learns of the tables of a page, and the
//! line of one that it drags.

use crate::page_decor_tests::decor_engine;
use crate::table_commands_tests::{engine, in_cell, path, run, select, table};
use crate::*;
use bridge::{TableAxis, TableFrame, TableLine};
use format_docx::test_fixtures::*;

const FIXED: &str = "<w:tblLayout w:type=\"fixed\"/>";

fn open(body: &str) -> Engine {
    decor_engine(&table_look_docx(body, "", 15))
}

fn row(texts: [&str; 2]) -> String {
    look_row("", &texts.map(|t| look_cell("", t)))
}

fn frames(e: &mut Engine, page: u32) -> Vec<TableFrame> {
    match run(e, Command::GetTableFrames { page }) {
        Event::TableFrames { page: p, tables } if p == page => tables,
        other => panic!("{other:?}"),
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.11
}

/// The widths of the columns of the document's first table, in twips.
fn widths(e: &Engine) -> Vec<i32> {
    let doc = e.undo.current();
    e.measure_table(doc, &EngineBlockPath::top(0)).unwrap().1
}

fn heights(e: &Engine) -> Vec<i32> {
    let doc = e.undo.current();
    e.measure_table(doc, &EngineBlockPath::top(0)).unwrap().0
}

fn drag(e: &mut Engine, line: TableLine, by: i32) {
    run(
        e,
        Command::MoveTableLine {
            table_path: path(),
            line,
            by,
            measured: Vec::new(),
        },
    );
}

fn behind(col: u32) -> TableLine {
    TableLine::BehindColumn { col }
}

fn under(row: u32) -> TableLine {
    TableLine::UnderRow { row }
}

/// Each width is `now` within the rounding of a twip.
#[track_caller]
fn assert_widths(e: &Engine, now: &[i32]) {
    let laid = widths(e);
    let same = laid.len() == now.len() && laid.iter().zip(now).all(|(a, b)| (a - b).abs() <= 1);
    assert!(same, "{laid:?} instead of {now:?}");
}

#[test]
fn a_page_says_where_the_lines_of_its_tables_are() {
    let body = look_table(FIXED, &[2000, 3000], &[row(["a", "b"]), row(["c", "d"])]);
    let mut e = open(&body);
    let [t] = &frames(&mut e, 0)[..] else {
        panic!("one table")
    };
    assert_eq!(t.table_path, path());
    assert!(!t.rtl && close(t.right - t.left, 250.0));
    assert_eq!(t.rows.len(), 2);
    for (r, row) in t.rows.iter().enumerate() {
        assert_eq!(row.row as usize, r);
        assert!(!row.repeated && !row.cut);
        let [a, b] = &row.cells[..] else {
            panic!("two cells")
        };
        assert_eq!((a.from, a.to, b.from, b.to), (0, 0, 1, 1));
        assert!(close(a.left, t.left) && close(b.right, t.right));
        assert!(close(a.right - a.left, 100.0) && close(a.right, b.left));
        assert!(!a.joined && !b.joined);
    }
    assert!(close(t.rows[0].bottom, t.rows[1].top));
    assert!(t.rows[0].top > 0.0 && t.rows[0].bottom > t.rows[0].top);

    /* Twice as large, everything is twice as far. */
    run(&mut e, Command::SetZoom { scale: 2.0 });
    let large = &frames(&mut e, 0)[0];
    assert!((large.left - 2.0 * t.left).abs() < 0.6);
    assert!((large.rows[1].bottom - 2.0 * t.rows[1].bottom).abs() < 0.6);
    assert!(frames(&mut e, 7).is_empty());
}

#[test]
fn a_right_to_left_table_begins_on_the_right() {
    let pr = format!("<w:bidiVisual/>{FIXED}");
    let mut e = open(&look_table(&pr, &[2000, 3000], &[row(["a", "b"])]));
    let t = &frames(&mut e, 0)[0];
    assert!(t.rtl);
    let cells = &t.rows[0].cells;
    assert_eq!((cells[0].from, cells[1].from), (0, 1));
    assert!(close(cells[0].right, t.right) && close(cells[1].left, t.left));
    assert!(close(cells[0].right - cells[0].left, 100.0));
}

#[test]
fn merged_cells_have_no_line_between_them() {
    let cell = |pr: &str| look_cell(pr, "x");
    let rows = [
        look_row(
            "",
            &[cell("<w:vMerge w:val=\"restart\"/>"), cell(""), cell("")],
        ),
        look_row(
            "",
            &[cell("<w:vMerge/>"), cell("<w:gridSpan w:val=\"2\"/>")],
        ),
        look_row("", &[cell(""), cell(""), cell("")]),
    ];
    let mut e = open(&look_table(FIXED, &[2000, 2000, 2000], &rows));
    let t = &frames(&mut e, 0)[0];
    let joined: Vec<Vec<bool>> = t
        .rows
        .iter()
        .map(|r| r.cells.iter().map(|c| c.joined).collect())
        .collect();
    assert_eq!(
        joined,
        [
            vec![true, false, false],
            vec![false, false],
            vec![false, false, false]
        ]
    );
    let wide = &t.rows[1].cells[1];
    assert_eq!((wide.from, wide.to), (1, 2));
    assert!(close(wide.right - wide.left, 200.0));
}

#[test]
fn a_table_in_a_cell_comes_behind_the_one_it_stands_in() {
    let inner = look_table(FIXED, &[1000, 1000], &[row(["i", "j"])]);
    let host = format!("<w:tc><w:tcPr/>{}{inner}</w:tc>", look_para("above"));
    let rows = [look_row("", &[look_cell("", "a"), host])];
    let mut e = open(&look_table(FIXED, &[2000, 4000], &rows));
    let all = frames(&mut e, 0);
    let [outer, inner] = &all[..] else {
        panic!("{all:?}")
    };
    let steps = &inner.table_path.steps;
    assert_eq!(steps[1], BridgePathStep::Cell { row: 0, col: 1 });
    assert_eq!(steps[2], BridgePathStep::Block { idx: 1 });
    /* In the mode this file names, its text stands where the text does. */
    assert!(close(inner.left, outer.rows[0].cells[1].left));
    assert!(inner.rows[0].top > outer.rows[0].top);
    assert!(inner.rows[0].bottom <= outer.rows[0].bottom);
    /* Its line moves its columns, the host stays. */
    let before = widths(&e);
    run(
        &mut e,
        Command::MoveTableLine {
            table_path: inner.table_path.clone(),
            line: behind(0),
            by: 300,
            measured: Vec::new(),
        },
    );
    let after = &frames(&mut e, 0)[1];
    let cell = &after.rows[0].cells[0];
    assert!(close(cell.right - cell.left, 65.0), "{cell:?}");
    assert_eq!(widths(&e), before);
}

#[test]
fn a_page_break_shows_the_heading_again_and_cuts_a_row() {
    let tall: String = (0..70).map(|i| look_para(&format!("l{i}"))).collect();
    let rows = [
        look_row(
            "<w:tblHeader/>",
            &[look_cell("", "head"), look_cell("", "x")],
        ),
        look_row(
            "",
            &[format!("<w:tc><w:tcPr/>{tall}</w:tc>"), look_cell("", "b")],
        ),
        row(["c", "d"]),
    ];
    let mut e = open(&look_table(FIXED, &[2000, 3000], &rows));
    let first = &frames(&mut e, 0)[0];
    let said = |t: &TableFrame| -> Vec<(u32, bool, bool)> {
        let rows = t.rows.iter();
        rows.map(|r| (r.row, r.repeated, r.cut)).collect()
    };
    assert_eq!(said(first), [(0, false, false), (1, false, true)]);
    /* The row ends with its last part. */
    let second = &frames(&mut e, 1)[0];
    assert_eq!(
        said(second),
        [(0, true, false), (1, false, false), (2, false, false)]
    );
    assert_eq!(second.table_path, first.table_path);
}

/// A row of `lines` lines beside a cell of one.
fn tall_row(tr_pr: &str, lines: usize) -> String {
    let text: String = (0..lines).map(|i| look_para(&format!("l{i}"))).collect();
    let tall = format!("<w:tc><w:tcPr/>{text}</w:tc>");
    look_row(tr_pr, &[tall, look_cell("", "b")])
}

/// Issue #1357 — the line under the last part of a row that a page cuts is the
/// one under the row. It goes as far as it is dragged, though every part has
/// margins and spacing of its own, and not into the text.
#[test]
fn the_last_part_of_a_cut_row_is_dragged_like_a_row() {
    let margins = "<w:tblCellMar><w:top w:w=\"100\" w:type=\"dxa\"/>\
                   <w:bottom w:w=\"60\" w:type=\"dxa\"/></w:tblCellMar>";
    let apart = "<w:tblCellSpacing w:w=\"60\" w:type=\"dxa\"/>";
    let framed = "<w:tblBorders><w:top w:val=\"single\" w:sz=\"24\"/>\
                  <w:bottom w:val=\"single\" w:sz=\"24\"/></w:tblBorders>";
    /* Where the rest ends, the next row under it. */
    let rest = |e: &mut Engine| {
        let [t] = &frames(e, 1)[..] else {
            panic!("one table")
        };
        assert_eq!((t.rows[0].row, t.rows[0].cut), (0, false));
        assert!(close(t.rows[0].bottom, t.rows[1].top));
        t.rows[0].bottom
    };
    for look in ["", margins, apart, framed] {
        let rows = [tall_row("", 70), row(["c", "d"])];
        let mut e = open(&look_table(&format!("{FIXED}{look}"), &[2000, 3000], &rows));
        let above = frames(&mut e, 0);
        let (was, depth) = (rest(&mut e), e.undo.depth());
        drag(&mut e, under(0), -200);
        assert_eq!((rest(&mut e), e.undo.depth()), (was, depth), "{look}");
        for (by, now) in [(600, 30.0), (-200, 20.0), (240, 32.0), (-9000, 0.0)] {
            drag(&mut e, under(0), by);
            let to = rest(&mut e);
            assert!(close(to, was + now), "{look}: {by}: {was} to {to}");
            assert_eq!(frames(&mut e, 0), above, "{look}: {by}");
        }
        assert_eq!(e.undo.depth(), depth + 4, "{look}");
    }
    /* From a height the file states: 900 pt, its text needs 840. */
    let rows = [
        tall_row("<w:trHeight w:val=\"18000\"/>", 70),
        row(["c", "d"]),
    ];
    let mut e = open(&look_table(FIXED, &[2000, 3000], &rows));
    let was = rest(&mut e);
    for (by, now) in [(-200, -10.0), (-9000, -60.0), (100, -55.0)] {
        drag(&mut e, under(0), by);
        let to = rest(&mut e);
        assert!(close(to, was + now), "{by}: {was} to {to}");
    }
}

/// The space a page's end cuts off is on no page: in one piece this row is
/// higher than on its two pages. Dragged up, its line does not go down.
#[test]
fn a_line_dragged_up_never_goes_down() {
    let filling = "<w:p><w:pPr><w:spacing w:after=\"2000\" w:line=\"13600\" \
                   w:lineRule=\"exact\"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p>";
    let cell = format!("<w:tc><w:tcPr/>{filling}{}</w:tc>", look_para("y"));
    let rows = [look_row("<w:trHeight w:val=\"15000\"/>", &[cell])];
    let mut e = open(&look_table(FIXED, &[3000], &rows));
    assert!(frames(&mut e, 0)[0].rows[0].cut);
    let (was, depth) = (frames(&mut e, 1), e.undo.depth());
    drag(&mut e, under(0), -400);
    assert_eq!((frames(&mut e, 1), e.undo.depth()), (was, depth));
}

/// The same for a table in a cell: its row is cut with the one it stands in.
#[test]
fn a_cut_row_of_a_table_in_a_cell_is_dragged_at_its_end() {
    let inner = look_table(FIXED, &[900, 900], &[tall_row("", 70)]);
    let host = look_row(
        "",
        &[format!("<w:tc><w:tcPr/>{inner}</w:tc>"), look_cell("", "b")],
    );
    let mut e = open(&look_table(FIXED, &[3000, 3000], &[host]));
    let ends = |e: &mut Engine| {
        let [host, inner] = &frames(e, 1)[..] else {
            panic!("a table in a cell")
        };
        assert!(!host.rows[0].cut && !inner.rows[0].cut);
        (
            host.rows[0].bottom,
            inner.rows[0].bottom,
            inner.table_path.clone(),
        )
    };
    let (host, was, table_path) = ends(&mut e);
    run(
        &mut e,
        Command::MoveTableLine {
            table_path,
            line: under(0),
            by: 600,
            measured: Vec::new(),
        },
    );
    let (host_now, now, _) = ends(&mut e);
    assert!(
        close(now, was + 30.0) && close(host_now, host + 30.0),
        "{now} {host_now}"
    );
}

/// A review view may show less of a table than there is: a line goes as far
/// there as it is dragged on the page.
#[test]
fn a_drag_starts_from_what_a_review_view_shows() {
    let by = "w:author=\"a\" w:date=\"2026-01-01T00:00:00Z\"";
    let struck = |text: &str| {
        format!(
            "<w:p><w:pPr><w:rPr><w:del w:id=\"1\" {by}/></w:rPr></w:pPr><w:del w:id=\"2\" {by}>\
             <w:r><w:delText>{text}</w:delText></w:r></w:del></w:p>"
        )
    };
    let gone = look_row(
        &format!("<w:del w:id=\"3\" {by}/>"),
        &[look_cell("", "gone"), look_cell("", "gone")],
    );
    let texts = ["internationalization", "x", "y"].map(struck).concat();
    let less = format!("<w:tc><w:tcPr/>{texts}{}</w:tc>", look_para("a"));
    let rows = [
        gone,
        look_row("", &[less, look_cell("", "b")]),
        row(["c", "d"]),
    ];
    let mut e = open(&look_table("", &[800, 4000], &rows));
    let view = bridge::MarkupView::NoMarkup;
    run(&mut e, Command::SetMarkupView { view });
    /* The row under the one that went, and the line behind its first cell. */
    let seen = |e: &mut Engine| {
        let shown = &frames(e, 0)[0].rows[0];
        assert_eq!(shown.row, 1);
        (shown.bottom, shown.cells[0].right)
    };
    let (bottom, right) = seen(&mut e);
    drag(&mut e, under(1), 200);
    let (now, _) = seen(&mut e);
    assert!(close(now, bottom + 10.0), "{bottom} to {now}");
    drag(&mut e, under(1), -9000);
    assert!(close(seen(&mut e).0, bottom));
    drag(&mut e, behind(0), 200);
    let (_, now) = seen(&mut e);
    assert!(close(now, right + 10.0), "{right} to {now}");
}

#[test]
fn a_line_between_two_columns_moves_as_far_as_it_was_dragged() {
    for pr in [
        "",
        FIXED,
        "<w:bidiVisual/>",
        "<w:tblW w:w=\"5000\" w:type=\"pct\"/>",
        "<w:tblW w:w=\"7000\" w:type=\"dxa\"/>",
    ] {
        let rows = [row(["a", "b"]), row(["c", "d"])];
        let mut e = open(&look_table(pr, &[3000, 4000], &rows));
        let was = widths(&e);
        let depth = e.undo.depth();
        drag(&mut e, behind(0), 600);
        assert_widths(&e, &[was[0] + 600, was[1] - 600]);
        assert_eq!(e.undo.depth(), depth + 1, "{pr}: one step");
        /* The last line: only the column in front of it. */
        drag(&mut e, behind(1), -500);
        assert_widths(&e, &[was[0] + 600, was[1] - 1100]);
        drag(&mut e, behind(1), 900);
        assert_widths(&e, &[was[0] + 600, was[1] - 200]);
        /* What is saved is what is seen. */
        let Event::DocumentSaved { bytes, .. } = run(&mut e, Command::SaveDocx) else {
            panic!("saved")
        };
        assert_widths(&decor_engine(&bytes), &[was[0] + 600, was[1] - 200]);
        for _ in 0..3 {
            run(&mut e, Command::Undo);
        }
        assert_eq!(widths(&e), was, "{pr}");
    }
}

#[test]
fn a_column_that_fits_its_contents_stops_at_its_longest_word() {
    let texts = ["internationalization", "b", "c"];
    let mut e = engine(texts);
    let was = widths(&e);
    drag(&mut e, behind(0), -was[0]);
    let now = widths(&e);
    assert!(now[0] > 1200 && now[0] < was[0], "{now:?}");
    assert!((now[0] + now[1] - was[0] - was[1]).abs() <= 1, "{now:?}");
    assert!((now[2] - was[2]).abs() <= 1, "{now:?}");
    /* Further is nowhere: no step. */
    let depth = e.undo.depth();
    drag(&mut e, behind(0), -300);
    assert_eq!((widths(&e), e.undo.depth()), (now, depth));

    /* In a fixed table the columns are what they are told to be. */
    let rows = [row(["internationalization", "b"])];
    let mut e = open(&look_table(FIXED, &[3000, 3000], &rows));
    drag(&mut e, behind(0), -9000);
    assert_widths(&e, &[216, 5784]);
}

#[test]
fn a_row_is_as_high_as_it_was_dragged_but_never_lower_than_its_text() {
    let mut e = engine(["a", "b", "c"]);
    let was = heights(&e);
    let depth = e.undo.depth();
    drag(&mut e, under(1), -100);
    assert_eq!((heights(&e), e.undo.depth()), (was.clone(), depth));
    drag(&mut e, under(1), 500);
    assert_eq!(heights(&e), [was[0], was[1] + 500, was[2]]);
    drag(&mut e, under(1), -200);
    assert_eq!(heights(&e)[1], was[1] + 300);
    drag(&mut e, under(1), -9000);
    assert_eq!(heights(&e), was);
    assert_eq!(e.undo.depth(), depth + 3);
    let gone = run(
        &mut e,
        Command::MoveTableLine {
            table_path: path(),
            line: under(1),
            by: 0,
            measured: Vec::new(),
        },
    );
    assert!(!matches!(gone, Event::Error { .. }), "{gone:?}");
    assert_eq!(e.undo.depth(), depth + 3);
}

#[test]
fn a_line_that_is_not_there_is_refused() {
    let mut e = engine(["a", "b", "c"]);
    let depth = e.undo.depth();
    for line in [behind(3), under(3)] {
        let evt = crate::table_commands_tests::block_on(e.apply(Command::MoveTableLine {
            table_path: path(),
            line,
            by: 100,
            measured: Vec::new(),
        }));
        assert!(matches!(evt, Event::Error { kind: Some(_), .. }), "{evt:?}");
    }
    assert_eq!(e.undo.depth(), depth);
}

/// The selection stays where it was: dragging a line is no click.
#[test]
fn a_drag_leaves_the_selection_alone() {
    let mut e = engine(["one", "b", "c"]);
    select(&mut e, in_cell(0, 0, 1), in_cell(0, 0, 3));
    let was = e.selection.clone().map(|s| (s.anchor, s.caret));
    drag(&mut e, behind(0), 200);
    drag(&mut e, under(0), 200);
    let now = e.selection.clone().map(|s| (s.anchor, s.caret));
    assert_eq!(now, was);
}

#[test]
fn a_replay_without_a_layout_leaves_the_same_table() {
    let mut e = engine(["internationalization", "b", "c"]);
    let start = e.undo.current().clone();
    let lines = [
        (behind(0), -300),
        (behind(2), -400),
        (under(1), 700),
        (behind(1), -90_000),
        (under(2), -50),
        (under(1), -100),
    ];
    let mut journal = Vec::new();
    for (line, by) in lines {
        let cmd = Command::MoveTableLine {
            table_path: path(),
            line,
            by,
            measured: Vec::new(),
        };
        let evt = run(&mut e, cmd.clone());
        journal.push(e.journal_entry_for(&cmd, !matches!(evt, Event::Error { .. })));
    }
    let mut replayed = assemble_engine(None, None);
    replayed.undo = UndoStack::new(start, 100);
    replayed.selection = e.selection.clone();
    for cmd in journal {
        run(&mut replayed, cmd);
    }
    assert_eq!(replayed.undo.depth(), e.undo.depth());
    let (again, live) = (table(&replayed), table(&e));
    assert_eq!((again.grid, again.props), (live.grid, live.props));
    for (a, b) in again.rows.iter().zip(&live.rows) {
        assert_eq!(a.props, b.props);
        let mut cells = a.cells.iter().zip(&b.cells);
        assert!(cells.all(|(a, b)| a.props == b.props));
    }
}

/// Only the tables of the text that is being edited: those of the page while
/// the page is, those of a header while it is open.
#[test]
fn a_header_shows_its_own_tables_while_it_is_open() {
    let mut e = open(&look_table(FIXED, &[2000, 3000], &[row(["a", "b"])]));
    select(&mut e, in_cell(0, 0, 0), in_cell(0, 0, 0));
    run(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    assert!(frames(&mut e, 0).is_empty());
    run(&mut e, Command::InsertTableAtCaret { rows: 2, cols: 2 });
    let [t] = &frames(&mut e, 0)[..] else {
        panic!("the header's table")
    };
    assert!(t.rows[0].top < 72.0 && t.rows.len() == 2);
    let depth = e.undo.depth();
    run(
        &mut e,
        Command::MoveTableLine {
            table_path: t.table_path.clone(),
            line: behind(0),
            by: 400,
            measured: Vec::new(),
        },
    );
    assert_eq!(e.undo.depth(), depth + 1);
    let now = &frames(&mut e, 0)[0].rows[0].cells[0];
    let was = &t.rows[0].cells[0];
    assert!(close(now.right, was.right + 20.0), "{now:?} {was:?}");
    run(&mut e, Command::ExitHeaderFooter);
    assert_eq!(frames(&mut e, 0).len(), 1);
}

fn pick(e: &mut Engine, axis: TableAxis, from: u32, to: u32) -> SelectionKind {
    let table_path = path();
    let evt = run(
        e,
        Command::SelectTableLines {
            table_path,
            axis,
            from,
            to,
        },
    );
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    e.selection.as_ref().unwrap().kind.clone()
}

/// The rows, then the columns of the cells that are selected.
fn cells((from_row, to_row): (u32, u32), (from_col, to_col): (u32, u32)) -> SelectionKind {
    SelectionKind::TableCells {
        table_path: path(),
        from_row,
        from_col,
        to_row,
        to_col,
    }
}

#[test]
fn rows_and_columns_are_picked_whole_with_what_is_merged_into_them() {
    use TableAxis::{Columns, Rows};
    let cell = |pr: &str| look_cell(pr, "x");
    let rows = [
        look_row(
            "",
            &[cell("<w:vMerge w:val=\"restart\"/>"), cell(""), cell("")],
        ),
        look_row(
            "",
            &[cell("<w:vMerge/>"), cell("<w:gridSpan w:val=\"2\"/>")],
        ),
        look_row("", &[cell(""), cell(""), cell("")]),
    ];
    let mut e = open(&look_table(FIXED, &[2000, 2000, 2000], &rows));
    assert_eq!(pick(&mut e, Columns, 0, 0), cells((0, 2), (0, 0)));
    assert_eq!(pick(&mut e, Columns, 1, 1), cells((0, 2), (1, 2)));
    assert_eq!(pick(&mut e, Rows, 2, 2), cells((2, 2), (0, 2)));
    assert_eq!(pick(&mut e, Rows, 1, 1), cells((0, 1), (0, 2)));
    assert_eq!(pick(&mut e, Rows, 0, 9), cells((0, 2), (0, 2)));
    /* The caret goes with the pointer. */
    assert_eq!(pick(&mut e, Rows, 2, 2), cells((2, 2), (0, 2)));
    assert_eq!(e.selection.as_ref().unwrap().caret, in_cell(2, 2, 1));
    assert_eq!(pick(&mut e, Columns, 2, 0), cells((0, 2), (0, 2)));
    assert_eq!(e.selection.as_ref().unwrap().caret, in_cell(0, 0, 0));
    /* All of it, and Backspace takes the table. */
    pick(&mut e, Rows, 0, u32::MAX);
    run(
        &mut e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    );
    assert!(e.undo.current().blocks[0].as_table().is_none());
}

/// A row that skips columns has a hand in the ones it has.
#[test]
fn a_table_whose_rows_begin_and_end_elsewhere_is_picked_whole() {
    let rows = [
        look_row(
            "<w:gridBefore w:val=\"1\"/>",
            &[look_cell("", "b"), look_cell("", "c")],
        ),
        look_row(
            "<w:gridAfter w:val=\"1\"/>",
            &[look_cell("", "d"), look_cell("", "e")],
        ),
    ];
    let mut e = open(&look_table(FIXED, &[2000, 2000, 2000], &rows));
    assert_eq!(pick(&mut e, TableAxis::Rows, 0, 1), cells((0, 1), (0, 2)));
    assert_eq!(
        pick(&mut e, TableAxis::Columns, 0, 0),
        SelectionKind::Linear,
        "the first column is one cell"
    );
    assert_eq!(e.selection.as_ref().unwrap().caret, in_cell(1, 0, 1));
}

#[test]
fn a_cell_with_a_table_in_front_of_its_text_is_picked_itself() {
    let inner = look_table(FIXED, &[1000, 1000], &[row(["i", "j"])]);
    let host = format!("<w:tc><w:tcPr/>{inner}{}</w:tc>", look_para("under"));
    let rows = [
        look_row("", &[host, look_cell("", "b")]),
        look_row("", &[look_cell("", "c"), look_cell("", "d")]),
    ];
    let mut e = open(&look_table(FIXED, &[4000, 2000], &rows));
    let first = pick(&mut e, TableAxis::Columns, 0, 0);
    assert_eq!(first, cells((0, 1), (0, 0)));
    /* The table in it, by its own address: its one row. */
    let table_path = frames(&mut e, 0)[1].table_path.clone();
    run(
        &mut e,
        Command::SelectTableLines {
            table_path: table_path.clone(),
            axis: TableAxis::Rows,
            from: 0,
            to: 0,
        },
    );
    let SelectionKind::TableCells {
        table_path: picked,
        to_col,
        ..
    } = &e.selection.as_ref().unwrap().kind
    else {
        panic!("cells")
    };
    assert_eq!((picked, *to_col), (&table_path, 1));
}

#[test]
fn lines_of_no_table_are_refused() {
    let mut e = engine(["a", "b", "c"]);
    let was = e.selection.clone().map(|s| (s.anchor, s.caret));
    let nowhere = Command::SelectTableLines {
        table_path: BridgeBlockPath {
            steps: vec![BridgePathStep::Block { idx: 1 }],
        },
        axis: TableAxis::Rows,
        from: 0,
        to: 0,
    };
    let evt = crate::table_commands_tests::block_on(e.apply(nowhere));
    assert!(matches!(evt, Event::Error { kind: Some(_), .. }), "{evt:?}");
    assert_eq!(e.selection.clone().map(|s| (s.anchor, s.caret)), was);
}
