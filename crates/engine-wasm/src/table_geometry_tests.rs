//! Where a table, its columns and its cells stand, in points, against what
//! Word prints (`.claude/rules/tables.md`). Every document has lines of
//! 12 pt without spacing, so each number says what it measures.

use crate::story_tab_tests::engine_with;
use crate::*;
use format_docx::test_fixtures::*;

pub(crate) fn open(bytes: &[u8]) -> Engine {
    let mut e = engine_with(DocumentTree::from_text(""));
    let evt = e.load_docx_bytes(bytes, "OpenDocument", None);
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    e
}

pub(crate) fn pages_at(e: &Engine, scale: f32) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(scale, false, None).expect("lays out");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

pub(crate) fn tables(pages: &[PageBox]) -> Vec<&TableBox> {
    pages
        .iter()
        .flat_map(|p| p.blocks.iter().filter_map(LayoutBlock::as_table))
        .collect()
}

/// The first table of `body`, saved by Word 2013 or later.
fn table(body: &str) -> TableBox {
    let e = open(&table_look_docx(body, "", 15));
    tables(&pages_at(&e, 1.0))[0].clone()
}

/// `(x, width)` of every cell of every row, in points from the table's left
/// edge.
fn cells(t: &TableBox) -> Vec<Vec<(f32, f32)>> {
    let round = |v: f32| (v * 100.0).round() / 100.0;
    t.rows
        .iter()
        .map(|r| {
            let cells = r.cells.iter();
            cells
                .map(|c| (round(c.origin.x), round(c.size.width)))
                .collect()
        })
        .collect()
}

const FIXED: &str = "<w:tblLayout w:type=\"fixed\"/>";

/// Issue #986 — a row that begins further in stands on its own columns.
#[test]
fn a_row_begins_behind_the_columns_it_skips() {
    let want = [
        vec![(0.0, 100.0), (100.0, 150.0), (250.0, 200.0)],
        vec![(100.0, 150.0), (250.0, 200.0)],
        vec![(0.0, 100.0), (100.0, 150.0)],
    ];
    for layout in [FIXED, "<w:tblW w:w=\"9000\" w:type=\"dxa\"/>", ""] {
        assert_eq!(
            cells(&table(&skipped_columns_body(layout))),
            want,
            "{layout}"
        );
    }
    /* Right to left the skipped columns are on the other side. */
    let mirrored = want.map(|row| -> Vec<(f32, f32)> {
        row.into_iter().map(|(x, w)| (450.0 - x - w, w)).collect()
    });
    let rtl = table(&skipped_columns_body(&format!("<w:bidiVisual/>{FIXED}")));
    assert_eq!(cells(&rtl), mirrored);
}

/// The width a row states for its skipped columns counts like a cell's when
/// the grid says nothing about them.
#[test]
fn the_skipped_columns_are_as_wide_as_the_row_says() {
    let cell =
        |w: i32, text: &str| look_cell(&format!("<w:tcW w:w=\"{w}\" w:type=\"dxa\"/>"), text);
    let body = look_table(
        "",
        &[],
        &[
            look_row(
                "<w:gridBefore w:val=\"1\"/><w:wBefore w:w=\"1000\" w:type=\"dxa\"/>",
                &[cell(3000, "b1")],
            ),
            look_row(
                "<w:gridBefore w:val=\"1\"/><w:wBefore w:w=\"1000\" w:type=\"dxa\"/>",
                &[cell(3000, "b2")],
            ),
        ],
    );
    assert_eq!(cells(&table(&body)), [[(50.0, 150.0)], [(50.0, 150.0)]]);
}

/// The first line of such a row stands on its first cell, and only a row
/// that begins with the table reaches the table's side.
#[test]
fn a_row_that_begins_further_in_has_its_own_first_line() {
    let borders = "<w:tblBorders><w:left w:val=\"single\" w:sz=\"24\" w:color=\"FF0000\"/>\
         <w:insideV w:val=\"single\" w:sz=\"8\" w:color=\"0000FF\"/></w:tblBorders>";
    let t = table(&skipped_columns_body(&format!("{FIXED}{borders}")));
    let red = Some([0xFF, 0, 0, 0xFF]);
    let left = |r: usize| t.rows[r].cells[0].borders.left.as_ref().unwrap().color;
    assert_eq!([left(0), left(1), left(2)], [red; 3]);
    /* The outer edge of the 3 pt line stands at the margin. */
    assert_eq!(t.placement_dx, 1.5);
}

/// PDF/UA wants every row of a table as wide as the table: an empty cell
/// stands for the columns a row skips.
#[test]
fn a_tagged_pdf_has_a_cell_for_skipped_columns() {
    let e = open(&table_look_docx(&skipped_columns_body(FIXED), "", 15));
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::Ua1) else {
        panic!("exports");
    };
    let pdf = format_pdf::test_support::searchable_text(&bytes);
    assert_eq!(pdf.matches("/S /TR").count(), 3);
    assert_eq!(pdf.matches("/S /TD").count(), 9, "3 columns in 3 rows");
}

