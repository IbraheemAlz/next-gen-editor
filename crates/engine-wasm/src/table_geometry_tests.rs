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
