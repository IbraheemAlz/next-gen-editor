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

/// What is drawn in a turned system on `page`: the clip and the system's
/// corner, both from the corner of the text area, its x axis times 85, and
/// the rectangles in it.
type Turned = ([f32; 4], [f32; 2], [f32; 2], Vec<[f32; 4]>);

fn turned(page: &PageBox) -> Vec<Turned> {
    use render::scene::DisplayCmd::*;
    let (x, y) = (f64::from(page.margins.left), f64::from(page.margins.top));
    let round = |v: f64| ((v * 100.0).round() / 100.0) as f32;
    let scene = render::scene::build_document_scene(std::slice::from_ref(page), 0.0);
    let mut out: Vec<Turned> = Vec::new();
    for w in scene.cmds.windows(2) {
        if let [PushClip { rect: r }, PushTransform(t)] = w {
            let [a, b, _, _, e, f] = t.as_coeffs();
            out.push((
                [r.x0 - x, r.y0 - y, r.x1 - x, r.y1 - y].map(round),
                [e - x, f - y].map(round),
                [a * 85.0, b * 85.0].map(round),
                Vec::new(),
            ));
        }
        if let [PushTransform(_), FillRect { rect, .. }] | [FillRect { rect, .. }, PopTransform] = w
        {
            let r = [rect.x0, rect.y0, rect.x1, rect.y1].map(round);
            let into = &mut out.last_mut().unwrap().3;
            if into.last() != Some(&r) {
                into.push(r);
            }
        }
    }
    out
}

/// Issue #988 — the lines across a cell end in its corners; a merged cell
/// has one through all its rows. Left and right are the page's, in a
/// right-to-left table too.
#[test]
fn lines_across_a_cell_go_from_corner_to_corner() {
    let first = [0.0, 0.0, 75.0, 40.0];
    let merged = [0.0, 40.0, 75.0, 80.0];
    let down = |clip: [f32; 4], lines: &[[f32; 4]]| -> Turned {
        (clip, [clip[0], clip[1]], [75.0, 40.0], lines.to_vec())
    };
    let up = |clip: [f32; 4], lines: &[[f32; 4]]| -> Turned {
        (clip, [clip[0], clip[3]], [75.0, -40.0], lines.to_vec())
    };
    let double = [[0.0, -1.5, 85.0, -0.5], [0.0, 0.5, 85.0, 1.5]];
    let want = |first: [f32; 4], merged: [f32; 4]| {
        vec![
            down(first, &[[0.0, -0.5, 85.0, 0.5]]),
            up(first, &[[0.0, -0.25, 85.0, 0.25]]),
            up(merged, &double),
        ]
    };
    let scale = 4.0;
    let at = |body: &str| {
        /* Four units a point: no line is thinner than a pixel. */
        let page = &pages_at(&open(&table_look_docx(body, "", 15)), scale)[0];
        let small = |v: &f32| (v / scale * 100.0).round() / 100.0;
        let lines = turned(page).into_iter().map(|(clip, corner, axis, rects)| {
            let rects = rects.iter().map(|r| r.each_ref().map(small)).collect();
            (
                clip.each_ref().map(small),
                corner.each_ref().map(small),
                axis,
                rects,
            )
        });
        lines.collect::<Vec<Turned>>()
    };
    assert_eq!(at(&crossed_cells_body(FIXED)), want(first, merged));
    /* Mirrored at the right margin: the cells swap places, not corners. */
    let right = |[x0, y0, x1, y1]: [f32; 4]| [x0 + 376.3, y0, x1 + 376.3, y1];
    let rtl = crossed_cells_body(&format!("<w:bidiVisual/>{FIXED}"));
    assert_eq!(at(&rtl), want(right(first), right(merged)));
}

/// Cells that stand apart have them inside their own boxes, and a page break
/// gives each part of a merged cell its own.
#[test]
fn lines_across_a_cell_end_at_its_box_and_at_a_page_break() {
    let across =
        "<w:tcPr><w:tcBorders><w:tl2br w:val=\"single\" w:sz=\"8\"/></w:tcBorders></w:tcPr>";
    let body = spaced_cells_body(FIXED, 1).replacen("<w:tcPr></w:tcPr>", across, 1);
    let lines = turned(&pages(&body)[0]);
    assert_eq!(lines.len(), 1);
    /* The box of `cells_that_stand_apart_have_a_box_each_inside_the_frame`. */
    assert_eq!(lines[0].0, [5.0, 5.0, 73.5, 19.0]);

    let merged = |n: usize| {
        let start = "<w:vMerge w:val=\"restart\"/>\
             <w:tcBorders><w:tl2br w:val=\"single\" w:sz=\"8\"/></w:tcBorders>";
        let tc_pr = if n == 1 { start } else { "<w:vMerge/>" };
        look_row("", &[look_cell(tc_pr, ""), look_cell("", &format!("b{n}"))])
    };
    let rows: Vec<String> = (1..=70).map(merged).collect();
    let pages = pages(&look_table(FIXED, &[1500, 1500], &rows));
    let parts: Vec<Vec<Turned>> = pages.iter().map(turned).collect();
    assert_eq!(parts.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1]);
    let boxes = [parts[0][0].0, parts[1][0].0];
    assert_eq!(boxes.map(|b| (b[0], b[1], b[2])), [(0.0, 0.0, 75.0); 2]);
    assert!(boxes[0][3] > 600.0 && boxes[1][3] > 100.0, "{boxes:?}");
}

