//! The lines and fills of a table as the painters draw them, in points from
//! the table's corner (`.claude/rules/tables.md`).

use crate::table_geometry_tests::{open, pages_at};
use crate::*;
use format_docx::test_fixtures::*;

const RED: [u8; 4] = [0xFF, 0, 0, 0xFF];
const BLUE: [u8; 4] = [0, 0, 0xFF, 0xFF];

/// The filled rectangles of colour `rgba` on `page`, from the corner of the
/// text area: a line is one of them, or a few.
fn ink(page: &PageBox, rgba: [u8; 4]) -> Vec<[f32; 4]> {
    let (x, y) = (f64::from(page.margins.left), f64::from(page.margins.top));
    let round = |v: f64| ((v * 100.0).round() / 100.0) as f32;
    let scene = render::scene::build_document_scene(std::slice::from_ref(page), 0.0);
    let rects = scene.cmds.iter().filter_map(|c| match c {
        render::scene::DisplayCmd::FillRect { rect, paint }
            if paint.solid_rgba8() == Some(rgba) =>
        {
            Some([rect.x0 - x, rect.y0 - y, rect.x1 - x, rect.y1 - y].map(round))
        }
        _ => None,
    });
    rects.collect()
}

fn pages(body: &str) -> Vec<PageBox> {
    pages_at(&open(&table_look_docx(body, "", 15)), 1.0)
}

const FIXED: &str = "<w:tblLayout w:type=\"fixed\"/>";

/// Issue #877 — a frame of the table's outer borders and, in every cell, a
/// box of its inner ones; the fill stays inside the cell's box.
#[test]
fn cells_that_stand_apart_have_a_box_each_inside_the_frame() {
    let shaded = "<w:tcPr><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"00FF00\"/></w:tcPr>";
    let body = spaced_cells_body(FIXED, 3).replacen("<w:tcPr></w:tcPr>", shaded, 1);
    let page = &pages(&body)[0];
    /* The grid begins half a line inside the margin. */
    assert_eq!(
        ink(page, RED),
        [
            [0.0, 0.0, 151.0, 1.0],
            [0.0, 0.0, 1.0, 60.0],
            [150.0, 0.0, 151.0, 60.0],
            [0.0, 59.0, 151.0, 60.0],
        ]
    );
    let blue = ink(page, BLUE);
    assert_eq!(blue.len(), 4 * 6);
    assert_eq!(
        blue[..4],
        [
            [5.0, 5.0, 73.5, 6.0],
            [5.0, 5.0, 6.0, 19.0],
            [72.5, 5.0, 73.5, 19.0],
            [5.0, 18.0, 73.5, 19.0],
        ]
    );
    assert_eq!(ink(page, [0, 0xFF, 0, 0xFF]), [[5.0, 5.0, 73.5, 19.0]]);
}

/// The lines that run across in `rects`, top to bottom: `(top, bottom)`.
fn across(rects: &[[f32; 4]]) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = rects
        .iter()
        .filter(|r| r[2] - r[0] > r[3] - r[1])
        .map(|r| (r[1], r[3]))
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.dedup();
    out
}

/// Two 75 pt columns and `rows` rows, 3 pt red lines around and 1 pt blue
/// ones inside, the first row with the properties `first`.
fn ruled(rows: usize, first: &str) -> String {
    let row = |n: usize| {
        let tr_pr = if n == 1 { first } else { "" };
        look_row(
            tr_pr,
            &[look_cell("", &format!("a{n}")), look_cell("", "b")],
        )
    };
    let rows: Vec<String> = (1..=rows).map(row).collect();
    let tbl_pr = format!("{FIXED}{}{LOOK_MARGINS}", look_borders(24, 8));
    look_table(&tbl_pr, &[1500, 1500], &rows)
}