fn heights(t: &TableBox) -> Vec<f32> {
    t.rows.iter().map(|r| r.size.height).collect()
}

/// `[x0, y0, x1, y1]` of every cell's own box, from the table's corner.
fn frames(t: &TableBox) -> Vec<Vec<[f32; 4]>> {
    let round = |v: f32| (v * 100.0).round() / 100.0;
    let frame = |r: &TableRowBox, c: &TableCellBox| {
        let (at, size) = c.frame();
        let (x, y) = (r.origin.x + at.x, r.origin.y + at.y);
        [x, y, x + size.width, y + size.height].map(round)
    };
    t.rows
        .iter()
        .map(|r| r.cells.iter().map(|c| frame(r, c)).collect())
        .collect()
}

/// Where the text of a cell begins, from the table's corner.
fn text_at(t: &TableBox, row: usize, cell: usize) -> [f32; 2] {
    let (r, c) = (&t.rows[row], &t.rows[row].cells[cell]);
    let p = c.content[0].as_paragraph().expect("a paragraph");
    let line = p.origin.y + p.lines[0].origin.y;
    [
        r.origin.x + c.origin.x + c.padding_left + p.origin.x,
        r.origin.y + c.origin.y + c.padding_top + line,
    ]
    .map(|v| (v * 100.0).round() / 100.0)
}

/// Issue #877 — cells that stand apart, in Word's measures (probe
/// `nge-14-table-geometry` G15): every cell keeps the 2 pt from the edges of
/// its place in the grid and 4 pt from the frame, whose side lines are
/// centred on the outer grid lines; a cell's line stands inside its box.
#[test]
fn cells_stand_apart_by_the_cell_spacing() {
    let t = table(&spaced_cells_body(FIXED, 3));
    assert_eq!(t.placement_dx, 0.5, "the frame's outer edge at the margin");
    assert_eq!(heights(&t), [21.0, 18.0, 21.0]);
    assert_eq!(t.size.height, 60.0);
    let row = |y: f32| vec![[4.5, y, 73.0, y + 14.0], [77.0, y, 145.5, y + 14.0]];
    assert_eq!(frames(&t), [row(5.0), row(23.0), row(41.0)]);
    assert_eq!(text_at(&t, 0, 0), [9.9, 6.0]);
    assert_eq!(text_at(&t, 1, 1), [82.4, 24.0]);
    /* Right to left the same, mirrored. */
    let rtl = table(&spaced_cells_body(&format!("<w:bidiVisual/>{FIXED}"), 3));
    let mirrored = |y: f32| vec![[77.0, y, 145.5, y + 14.0], [4.5, y, 73.0, y + 14.0]];
    assert_eq!(
        frames(&rtl),
        [mirrored(5.0), mirrored(23.0), mirrored(41.0)]
    );
}

/// The spacing is part of the table's layout key: a table laid out again
/// with another one does not come out of the cache.
#[test]
fn the_cell_spacing_is_a_layout_input() {
    let mut e = open(&table_look_docx(&spaced_cells_body(FIXED, 3), "", 15));
    let height = |e: &Engine| tables(&pages_at(e, 1.0))[0].size.height;
    assert_eq!([height(&e), height(&e)], [60.0; 2]);
    let mut set = |spacing: Option<i32>, row: Option<i32>| {
        let mut doc = e.undo.current().clone();
        let engine::Block::Table(t) = doc.blocks.get_mut(0).unwrap() else {
            panic!("a table");
        };
        t.props.cell_spacing = spacing.map(engine::CellWidth::Dxa);
        t.rows[1].props.cell_spacing = row.map(engine::CellWidth::Dxa);
        t.dirty = true;
        e.undo.push(doc);
        height(&e)
    };
    assert_eq!(set(Some(80), None), 2.0 + 3.0 * 14.0 + 8.0 * 4.0);
    /* A row can ask for a spacing of its own, also when its table has none:
    its cells stand apart then, like the others at no distance. */
    assert_eq!(set(None, Some(40)), 14.0 + 18.0 + 14.0 + 2.0);
    assert_eq!(set(None, None), 3.0 * 13.0 + 1.0, "shared lines again");
}

/// A page break between such rows closes the frame above it and opens it
/// below; a repeated header row stands under the frame with the next row
/// right behind it.
#[test]
fn the_frame_closes_and_opens_at_a_page_break() {
    let parts = |header: &str| -> Vec<Vec<f32>> {
        let body = spaced_cells_body(FIXED, 60).replacen("<w:tr>", &format!("<w:tr>{header}"), 1);
        let e = open(&table_look_docx(&body, "", 15));
        tables(&pages_at(&e, 1.0))
            .into_iter()
            .map(heights)
            .collect()
    };
    for header in ["", "<w:trPr><w:tblHeader/></w:trPr>"] {
        let parts = parts(header);
        assert_eq!(parts.len(), 2);
        for rows in &parts {
            let (first, rest) = rows.split_first().unwrap();
            let (last, inner) = rest.split_last().unwrap();
            assert_eq!([*first, *last], [21.0; 2], "the frame's room");
            assert!(inner.iter().all(|h| *h == 18.0));
        }
    }
}
