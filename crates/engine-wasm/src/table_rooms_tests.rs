//! Issue #875 — a table's borders take room, in Word's measures.
//!
//! Every number below was read off Word's own page rendering of a probe
//! with 12 pt lines (issue #875 lists them). A row is higher by the full
//! thickness of its top border, the last one by its bottom border too; a
//! vertical border is centred on its grid line and the text starts beside
//! it; the table stands with the OUTER side of its borders in the band.
//! Before, borders took nothing: every row of a bordered table was too low
//! and a long table filled more on a page than Word does.

use super::*;
use table_cache::TABLE_CACHE_HITS;

const LINE: f32 = 12.0;

fn stroke(token: &str, sz: u16) -> Option<engine::BorderStroke> {
    (sz > 0).then(|| engine::BorderStroke {
        style: engine::BorderStyle::from_token(token),
        size_eighth_pt: sz,
        color: Some([0, 0, 0, 255]),
        ..Default::default()
    })
}

fn borders(token: &str, outer: u16, inner: u16) -> Option<engine::CellBorders> {
    Some(engine::CellBorders {
        top: stroke(token, outer),
        left: stroke(token, outer),
        bottom: stroke(token, outer),
        right: stroke(token, outer),
        inside_h: stroke(token, inner),
        inside_v: stroke(token, inner),
        ..engine::CellBorders::default()
    })
}

fn para(text: &str) -> engine::Paragraph {
    let mut p = engine::Paragraph {
        text: text.to_string(),
        ..Default::default()
    };
    p.props.line_height = Some(engine::LineHeight::Exact { twips: 240 });
    p.direct_overrides.line_height = p.props.line_height;
    p
}

