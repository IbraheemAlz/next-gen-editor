//! Issue #1062 — a row that differs from its table: its lines, its margins
//! and its place, laid out and hit where it is painted.

use super::*;
use format_docx::test_fixtures::row_exceptions_docx;

fn open() -> Engine {
    let doc = format_docx::read_docx(&row_exceptions_docx()).expect("read");
    crate::tests::test_engine_with_doc(doc.document)
}

fn tables(e: &Engine) -> Vec<TableBox> {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let blocks = pages.iter().flat_map(|p| &p.blocks);
    blocks.filter_map(LayoutBlock::as_table).cloned().collect()
}

#[test]
fn a_row_stands_where_it_says() {
    let e = open();
    let band = {
        let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
        pages[0].size.width - pages[0].margins.left - pages[0].margins.right
    };
    let tables = tables(&e);
    for (t, rtl) in tables.iter().zip([false, true]) {
        /* From the edge of the text area to the row's first and last line. */
        let sides = |row: usize| {
            let r = &t.rows[row];
            let x = t.placement_dx + r.origin.x;
            let left = r.cells.iter().map(|c| x + c.origin.x);
            let right = r.cells.iter().map(|c| x + c.origin.x + c.size.width);
            let left = left.fold(f32::INFINITY, f32::min);
            let right = band - right.fold(f32::NEG_INFINITY, f32::max);
            if rtl { (right, left) } else { (left, right) }
        };
        let plain = sides(0);
        assert_eq!(sides(1), plain, "lines and margins move nothing");
        assert_eq!(sides(5), plain);
        assert!((sides(2).0 - plain.0 - 72.0).abs() < 0.1, "rtl {rtl}");
        let (before, behind) = sides(3);
        assert!((before - behind).abs() < 0.1, "rtl {rtl}: in the middle");
        let (_, behind) = sides(4);
        assert!(behind.abs() < 6.0 && plain.1 > 150.0, "rtl {rtl}: {behind}");
    }
}

#[test]
fn a_row_has_its_own_lines_and_margins() {
    let e = open();
    let t = &tables(&e)[0];
    let text_at = |row: usize| t.rows[row].cells[0].padding_left;
    assert!((text_at(0) - 5.4).abs() < 0.01, "{}", text_at(0));
    assert!((text_at(1) - 20.0).abs() < 0.01, "{}", text_at(1));
    /* The horizontal line above each row, from side to side. */
    let units = layout::BorderUnits::layout(1.0);
    let mut lines = Vec::new();
    layout::table_border_pieces(t, [0.0, 0.0], units, &mut |piece| lines.push(piece));
    let blue = lines.iter().filter(|p| p.color == [0, 0, 255, 255]).count();
    let red = lines.iter().filter(|p| p.color == [255, 0, 0, 255]).count();
    assert!(blue > 0 && red > blue, "{blue} blue, {red} red");
}

#[test]
fn a_moved_row_is_hit_where_it_stands() {
    let e = open();
    let geom = e.document_geometry().expect("lines");
    for line in &geom {
        let Some(BridgePathStep::Cell { row, col }) = line.path.steps.get(1) else {
            continue;
        };
        let slot = &line.slots[0];
        let hit = hit_test_geom(&geom, slot.x + 0.5, line.baseline - 2.0);
        assert_eq!(hit.path, line.path, "row {row}, cell {col}");
    }
}
