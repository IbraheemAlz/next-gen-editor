//! Issue #607 — a nested table stays inside its host cell at every
//! nesting level.
//!
//! The autofit pass measured a cell's minimum width WITHOUT its nested
//! table's own grid (and without a fixed-layout one's), so only the first
//! level grew: a table nested two levels deep was painted over the middle
//! table's next cell. A cell's minimum now is what its nested table lays
//! out at, at any depth, and a grid width — a hint, not content — yields
//! before a table outgrows the room it has.

use super::*;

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

/// A one-row table: `inner` (when given) under `heading` in cell (0,0),
/// prose in cell (0,1).
fn level(grid: [i32; 2], heading: &str, inner: Option<engine::Table>) -> engine::Table {
    let mut first = vec![para(heading)];
    first.extend(inner.map(engine::Block::Table));
    engine::Table {
        grid: grid.to_vec(),
        rows: vec![engine::TableRow {
            cells: vec![
                cell(first),
                cell(vec![para(&format!("{heading} sibling prose"))]),
            ],
            ..Default::default()
        }]
        .into(),
        dirty: true,
        ..Default::default()
    }
}

fn fixed(mut t: engine::Table) -> engine::Table {
    t.props.layout = engine::TableLayout::Fixed;
    t
}

fn doc_with(table: engine::Table) -> DocumentTree {
    let mut doc = DocumentTree::new();
    doc.blocks.clear();
    doc.blocks.push_back(para("intro"));
    doc.blocks.push_back(engine::Block::Table(table));
    doc.blocks.push_back(para("outro"));
    doc
}

/// The laid-out outer table and the page's content width, at scale 1.
fn lay_out(table: engine::Table) -> (TableBox, f32) {
    let e = tests::test_engine_with_doc(doc_with(table));
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    let t = pages[0]
        .blocks
        .iter()
        .find_map(LayoutBlock::as_table)
        .expect("the table")
        .clone();
    let m = &pages[0].margins;
    (t, pages[0].size.width - m.left - m.right)
}

/// Every nested table's x-range lies in its host cell's content box, at
/// every level. Returns the number of nested tables seen.
fn assert_contained(t: &TableBox, level: usize) -> usize {
    let mut seen = 0;
    for (r, row) in t.rows.iter().enumerate() {
        for (c, cell) in row.cells.iter().enumerate() {
            let room = cell.size.width - cell.padding_left - cell.padding_right;
            for inner in cell.content.iter().filter_map(LayoutBlock::as_table) {
                seen += 1 + assert_contained(inner, level + 1);
                assert!(
                    inner.origin.x >= -0.01 && inner.origin.x + inner.size.width <= room + 0.01,
                    "level {level} cell ({r},{c}): a nested table {} + {} wide in {room}",
                    inner.origin.x,
                    inner.size.width
                );
            }
        }
    }
    seen
}

/// The issue's fixture (`nested_table_hit_tests::three_deep_doc`): three
/// autofit tables of the same grid nested in each other's first cell.
#[test]
fn three_autofit_tables_of_one_grid_nest_inside_each_other() {
    let g = [3600, 1800];
    let t = level(
        g,
        "outer cell",
        Some(level(
            g,
            "middle cell",
            Some(level(g, "inner cell text", None)),
        )),
    );
    let (outer, page_w) = lay_out(t);
    assert_eq!(assert_contained(&outer, 0), 2);
    assert!(
        outer.size.width <= page_w + 0.01,
        "the content fits the page, so the table does: {} in {page_w}",
        outer.size.width
    );
}

/// Five levels: the invariant holds at any depth, not only at the second.
#[test]
fn a_five_level_tower_stays_nested() {
    let mut t = level([2400, 1200], "level 4", None);
    for i in (0..4).rev() {
        t = level([2400, 1200], &format!("level {i}"), Some(t));
    }
    let (outer, _) = lay_out(t);
    assert_eq!(assert_contained(&outer, 0), 4);
}

/// A fixed-layout nested table keeps its grid whatever it is offered, so
/// its autofit host grows to it — also when the host is itself nested.
#[test]
fn an_autofit_host_grows_to_a_fixed_nested_table() {
    let inner = fixed(level([4000, 1600], "fixed", None));
    let (one, _) = lay_out(level([2000, 2000], "host", Some(inner.clone())));
    assert_eq!(assert_contained(&one, 0), 1);
    let (two, _) = lay_out(level(
        [2000, 2000],
        "outer",
        Some(level([2000, 1000], "host", Some(inner))),
    ));
    assert_eq!(assert_contained(&two, 0), 2);
}

/// A fixed-layout HOST never grows: an autofit table nested in it shrinks
/// to the cell — its grid widths yield, its content still fits.
#[test]
fn an_autofit_table_shrinks_into_a_fixed_host() {
    let host = fixed(level(
        [3000, 3000],
        "host",
        Some(level([3600, 1800], "in", None)),
    ));
    let (outer, _) = lay_out(host);
    assert_eq!(outer.columns, vec![150.0, 150.0], "the host keeps its grid");
    assert_eq!(assert_contained(&outer, 0), 1);
}