/// The PDF draws them the same way: the cell's box as the clip, the system
/// turned along the diagonal (upwards on the page), one line in it.
#[test]
fn a_pdf_draws_the_lines_across_a_cell_too() {
    let e = open(&table_look_docx(&crossed_cells_body(FIXED), "", 15));
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::Plain) else {
        panic!("exports");
    };
    let page = format_pdf::test_support::content_streams(&bytes)
        .iter()
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .find(|s| s.contains("1 0 0 RG"))
        .expect("a red line");
    let red = &page[..page.find("1 0 0 RG").unwrap()];
    let turned: Vec<&str> = red.lines().rev().take(4).collect();
    let numbers =
        |line: &str| -> Vec<f32> { line.split(' ').filter_map(|v| v.parse().ok()).collect() };
    /* `x y 75 40 re W n`, then the matrix. */
    let matrix = numbers(turned[0]);
    let want = [75.0 / 85.0, -40.0 / 85.0, 40.0 / 85.0, 75.0 / 85.0];
    for (got, want) in matrix.iter().zip(want) {
        assert!((got - want).abs() < 1e-4, "{matrix:?}");
    }
    assert_eq!((turned[1], turned[2]), ("n", "W"));
    let clip = numbers(turned[3]);
    assert_eq!(clip[2..], [75.0, 40.0]);
    assert_eq!((matrix[4], matrix[5]), (clip[0], clip[1] + 40.0));
    let line = page.split("1 0 0 RG\n").nth(1).unwrap();
    assert!(
        line.starts_with("1 w\n0 0 m\n85 0 l\nS\nQ\n"),
        "{}",
        &line[..60]
    );
}

/// Issue #926 (Word's page: a 12 pt line, rows 24 pt apart with lines of 12
/// pt) — a border from a file is as thick as Word draws it, up to 12 pt.
#[test]
fn a_border_of_twelve_points_is_drawn_and_has_its_room() {
    let row = |t: &str| look_row("", &[look_cell("", t)]);
    let tbl_pr = format!("{FIXED}{}", look_borders(96, 96));
    let body = look_table(&tbl_pr, &[1500], &[row("a"), row("b")]);
    let page = &pages(&body)[0];
    assert_eq!(across(&ink(page, RED)), [(0.0, 12.0), (48.0, 60.0)]);
    assert_eq!(across(&ink(page, BLUE)), [(24.0, 36.0)]);
}

/// Issue #1020 — a page of wavy lines is cut into so many pieces and no more;
/// the rest are solid, and the paint says so.
#[test]
fn a_page_full_of_waves_is_drawn_and_reported() {
    let wave =
        "<w:tblBorders><w:insideH w:val=\"wave\" w:sz=\"6\" w:color=\"FF0000\"/></w:tblBorders>";
    let low = "<w:trHeight w:val=\"40\" w:hRule=\"exact\"/>";
    let rows = vec![look_row(low, &[look_cell("", "")]); 300];
    let body = look_table(&format!("{FIXED}{wave}"), &[9000], &rows);
    let mut engine = open(&table_look_docx(&body, "", 15));
    let (pages, ..) = engine.build_pages(1.0, false, None).expect("layout");
    let scene = render::scene::build_document_scene(&pages, 0.0);
    let lines = ink(&pages[0], RED);
    let solid = lines.iter().filter(|r| r[2] - r[0] > 400.0).count();
    /* 450 pt in steps of half a point. */
    assert_eq!(lines.len() - solid, (299 - solid) * 900);
    assert!(solid > 50 && scene.cmds.len() < 201_000, "{solid}");

    let rect = BridgeRect {
        x: 0.0,
        y: 0.0,
        w: 595.0,
        h: 842.0,
    };
    let Event::Painted {
        layout_degraded, ..
    } = engine.do_request_paint(rect, None)
    else {
        panic!("not painted");
    };
    let capped = LayoutDegraded {
        reason: LayoutDegradeReason::BorderPatternCapped,
        page: Some(0),
    };
    assert_eq!(layout_degraded, [capped]);
}