/// Issue #923 (Word's page, probe `nge-5-breaks` T1) — cut by the page, a
/// table closes with its outer bottom border and goes on with its outer top
/// border, each with its room.
#[test]
fn a_page_break_closes_and_opens_a_table_with_its_outer_borders() {
    let pages = pages(&ruled(70, ""));
    assert_eq!(pages.len(), 2);
    /* 15 + 52 x 13 pt and the closing line; the next row needs 13. */
    assert_eq!(across(&ink(&pages[0], RED)), [(0.0, 3.0), (691.0, 694.0)]);
    assert_eq!(across(&ink(&pages[1], RED)), [(0.0, 3.0), (223.0, 226.0)]);
    let inner = across(&ink(&pages[0], BLUE));
    assert_eq!(inner.len(), 52);
    assert_eq!([inner[0], inner[51]], [(15.0, 16.0), (678.0, 679.0)]);
    assert_eq!(across(&ink(&pages[1], BLUE)).len(), 16);
}

/// Under a repeated header row the line between two rows stays, and a cell's
/// own border is its own at the cut.
#[test]
fn a_page_break_keeps_the_header_row_and_a_cells_own_border() {
    let green = "<w:tcPr><w:tcBorders><w:bottom w:val=\"single\" w:sz=\"16\" \
         w:color=\"00FF00\"/></w:tcBorders></w:tcPr>";
    let body = ruled(70, "<w:tblHeader/>");
    /* The first cell of the last row above the break. */
    let cell = "<w:tc><w:tcPr></w:tcPr><w:p><w:r><w:t xml:space=\"preserve\">a53<";
    let body = body.replacen(cell, &cell.replacen("<w:tcPr></w:tcPr>", green, 1), 1);
    let pages = pages(&body);
    let red = across(&ink(&pages[0], RED));
    let green = across(&ink(&pages[0], [0, 0xFF, 0, 0xFF]));
    assert_eq!(red.first(), Some(&(0.0, 3.0)));
    /* Side by side in the room of the thicker one, from its top. */
    assert_eq!(green, [(691.0, 693.0)]);
    assert_eq!(red.last(), Some(&(691.0, 694.0)));
    /* The header row, then a blue line. */
    let below = across(&ink(&pages[1], RED));
    assert_eq!(below[0], (0.0, 3.0));
    assert_eq!(across(&ink(&pages[1], BLUE))[0], (15.0, 16.0));
}

/// A merged cell cut by the page goes on below with the look of the cell
/// that starts the merge.
#[test]
fn a_merged_cell_keeps_its_look_below_a_page_break() {
    let merged = |n: usize, tc_pr: &str| {
        let cells = [look_cell(tc_pr, ""), look_cell("", &format!("b{n}"))];
        look_row("", &cells)
    };
    let start = "<w:vMerge w:val=\"restart\"/>\
         <w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"00FF00\"/>";
    let rows: Vec<String> = (0..70)
        .map(|n| merged(n, if n == 0 { start } else { "<w:vMerge/>" }))
        .collect();
    let tbl_pr = format!("{FIXED}{}{LOOK_MARGINS}", look_borders(24, 8));
    let pages = pages(&look_table(&tbl_pr, &[1500, 1500], &rows));
    let fills: Vec<Vec<[f32; 4]>> = pages.iter().map(|p| ink(p, [0, 0xFF, 0, 0xFF])).collect();
    assert_eq!(
        fills,
        [[[1.5, 0.0, 76.5, 694.0]], [[1.5, 0.0, 76.5, 226.0]]]
    );
    for page in &pages {
        let lines = ink(page, RED);
        let (bottom, _) = *across(&lines).last().unwrap();
        assert!(lines.contains(&[0.0, 3.0, 3.0, bottom]), "{lines:?}");
    }
}

/// The PDF draws the same lines: red ones at the top and the bottom of both
/// pages.
#[test]
fn a_pdf_closes_and_opens_a_table_at_a_page_break_too() {
    let e = open(&table_look_docx(&ruled(70, ""), "", 15));
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::Plain) else {
        panic!("exports");
    };
    let pages: Vec<String> = format_pdf::test_support::content_streams(&bytes)
        .iter()
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .filter(|s| s.contains("1 0 0 RG"))
        .collect();
    assert_eq!(pages.len(), 2);
    for page in pages {
        let red = page.split("1 0 0 RG\n").nth(1).unwrap();
        let path = &red[..red.find("\nS").unwrap()];
        /* One path of four lines: the sides, the top and the bottom one. */
        assert!(path.contains("3 w"), "{path}");
        assert!(path.matches(" m\n").count() >= 4, "{path}");
    }
}