/// A `rows` x 2 table of one-line cells, 150 pt per column, the left /
/// right cell margins `margin` twips.
fn table(rows: usize, margin: i32, borders: Option<engine::CellBorders>) -> engine::Table {
    engine::Table {
        grid: vec![3000, 3000],
        props: engine::TableProperties {
            borders,
            layout: engine::TableLayout::Fixed,
            cell_margins: engine::CellMargins {
                left_twips: Some(margin),
                right_twips: Some(margin),
                ..Default::default()
            },
            ..Default::default()
        },
        rows: (0..rows)
            .map(|_| engine::TableRow {
                cells: (0..2)
                    .map(|_| engine::TableCell {
                        blocks: vec![engine::Block::Paragraph(para("xxxx"))],
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            })
            .collect(),
        dirty: true,
        ..Default::default()
    }
}

fn doc_with(table: engine::Table) -> DocumentTree {
    let mut doc = DocumentTree::new();
    doc.blocks.clear();
    for b in [
        engine::Block::Paragraph(para("before")),
        engine::Block::Table(table),
        engine::Block::Paragraph(para("after")),
    ] {
        doc.blocks.push_back(b);
    }
    in_word_2013_mode(doc)
}

fn build(e: &Engine, scale: f32) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(scale, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

fn lay_out(t: engine::Table) -> TableBox {
    let e = tests::test_engine_with_doc(doc_with(t));
    let pages = build(&e, 1.0);
    pages[0]
        .blocks
        .iter()
        .find_map(LayoutBlock::as_table)
        .expect("a table")
        .clone()
}

fn near(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() < 0.01, "{what}: got {got}, want {want}");
}

fn heights(t: &TableBox) -> Vec<f32> {
    t.rows.iter().map(|r| r.size.height).collect()
}

/// Where the first line of a cell stands: `(from the cell's left edge, from
/// the row's top)`.
fn text_at(t: &TableBox, row: usize, col: usize) -> (f32, f32) {
    let c = &t.rows[row].cells[col];
    let p = c.content[0].as_paragraph().expect("a paragraph");
    let l = &p.lines[0];
    (
        c.padding_left + p.origin.x + l.origin.x,
        c.padding_top + c.content_offset as f32 + p.origin.y + l.origin.y,
    )
}

#[test]
fn a_row_is_higher_by_its_top_border() {
    for (token, sz, pitch) in [
        ("single", 0, 12.0),
        ("single", 4, 12.5),
        ("single", 24, 15.0),
        ("single", 48, 18.0),
        ("single", 96, 24.0),
        ("double", 24, 21.0),
        ("thinThickSmallGap", 24, 16.5),
    ] {
        let t = lay_out(table(4, 0, borders(token, sz, sz)));
        let below = pitch - LINE;
        assert_eq!(
            heights(&t),
            vec![pitch, pitch, pitch, pitch + below],
            "{token} {sz}"
        );
        near(t.size.height, 4.0 * pitch + below, "the table");
        for row in 0..4 {
            near(
                text_at(&t, row, 1).1,
                below,
                "the text starts under the line",
            );
        }
    }
}

#[test]
fn the_frame_and_the_inner_lines_take_their_own_room() {
    /* 3 pt outside only, then 3 pt inside only. */
    let outer = lay_out(table(4, 0, borders("single", 24, 0)));
    assert_eq!(heights(&outer), vec![15.0, 12.0, 12.0, 15.0]);
    let inner = lay_out(table(4, 0, borders("single", 0, 24)));
    assert_eq!(heights(&inner), vec![12.0, 15.0, 15.0, 15.0]);
    /* A cell that names a thicker line for one row moves that row alone. */
    let mut t = table(3, 0, borders("single", 4, 4));
    t.rows[0].cells[1].props.borders = Some(engine::CellBorders {
        bottom: stroke("single", 48),
        ..Default::default()
    });
    assert_eq!(heights(&lay_out(t)), vec![12.5, 18.0, 13.0]);
}

#[test]
fn margins_and_row_heights_come_on_top_or_not_as_in_word() {
    let with = |height, v_align, top_bottom| {
        let mut t = table(3, 108, borders("single", 24, 24));
        t.props.cell_margins.top_twips = Some(top_bottom);
        t.props.cell_margins.bottom_twips = Some(top_bottom);
        for row in &mut t.rows {
            row.props.height = height;
            for cell in &mut row.cells {
                cell.props.v_align = v_align;
            }
        }
        lay_out(t)
    };
    use engine::{RowHeight, VerticalAlign};
    /* 3 + 5 + 12 + 5. */
    let t = with(None, VerticalAlign::Top, 100);
    assert_eq!(heights(&t), vec![25.0, 25.0, 28.0]);
    near(text_at(&t, 1, 0).1, 8.0, "margin under the border");
    /* At least 30 pt: without the border; exact 30 pt: with it. */
    let at_least = RowHeight::AtLeast { twips: 600 };
    let t = with(Some(at_least), VerticalAlign::Top, 0);
    assert_eq!(heights(&t), vec![33.0, 33.0, 36.0]);
    let exact = RowHeight::Exact { twips: 600 };
    let t = with(Some(exact), VerticalAlign::Top, 0);
    assert_eq!(heights(&t), vec![30.0, 30.0, 33.0]);
    near(text_at(&t, 1, 0).1, 3.0, "top");
    /* At the bottom the text stands right above the next border: 30 - 12
    from the row's top, in the last row too. */
    let t = with(Some(exact), VerticalAlign::Bottom, 0);
    for row in 0..3 {
        near(text_at(&t, row, 0).1, 18.0, "bottom");
    }
}

#[test]
fn the_text_stands_beside_a_vertical_line_never_on_it() {
    for (token, sz, margin, inset) in [
        ("single", 24, 0, 1.5),
        ("single", 24, 108, 5.4),
        ("single", 96, 108, 6.0),
        ("double", 24, 108, 5.4),
        ("double", 24, 0, 4.5),
    ] {
        let t = lay_out(table(2, margin, borders(token, sz, sz)));
        assert_eq!(t.columns, vec![150.0, 150.0], "grid lines stay");
        for col in 0..2 {
            near(text_at(&t, 0, col).0, inset, token);
            near(t.rows[0].cells[col].padding_right, inset, token);
        }
    }
    /* A line only between the cells insets both sides of it, not the
    outer ones. */
    let t = lay_out(table(2, 0, borders("single", 0, 24)));
    let c = &t.rows[0].cells;
    assert_eq!(
        [
            c[0].padding_left,
            c[0].padding_right,
            c[1].padding_left,
            c[1].padding_right
        ],
        [0.0, 1.5, 1.5, 0.0]
    );
}

#[test]
fn a_table_stands_with_its_outer_edges_in_the_band() {
    use engine::Alignment as A;
    /* The visual left and right edges of the painted frame, 6 pt thick,
    against the band's. */
    let edges = |alignment, indent, rtl: bool| {
        let mut t = table(2, 108, borders("single", 48, 8));
        t.props.alignment = alignment;
        t.props.indent_twips = indent;
        t.props.bidi_visual = rtl;
        let e = tests::test_engine_with_doc(doc_with(t));
        let pages = build(&e, 1.0);
        let band = pages[0].size.width - pages[0].margins.left - pages[0].margins.right;
        let t = pages[0]
            .blocks
            .iter()
            .find_map(LayoutBlock::as_table)
            .expect("a table");
        let mut x = [f32::MAX, f32::MIN];
        layout::table_border_pieces(
            t,
            [t.origin.x, 0.0],
            layout::BorderUnits::screen(1.0),
            &mut |p| {
                let (l, _, r, _) = p.rect();
                x = [x[0].min(l), x[1].max(r)];
            },
        );
        (x[0], band - x[1], band)
    };
    let (left, right, band) = edges(None, 0, false);
    near(left, 0.0, "start");
    near(right, band - 306.0, "start");
    let (left, right, _) = edges(Some(A::Center), 0, false);
    near(left, right, "centre");
    near(edges(Some(A::End), 0, false).1, 0.0, "end");
    near(edges(None, 720, false).0, 36.0, "indent");
    near(edges(None, 0, true).1, 0.0, "right-to-left: start");
    near(edges(None, 720, true).1, 36.0, "right-to-left: indent");
    near(edges(Some(A::End), 0, true).0, 0.0, "right-to-left: end");
    /* A table as wide as the text: from outer edge to outer edge. */
    let mut t = table(2, 108, borders("single", 48, 8));
    t.props.layout = engine::TableLayout::Autofit;
    let t = lay_out(t);
    let grid: f32 = t.columns.iter().sum();
    near(grid + 6.0, band, "full width");
    near(t.origin.x, 3.0, "full width");
}

/// The page fitter reserves the line that closes the table on the page: a
/// row goes over when only its text would still fit.
#[test]
fn a_long_table_breaks_where_its_borders_leave_room() {
    let e = tests::test_engine_with_doc(doc_with(table(120, 0, borders("single", 24, 24))));
    let pages = build(&e, 1.0);
    let room = pages[0].size.height - pages[0].margins.top - pages[0].margins.bottom;
    let mut seen = 0;
    for (i, page) in pages.iter().enumerate() {
        let t = page
            .blocks
            .iter()
            .find_map(LayoutBlock::as_table)
            .expect("rows on every page");
        let above = if i == 0 { LINE } else { 0.0 };
        let fits = ((room - above - 3.0) / 15.0).floor() as usize;
        assert_eq!(t.rows.len(), fits.min(120 - seen), "page {i}");
        seen += t.rows.len();
        let last = t.rows.last().expect("a row");
        near(last.size.height, 18.0, "the last row of a page is closed");
        near(t.size.height, t.rows.len() as f32 * 15.0 + 3.0, "the part");
    }
    assert_eq!(seen, 120);
    /* The hit bands and the caret follow the rows. */
    let s = e.scale();
    let geom = e.document_geometry().expect("geometry");
    let cells: Vec<&LineGeom> = geom.iter().filter(|l| !l.cells.is_empty()).collect();
    let (a, b) = (cells[0], cells[2]);
    near(b.y_top - a.y_top, 15.0 * s, "from row to row");
    let cell = a.cells.last().expect("a cell");
    near(a.y_top - cell.y0, 3.0 * s, "under the row's top border");
}

/// A page part of a table opens with the room of the line drawn there: under
/// a repeated header row the header's, when that is the thicker one (as in
/// the style "Grid Table 1 Light"), else the row's own; under nothing the
/// table's top border (issue #923).
#[test]
fn a_page_part_opens_with_the_room_of_its_first_line() {
    use engine::{RowHeight, VerticalAlign};
    let thick = || {
        Some(engine::CellBorders {
            bottom: stroke("single", 24),
            ..Default::default()
        })
    };
    let parts = |headers: usize, height, v_align| {
        let mut t = table(120, 0, borders("single", 4, 4));
        for (i, row) in t.rows.iter_mut().enumerate() {
            row.props.header = i < headers;
            row.props.height = height;
            for cell in &mut row.cells {
                cell.props.v_align = v_align;
                if headers == 0 || i < headers {
                    cell.props.borders = thick();
                }
            }
        }
        let e = tests::test_engine_with_doc(doc_with(t));
        let parts: Vec<TableBox> = build(&e, 1.0)
            .iter()
            .map(|p| {
                let mut tables = p.blocks.iter().filter_map(LayoutBlock::as_table);
                tables.next().expect("rows on every page").clone()
            })
            .collect();
        assert!(parts.len() > 2, "{} pages", parts.len());
        parts
    };
    for t in parts(1, None, VerticalAlign::Top) {
        assert!(t.rows[0].header);
        assert_eq!(heights(&t)[..3], [12.5, 15.0, 12.5]);
        near(text_at(&t, 1, 0).1, 3.0, "below the header's line");
    }
    /* An exact height holds the line: the text moves only as far as it
    has to. */
    let exact = Some(RowHeight::Exact { twips: 600 });
    for (v_align, at) in [(VerticalAlign::Top, 3.0), (VerticalAlign::Bottom, 18.0)] {
        for t in parts(1, exact, v_align) {
            near(t.rows[1].size.height, 30.0, "exact");
            near(text_at(&t, 1, 0).1, at, "in an exact row");
        }
    }
    /* No header row: the thick line stayed with the row above the break. */
    for t in &parts(0, None, VerticalAlign::Top)[1..] {
        assert_eq!(heights(t)[..2], [12.5, 15.0]);
        near(text_at(t, 0, 0).1, 0.5, "under the table's top border");
    }
}

/// A table inside a cell: its frame starts at the cell's content edge and
/// the cell is as wide as the nested grid AND its frame.
#[test]
fn a_nested_table_keeps_its_frame_inside_the_cell() {
    let mut inner = table(1, 0, borders("single", 48, 48));
    inner.grid = vec![1000, 1000];
    let mut host = table(1, 108, borders("single", 8, 8));
    host.grid = vec![2160, 3840];
    host.rows[0].cells[0].blocks = vec![
        engine::Block::Table(inner),
        engine::Block::Paragraph(para("")),
    ];
    let t = lay_out(host);
    let cell = &t.rows[0].cells[0];
    let nested = cell
        .content
        .iter()
        .find_map(LayoutBlock::as_table)
        .expect("the nested table");
    near(nested.origin.x, 3.0, "half its frame inside the cell");
    near(nested.rows[0].size.height, 24.0, "its own rows");
    near(
        t.rows[0].size.height,
        2.0 + 24.0 + LINE,
        "and the row around it",
    );
}

/// The table cache's key and its hit check read the borders (#379): warm
/// is cold, before and after a border changes.
#[test]
fn a_cached_table_keeps_its_rooms() {
    let mut e = tests::test_engine_with_doc(doc_with(table(3, 108, borders("single", 24, 24))));
    let fp = |e: &Engine| layout::geometry_fingerprint(&build(e, 1.0));
    let cold = fp(&e);
    let before = TABLE_CACHE_HITS.with(std::cell::Cell::get);
    assert_eq!(fp(&e), cold);
    assert!(TABLE_CACHE_HITS.with(std::cell::Cell::get) > before, "warm");
    let thicker = doc_with(table(3, 108, borders("single", 48, 24)));
    let want = fp(&tests::test_engine_with_doc(thicker.clone()));
    e.undo.push(thicker);
    assert_eq!(fp(&e), want, "a thicker frame lays out again");
    assert_ne!(want, cold);
}

/// In a right-to-left table `left` is the START side of the table's and of
/// a cell's borders: it is drawn, and takes its room, on the right (checked
/// in Word's page rendering).
#[test]
fn the_left_border_of_a_right_to_left_table_is_on_the_right() {
    let frame = engine::CellBorders {
        left: stroke("single", 96),
        right: stroke("single", 8),
        ..Default::default()
    };
    let mut t = table(1, 0, Some(frame));
    t.props.bidi_visual = true;
    /* The first cell — the rightmost — names its own end (left) side. */
    t.rows[0].cells[0].props.borders = Some(engine::CellBorders {
        right: stroke("single", 24),
        ..Default::default()
    });
    let t = lay_out(t);
    let mut lines = Vec::new();
    layout::table_border_pieces(&t, [0.0, 0.0], layout::BorderUnits::screen(1.0), &mut |p| {
        let (l, _, r, _) = p.rect();
        lines.push([l, r]);
    });
    lines.sort_by(|a, b| a[0].total_cmp(&b[0]));
    assert_eq!(lines, [[-0.5, 0.5], [148.5, 151.5], [294.0, 306.0]]);
    let first = &t.rows[0].cells[0];
    assert_eq!(first.origin.x, 150.0, "column 1 is the rightmost");
    assert_eq!((first.padding_left, first.padding_right), (1.5, 6.0));
}