/// ... but never below its longest word (the issue #7 invariant): in a
/// fixed cell narrower than that word the table is exactly the word's
/// column wide — no grid width pushes it further out.
#[test]
fn a_nested_table_never_breaks_its_words() {
    let word = "w".repeat(20);
    let widths = |grid| {
        let host = fixed(level([1200, 3000], "host", Some(level(grid, &word, None))));
        let (outer, _) = lay_out(host);
        assert_eq!(outer.columns, vec![60.0, 150.0], "the host keeps its grid");
        let inner = outer.rows[0].cells[0]
            .content
            .iter()
            .find_map(LayoutBlock::as_table)
            .expect("the nested table")
            .clone();
        let p = inner.rows[0].cells[0].content[0]
            .as_paragraph()
            .expect("the word");
        assert_eq!(p.lines.len(), 1, "the word is not broken");
        inner.columns
    };
    assert_eq!(widths([200, 200]), widths([6000, 3000]));
}

/// The host grows to the width a nested table ASKS for while the page has
/// room — through every level: the innermost grid is not squeezed to the
/// middle table's own.
#[test]
fn the_asked_width_reaches_the_outermost_host() {
    let nest = |grid: [i32; 2], inner: Option<engine::Table>| {
        let mut t = level(grid, "x", inner);
        t.rows[0].cells[1] = cell(vec![para("x")]);
        t
    };
    let inner = nest([3600, 1800], None);
    let middle = nest([800, 800], Some(inner));
    let (outer, page_w) = lay_out(nest([800, 800], Some(middle)));
    assert_eq!(assert_contained(&outer, 0), 2);
    assert!(outer.size.width <= page_w + 0.01);
    let nested = |t: &TableBox| {
        t.rows[0].cells[0]
            .content
            .iter()
            .find_map(LayoutBlock::as_table)
            .expect("a nested table")
            .clone()
    };
    let inner = nested(&nested(&outer));
    assert!(
        inner.columns[0] >= 180.0 - 0.01 && inner.columns[1] >= 90.0 - 0.01,
        "the innermost table keeps its grid: {:?}",
        inner.columns
    );
}

/// A grid the content does not outgrow is left alone: the same columns as
/// a table without anything nested at the same natural widths — and a
/// top-level table whose own grid is wider than the page keeps it (the
/// document's explicit widths; only content growth makes a grid yield).
#[test]
fn a_grid_wider_than_the_page_keeps_its_widths() {
    let (t, page_w) = lay_out(level([8000, 4000], "wide", None));
    assert_eq!(t.columns, vec![400.0, 200.0]);
    assert!(t.size.width > page_w);
}

/// Issue #184 — the indent of a nested table is room it takes in its cell:
/// the host's column grows by it, and where the host cannot grow the table
/// narrows by it. In a right-to-left table it is the other side's.
#[test]
fn an_indented_table_fits_its_cell_with_its_indent() {
    let indented = |twips: i32, rtl: bool| {
        let mut t = level([2000, 2400], "in", None);
        t.props.indent_twips = twips;
        t.props.bidi_visual = rtl;
        t
    };
    let nested = |outer: &TableBox| {
        let inside = &outer.rows[0].cells[0].content;
        let t = inside.iter().find_map(LayoutBlock::as_table);
        t.expect("the nested table").clone()
    };
    for rtl in [false, true] {
        let host = |t| level([1200, 1200], "host", Some(t));
        let (plain, _) = lay_out(host(indented(0, rtl)));
        let (outer, page_w) = lay_out(host(indented(900, rtl)));
        assert_eq!(assert_contained(&outer, 0), 1, "rtl {rtl}");
        let inner = nested(&outer);
        assert!(inner.columns[0] >= 100.0 && inner.columns[1] >= 120.0);
        assert!(outer.columns[0] > plain.columns[0] + 1.0, "rtl {rtl}");
        assert!(outer.size.width <= page_w + 0.01);
        let cell = &outer.rows[0].cells[0];
        let room = cell.size.width - cell.padding_left - cell.padding_right;
        let before = if rtl {
            room - inner.origin.x - inner.size.width
        } else {
            inner.origin.x
        };
        assert!((before - 45.0).abs() < 0.01, "rtl {rtl}: {before} in");

        let (outer, _) = lay_out(fixed(level([3000, 3000], "host", Some(indented(900, rtl)))));
        assert_eq!(outer.columns, vec![150.0, 150.0], "the host keeps its grid");
        assert_eq!(assert_contained(&outer, 0), 1, "rtl {rtl}: it narrows");
    }
    /* One that hangs out of its cell still asks for its whole width. */
    let (out, _) = lay_out(level([1200, 1200], "host", Some(indented(-300, false))));
    let (flush, _) = lay_out(level([1200, 1200], "host", Some(indented(0, false))));
    assert_eq!(out.columns, flush.columns);
}

/// ... and the page it makes, pinned.
#[test]
fn the_geometry_of_an_indented_nested_table_is_pinned() {
    let mut inner = level([2000, 2400], "in", None);
    inner.props.indent_twips = 900;
    let e = tests::test_engine_with_doc(doc_with(level([1200, 1200], "host", Some(inner))));
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let fp = layout::geometry_fingerprint(&pages);
    assert_eq!(fp, 0x1bd8_c2fe_c622_4d63, "got {fp:#018x}");
}
