//! Issue #185 — a table with a place of its own (`<w:tblpPr>`): where it
//! stands, the text beside it, the page it goes to, and the caret in it. Read
//! from files, laid out and edited by real commands.

use super::*;

/// A page of 594 x 841.9 pt with margins of 72.
const PAGE: &str = r#"<w:sectPr><w:pgSz w:w="11880" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>"#;

fn open(body: &str) -> Engine {
    let docx = format_docx::test_fixtures::docx_with_body(&format!("{body}{PAGE}"));
    crate::tests::test_engine_with_doc(format_docx::read_docx(&docx).expect("read").document)
}

const WORDS: &str = "The quick brown fox jumps over the lazy dog near the river bank. ";

fn paragraph(text: &str) -> String {
    format!(r#"<w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

fn long(n: usize) -> String {
    paragraph(&WORDS.repeat(n))
}

/// A table of `rows` rows and two columns of 100 pt, no cell margins; the text
/// of a cell says where it is.
fn table(place: &str, more: &str, rows: usize) -> String {
    let cell = |r: usize, c: usize| {
        format!(
            r#"<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr>{}</w:tc>"#,
            paragraph(&format!("r{r}c{c}"))
        )
    };
    let rows: String = (0..rows)
        .map(|r| format!("<w:tr>{}{}</w:tr>", cell(r, 0), cell(r, 1)))
        .collect();
    format!(
        concat!(
            r#"<w:tbl><w:tblPr>{}{}<w:tblW w:w="4000" w:type="dxa"/><w:tblLayout w:type="fixed"/>"#,
            r#"<w:tblCellMar><w:left w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar>"#,
            r#"</w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>{}</w:tbl>"#
        ),
        place, more, rows
    )
}

fn placed(attrs: &str) -> String {
    format!("<w:tblpPr {attrs}/>")
}

fn pages_of(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("lays out");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

/// `[x0, y0, x1, y1]` of the tables of a page, page-relative.
fn tables(page: &PageBox) -> Vec<[f32; 4]> {
    let tables = page.blocks.iter().filter_map(LayoutBlock::as_table);
    tables
        .map(|t| {
            let x = page.margins.left + t.origin.x;
            let y = page.margins.top + t.origin.y;
            [x, y, x + t.size.width, y + t.size.height]
        })
        .collect()
}

/// `[x0, y0, x1, y1]` of the lines of a page's paragraphs.
fn lines(page: &PageBox) -> Vec<[f32; 4]> {
    let paragraphs = page.blocks.iter().filter_map(LayoutBlock::as_paragraph);
    paragraphs
        .flat_map(|p| {
            let x = page.margins.left + p.origin.x;
            let y = page.margins.top + p.origin.y;
            p.lines.iter().map(move |l| {
                let (x, y) = (x + l.origin.x, y + l.origin.y);
                [x, y, x + l.width, y + l.height]
            })
        })
        .collect()
}

#[track_caller]
fn near(is: f32, want: f32) {
    assert!((is - want).abs() < 0.6, "{is}, not {want}");
}

/// No line of the page stands over `room`, and lines stand beside it.
#[track_caller]
fn text_runs_around(page: &PageBox, room: [f32; 4]) {
    let [x0, y0, x1, y1] = room;
    let level = |l: &&[f32; 4]| l[1] < y1 - 0.5 && y0 + 0.5 < l[3];
    let all = lines(page);
    let beside: Vec<_> = all.iter().filter(level).collect();
    assert!(!beside.is_empty(), "no text beside {room:?}");
    /* The space a line ends with hangs over its end. */
    let space = 4.0;
    for l in beside {
        assert!(
            l[2] <= x0 + space || l[0] >= x1 - 0.5,
            "{l:?} over {room:?}"
        );
    }
}

#[test]
fn a_place_on_the_page_is_kept_and_the_text_runs_beside_it() {
    let place = placed(concat!(
        r#"w:leftFromText="180" w:rightFromText="180" w:topFromText="100" w:bottomFromText="100" "#,
        r#"w:vertAnchor="page" w:horzAnchor="page" w:tblpX="3600" w:tblpY="3000""#
    ));
    let body = format!("{}{}{}", long(3), table(&place, "", 4), long(30));
    let e = open(&body);
    let page = &pages_of(&e)[0];
    let at = tables(page)[0];
    near(at[0], 180.0);
    near(at[1], 150.0);
    near(at[2], 380.0);
    text_runs_around(page, [at[0] - 9.0, at[1] - 5.0, at[2] + 9.0, at[3] + 5.0]);
    /* Text stands on both sides, and what is not beside it is as wide as the
    page. */
    let level = lines(page)
        .into_iter()
        .filter(|l| l[1] > at[1] && l[3] < at[3]);
    let (left, right): (Vec<_>, Vec<_>) = level.partition(|l| l[0] < at[0]);
    assert!(!left.is_empty() && !right.is_empty());
    let plain = open(&format!("{}{}", long(3), long(30)));
    let first = |p: &PageBox| lines(p)[0];
    assert_eq!(first(page), first(&pages_of(&plain)[0]));
}

#[test]
fn it_takes_no_room_in_the_flow() {
    /* Beside nothing: in the bottom margin's corner of the text there is none
    on a page with two short paragraphs. */
    let place = placed(
        r#"w:vertAnchor="margin" w:horzAnchor="margin" w:tblpXSpec="right" w:tblpYSpec="bottom""#,
    );
    let body = format!(
        "{}{}{}",
        paragraph("above"),
        table(&place, "", 2),
        paragraph("below")
    );
    let with = &pages_of(&open(&body))[0];
    let without = &pages_of(&open(&format!(
        "{}{}",
        paragraph("above"),
        paragraph("below")
    )))[0];
    assert_eq!(lines(with), lines(without));
    let at = tables(with)[0];
    near(at[2], with.size.width - with.margins.right);
    near(at[3], with.size.height - with.margins.bottom);
}

#[test]
fn keywords_say_where_from_the_left_and_the_top() {
    let x = |spec: &str| {
        let place = placed(&format!(
            r#"w:vertAnchor="page" w:horzAnchor="margin" w:tblpXSpec="{spec}" w:tblpY="4000""#
        ));
        let page = pages_of(&open(&format!("{}{}", table(&place, "", 2), long(30)))).remove(0);
        tables(&page)[0][0]
    };
    near(x("left"), 72.0);
    near(x("center"), 72.0 + 125.0);
    near(x("right"), 72.0 + 250.0);
    let y = |spec: &str| {
        let place = placed(&format!(
            r#"w:vertAnchor="page" w:horzAnchor="page" w:tblpX="3000" w:tblpYSpec="{spec}""#
        ));
        let page = pages_of(&open(&format!("{}{}", table(&place, "", 2), long(30)))).remove(0);
        (tables(&page)[0], page.size.height)
    };
    near(y("top").0[1], 0.0);
    let (middle, height) = y("center");
    near((middle[1] + middle[3]) / 2.0, height / 2.0);
    let (last, height) = y("bottom");
    near(last[3], height);
}

#[test]
fn one_measured_from_the_text_goes_with_the_paragraph_behind_it() {
    let place = placed(
        r#"w:leftFromText="180" w:rightFromText="180" w:vertAnchor="text" w:horzAnchor="margin" w:tblpXSpec="right" w:tblpY="400""#,
    );
    for above in [1, 6, 12] {
        let body = format!("{}{}{}", long(above), table(&place, "", 3), long(12));
        let page = &pages_of(&open(&body))[0];
        let at = tables(page)[0];
        let blocks: Vec<_> = page.blocks.iter().collect();
        assert!(
            blocks[1].as_table().is_some(),
            "right in front of its paragraph"
        );
        let anchor = page.margins.top + blocks[2].origin().y;
        near(at[1], anchor + 20.0);
        near(at[2], page.size.width - page.margins.right);
        text_runs_around(page, [at[0] - 9.0, at[1], at[2], at[3]]);
        /* The paragraph begins above the table, over the whole width. */
        let first = blocks[2].as_paragraph().expect("the paragraph").lines[0].width;
        assert!(first > 380.0, "{first}");
    }
}

/// A table with no room under its paragraph on this page goes to the next one
/// with it, whole.
#[test]
fn it_goes_to_the_next_page_whole() {
    let place = placed(r#"w:vertAnchor="text" w:horzAnchor="text" w:tblpX="100" w:tblpY="1""#);
    let mut moved = 0;
    for above in (0..60).step_by(4) {
        let body = format!(
            "{}{}{}",
            paragraph("line").repeat(above),
            table(&place, "", 9),
            long(12)
        );
        let e = open(&body);
        let pages = pages_of(&e);
        let on: Vec<usize> = pages
            .iter()
            .enumerate()
            .filter(|(_, p)| !tables(p).is_empty())
            .map(|(i, _)| i)
            .collect();
        assert_eq!(on.len(), 1, "{above}: one page has it");
        let page = &pages[on[0]];
        let at = tables(page)[0];
        assert!(
            at[3] <= page.size.height - page.margins.bottom + 0.5,
            "{above}: {at:?}"
        );
        let rows = page.blocks.iter().filter_map(LayoutBlock::as_table);
        assert_eq!(rows.map(|t| t.rows.len()).sum::<usize>(), 9);
        text_runs_around(page, at);
        moved += on[0];
    }
    assert!(moved > 0, "some of them did not fit");
}

/// What cannot stand beside text is in the flow as if the file said nothing of
/// a place: the same boxes.
#[test]
fn what_cannot_stand_beside_text_stands_in_the_flow() {
    let place = placed(r#"w:vertAnchor="text" w:horzAnchor="margin" w:tblpX="1000" w:tblpY="100""#);
    let same = |body: &dyn Fn(&str) -> String, what: &str| {
        let (with, without) = (body(&place), body(""));
        assert_eq!(pages_of(&open(&with)), pages_of(&open(&without)), "{what}");
    };
    same(
        &|p| format!("{}{}{}", long(2), table(p, "", 80), long(3)),
        "higher than a page",
    );
    same(
        &|p| {
            format!(
                "{}{}{}{}",
                long(2),
                table(p, "", 2),
                table("", "", 2),
                long(3)
            )
        },
        "in front of a table",
    );
    let inline =
        placed(r#"w:vertAnchor="page" w:horzAnchor="margin" w:tblpX="1000" w:tblpYSpec="inline""#);
    let body = |p: &str| format!("{}{}{}", long(2), table(p, "", 3), long(3));
    assert_eq!(pages_of(&open(&body(&inline))), pages_of(&open(&body(""))));
}

#[test]
fn tables_that_may_not_overlap_stand_below_each_other() {
    let place = placed(r#"w:vertAnchor="page" w:horzAnchor="page" w:tblpX="3000" w:tblpY="3000""#);
    let apart = r#"<w:tblOverlap w:val="never"/>"#;
    let at = |second: &str| {
        let body = format!(
            "{}{}{}",
            table(&place, "", 3),
            table(&place, second, 2),
            long(30)
        );
        let page = pages_of(&open(&body)).remove(0);
        let t = tables(&page);
        assert_eq!(t.len(), 2);
        text_runs_around(&page, t[0]);
        text_runs_around(&page, t[1]);
        (t[0], t[1])
    };
    let (a, b) = at("");
    near(b[1], a[1]);
    let (a, b) = at(apart);
    near(b[1], a[3]);
}

/// A table almost as wide as the text, at the top of the paragraph behind it.
fn wide(rows: usize) -> String {
    let place = placed(concat!(
        r#"w:leftFromText="180" w:rightFromText="180" w:vertAnchor="text" "#,
        r#"w:horzAnchor="margin" w:tblpXSpec="center" w:tblpY="1""#
    ));
    let narrow = table(&place, "", rows);
    let cells = narrow.replace(r#""2000""#, r#""4500""#);
    cells.replace(r#""4000""#, r#""9000""#)
}

/// A form of many files: tables as wide as the text, an empty paragraph behind
/// each. The empty line finds no room beside its table and goes below it, and
/// the next table with it.
#[test]
fn an_empty_paragraph_goes_below_a_table_as_wide_as_the_text() {
    for bidi in ["", "<w:pPr><w:bidi/></w:pPr>"] {
        let empty = format!("<w:p>{bidi}</w:p>");
        let body = format!("{}{empty}{}{empty}{}", wide(3), wide(2), paragraph("below"));
        let page = pages_of(&open(&body)).remove(0);
        let t = tables(&page);
        assert_eq!(t.len(), 2);
        let l = lines(&page);
        assert!(l[0][1] >= t[0][3] - 0.5, "the first empty line {l:?} {t:?}");
        assert!(t[1][1] >= l[0][1] - 0.5, "the second table {l:?} {t:?}");
        assert!(
            l[1][1] >= t[1][3] - 0.5,
            "the second empty line {l:?} {t:?}"
        );
        assert!(l[2][1] >= l[1][3] - 0.5, "the text {l:?} {t:?}");
    }
    /* Beside a narrow one it stays, next to it. */
    let place = placed(r#"w:vertAnchor="text" w:horzAnchor="margin" w:tblpY="1""#);
    let body = format!("{}<w:p/>{}", table(&place, "", 3), paragraph("below"));
    let page = pages_of(&open(&body)).remove(0);
    let (t, l) = (tables(&page)[0], lines(&page));
    near(l[0][1], t[1]);
    assert!(l[0][2] <= t[0] || l[0][0] >= t[2], "{l:?} {t:?}");
}

/// A long form of them comes to rest: none is held, none lies over another,
/// and they stand in their order.
#[test]
fn a_long_form_of_tables_comes_to_rest() {
    let mut body = paragraph("a form");
    for i in 0..40 {
        body += &wide(1 + i % 5);
        body += if i % 7 == 6 { "<w:p/><w:p/>" } else { "<w:p/>" };
    }
    let pages = pages_of(&open(&body));
    let all: Vec<_> = pages.iter().map(tables).collect();
    for t in &all {
        assert!(t.windows(2).all(|t| t[1][1] >= t[0][3]), "{t:?}");
    }
    assert_eq!(all.concat().len(), 40);
    assert!(pages.len() > 2, "{}", pages.len());
}

/// A table of the flow begins below one it would lie over.
#[test]
fn a_table_in_the_flow_begins_below_it() {
    let place =
        placed(r#"w:vertAnchor="text" w:horzAnchor="margin" w:tblpXSpec="left" w:tblpY="1""#);
    let body = format!(
        "{}{}{}{}",
        table(&place, "", 6),
        paragraph("short"),
        table("", "", 2),
        paragraph("end")
    );
    let page = pages_of(&open(&body)).remove(0);
    let t = tables(&page);
    assert!(t[1][1] >= t[0][3] - 0.5, "{t:?}");
}

/// The place a table takes from the text moves the text it is measured from:
/// whatever the layout does then, it ends and shows every row once.
#[test]
fn a_layout_that_finds_no_rest_ends() {
    for y in [-6000, -2000, -400, 0, 400, 2000, 9000, 31000] {
        for above in [0, 3, 9, 14] {
            let place = placed(&format!(
                r#"w:leftFromText="140" w:rightFromText="140" w:vertAnchor="text" w:horzAnchor="text" w:tblpX="2000" w:tblpY="{y}""#
            ));
            let body = format!(
                "{}{}{}{}{}",
                long(above),
                table(&place, "", 12),
                long(4),
                table(&place, r#"<w:tblOverlap w:val="never"/>"#, 12),
                long(9)
            );
            let e = open(&body);
            let (pages, ..) = e.build_pages(1.0, false, None).expect("lays out");
            let rows = pages
                .iter()
                .flat_map(|p| p.blocks.iter().filter_map(LayoutBlock::as_table))
                .map(|t| t.rows.len());
            assert_eq!(rows.sum::<usize>(), 24, "y {y}, {above} above");
            assert!(pages.len() < 9, "y {y}, {above} above: {}", pages.len());
        }
    }
}

/* ---------------- the caret, clicks, a save, a PDF ---------------- */

use crate::vertical_walk_tests::{apply, park, selected, step};

/// Above, a table at the right margin, 20 pt under the top of the paragraph
/// behind it, and that one.
fn beside_the_right_margin() -> String {
    let place = placed(
        r#"w:leftFromText="180" w:rightFromText="180" w:vertAnchor="text" w:horzAnchor="margin" w:tblpXSpec="right" w:tblpY="400""#,
    );
    format!("{}{}{}", long(3), table(&place, "", 5), long(14))
}

fn at(steps: &[u32], offset: u32) -> BridgeLogicalPos {
    let mut path = vec![BridgePathStep::Block { idx: steps[0] }];
    if let [_, row, col, ..] = *steps {
        path.push(BridgePathStep::Cell { row, col });
        path.push(BridgePathStep::Block { idx: 0 });
    }
    BridgeLogicalPos {
        path: BridgeBlockPath { steps: path },
        offset,
    }
}

/// The block of the document a place is in, and the cell.
fn place(pos: &BridgeLogicalPos) -> (u32, Option<(u32, u32)>) {
    let block = match pos.path.steps[0] {
        BridgePathStep::Block { idx } => idx,
        ref other => panic!("{other:?}"),
    };
    let cell = match pos.path.steps.get(1) {
        Some(&BridgePathStep::Cell { row, col }) => Some((row, col)),
        _ => None,
    };
    (block, cell)
}

/// Click at a place of [`pages_of`], which is laid out in points.
fn click(e: &mut Engine, x: f32, y: f32) -> (u32, Option<(u32, u32)>) {
    let s = e.scale();
    let press = Command::PlaceCaretAtPoint {
        page: 0,
        at: BridgePoint { x: x * s, y: y * s },
    };
    place(&selected(apply(e, press)).0.end)
}

#[test]
fn a_click_reaches_its_cells_and_the_text_beside_it() {
    let mut e = open(&beside_the_right_margin());
    let page = pages_of(&e).remove(0);
    let [x0, y0, x1, y1] = tables(&page)[0];
    let row = (y1 - y0) / 5.0;
    for r in 0..5 {
        let y = y0 + row * (r as f32 + 0.5);
        for (c, x) in [(0, x0 + 40.0), (1, x0 + 140.0), (1, x1 - 2.0)] {
            assert_eq!(click(&mut e, x, y), (1, Some((r, c))), "{x} {y}");
        }
        assert_eq!(click(&mut e, x0 - 60.0, y), (2, None), "beside row {r}");
        assert_eq!(click(&mut e, 80.0, y), (2, None), "beside row {r}");
    }
    /* Under it and over it is the text. */
    assert_eq!(click(&mut e, x0 + 40.0, y1 + 12.0), (2, None));
    assert_eq!(click(&mut e, x0 + 40.0, y0 - 12.0), (2, None));
}

#[test]
fn down_goes_into_it_only_from_above_it() {
    use MoveDirection::{Down, Up};
    let mut e = open(&beside_the_right_margin());
    let page = pages_of(&e).remove(0);
    let [x0, y0, _, y1] = tables(&page)[0];
    /* Down the middle of its first column, from the line above it. */
    let above = |e: &mut Engine| assert_eq!(click(e, x0 + 50.0, y0 - 12.0), (2, None));
    above(&mut e);
    let down: Vec<_> = (0..6).map(|_| place(&step(&mut e, Down))).collect();
    let mut want: Vec<_> = (0..5).map(|r| (1, Some((r, 0)))).collect();
    want.push((2, None));
    assert_eq!(down, want);
    let below = step(&mut e, Up);
    assert_eq!(place(&below), (1, Some((4, 0))), "and up again");
    let up: Vec<_> = (0..5).map(|_| place(&step(&mut e, Up))).collect();
    let mut want: Vec<_> = (0..4).rev().map(|r| (1, Some((r, 0)))).collect();
    want.push((2, None));
    assert_eq!(up, want);
    /* On the left of it the text goes on beside it, line by line. */
    assert_eq!(click(&mut e, 90.0, y0 - 12.0), (2, None));
    let mut last = 0.0;
    for _ in 0..40 {
        let caret = selected(apply(
            &mut e,
            Command::MoveCaret {
                direction: Down,
                extend: false,
            },
        ));
        assert_eq!(place(&caret.0.end), (2, None));
        assert!(caret.3.y > last, "a line further down: {caret:?}");
        last = caret.3.y;
        if last > y1 * e.scale() {
            return;
        }
    }
    panic!("never below the table");
}

/// Below the text at its end there is no way on; it does not lead up again.
#[test]
fn down_ends_in_it_where_it_ends_below_the_text() {
    use MoveDirection::{Down, Up};
    let low = placed(r#"w:vertAnchor="text" w:horzAnchor="margin" w:tblpX="4000" w:tblpY="400""#);
    let mut e = open(&format!("{}{}{}", long(3), table(&low, "", 6), long(1)));
    let page = pages_of(&e).remove(0);
    let [x0, y0, ..] = tables(&page)[0];
    assert_eq!(click(&mut e, x0 + 50.0, y0 - 12.0), (2, None));
    let down: Vec<_> = (0..8).map(|_| place(&step(&mut e, Down))).collect();
    let rows = (0..6).chain([5, 5]);
    let want: Vec<_> = rows.map(|r| (1, Some((r, 0)))).collect();
    assert_eq!(down, want);
    let up: Vec<_> = (0..6).map(|_| place(&step(&mut e, Up))).collect();
    let mut want: Vec<_> = (0..5).rev().map(|r| (1, Some((r, 0)))).collect();
    want.push((2, None));
    assert_eq!(up, want);
}

#[test]
fn a_page_step_beside_it_stays_in_the_text() {
    use MoveDirection::{PageDown, PageUp};
    let mut e = open(&beside_the_right_margin());
    let page = pages_of(&e).remove(0);
    let [x0, y0, _, y1] = tables(&page)[0];
    for part in 1..12 {
        e.lazy_layout.viewport_h = (y1 - y0) * part as f32 / 11.0;
        assert_eq!(click(&mut e, 90.0, y0 - 12.0), (2, None));
        assert_eq!(place(&step(&mut e, PageDown)), (2, None), "down {part}");
        assert_eq!(click(&mut e, 90.0, y1 + 12.0), (2, None));
        assert_eq!(place(&step(&mut e, PageUp)), (2, None), "up {part}");
    }
    /* Where it is under the caret's x, it is entered. */
    e.lazy_layout.viewport_h = 12.0 + (y1 - y0) / 2.0;
    assert_eq!(click(&mut e, x0 + 50.0, y0 - 12.0), (2, None));
    assert_eq!(place(&step(&mut e, PageDown)).0, 1);
}

#[test]
fn left_and_right_go_through_it_in_the_order_of_the_document() {
    use MoveDirection::{Left, Right};
    let mut e = open(&beside_the_right_margin());
    let end = (WORDS.len() * 3) as u32;
    park(&mut e, at(&[0], end));
    assert_eq!(place(&step(&mut e, Right)), (1, Some((0, 0))));
    park(&mut e, at(&[1, 4, 1], 4));
    assert_eq!(place(&step(&mut e, Right)), (2, None));
    assert_eq!(place(&step(&mut e, Left)), (1, Some((4, 1))));
}

/// Typing in it, a row more, undo: the table grows, the text makes room, and
/// each layout is the one made from nothing.
#[test]
fn an_edit_in_it_moves_the_text_beside_it() {
    let mut e = open(&beside_the_right_margin());
    let first = pages_of(&e);
    park(&mut e, at(&[1, 2, 1], 4));
    let words = " and more words than one line of the cell holds";
    apply(
        &mut e,
        Command::InsertText {
            at: Some(at(&[1, 2, 1], 4)),
            text: words.into(),
        },
    );
    let typed = pages_of(&e);
    let (before, after) = (tables(&first[0])[0], tables(&typed[0])[0]);
    near(after[1], before[1]);
    assert!(after[3] > before[3] + 10.0, "a line more: {after:?}");
    text_runs_around(&typed[0], after);
    let fresh = crate::tests::test_engine_with_doc(e.undo.current().clone());
    assert_eq!(typed, pages_of(&fresh));
    apply(&mut e, Command::Undo);
    assert_eq!(pages_of(&e), first);
}

fn part(docx: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("a zip");
    let mut part = zip.by_name("word/document.xml").expect("the part");
    let mut out = String::new();
    std::io::Read::read_to_string(&mut part, &mut out).expect("text");
    out
}

/// The file says after an edit in a cell and in the text what it said of the
/// place before.
#[test]
fn a_save_keeps_the_place_as_the_file_wrote_it() {
    let place = r#"<w:tblpPr w:rightFromText="181" w:vertAnchor="page" w:tblpXSpec="center" w:tblpY="2721"/><w:tblOverlap w:val="never"/>"#;
    let body = format!("{}{}{}", long(1), table(place, "", 2), long(4));
    let docx = format_docx::test_fixtures::docx_with_body(&format!("{body}{PAGE}"));
    let mut e = crate::table_geometry_tests::open(&docx);
    for path in [at(&[1, 1, 1], 2), at(&[2], 3)] {
        apply(
            &mut e,
            Command::InsertText {
                at: Some(path),
                text: "typed".into(),
            },
        );
    }
    let saved = crate::picture_wrap_tests::saved(&mut e);
    let again = format_docx::read_docx(&saved).expect("reads");
    let source = part(&saved);
    assert!(source.contains(place), "{source}");
    let table = again.document.blocks[1].as_table().expect("the table");
    assert!(table.props.position.is_some_and(|p| p.apart));
}

/// The PDF has the page of the screen: the cells' text once, where they stand.
#[test]
fn a_pdf_shows_it_where_the_page_does() {
    let e = open(&beside_the_right_margin());
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::Ua1) else {
        panic!("no export")
    };
    let text = format_pdf::test_support::extracted_text(&bytes).concat();
    for (r, c) in [(0, 0), (4, 1)] {
        assert_eq!(text.matches(&format!("r{r}c{c}")).count(), 1, "{text}");
    }
}

/// What a review view leaves out of a cell leaves the place alone.
#[test]
fn a_tracked_cell_keeps_the_place_in_every_view() {
    let place = placed(r#"w:vertAnchor="page" w:horzAnchor="page" w:tblpX="3600" w:tblpY="3000""#);
    let ins = concat!(
        r#"<w:ins w:id="1" w:author="A" w:date="2026-01-01T00:00:00Z"><w:r><w:t>r0c0</w:t></w:r></w:ins>"#,
        r#"<w:del w:id="2" w:author="A" w:date="2026-01-01T00:00:00Z"><w:r><w:delText>old</w:delText></w:r></w:del>"#
    );
    let table =
        table(&place, "", 2).replace(r#"<w:r><w:t xml:space="preserve">r0c0</w:t></w:r>"#, ins);
    let mut e = open(&format!("{}{}{}", long(2), table, long(20)));
    let all = tables(&pages_of(&e)[0]);
    for view in [
        bridge::MarkupView::NoMarkup,
        bridge::MarkupView::Original,
        bridge::MarkupView::AllMarkup,
    ] {
        apply(&mut e, Command::SetMarkupView { view });
        let page = pages_of(&e).remove(0);
        assert_eq!(tables(&page)[0][..2], all[0][..2], "{view:?}");
        text_runs_around(&page, tables(&page)[0]);
    }
}

/// Issue #1391 — of a table made two the part behind does not lie over the
/// first, and stands below what is between them: on the page, after an undo
/// and a redo and in the saved file.
#[test]
fn the_parts_of_one_do_not_lie_over_each_other() {
    let places = [
        r#"w:vertAnchor="page" w:horzAnchor="page" w:tblpX="1440" w:tblpY="2880""#,
        r#"w:vertAnchor="margin" w:horzAnchor="margin" w:tblpXSpec="right" w:tblpY="600""#,
        r#"w:vertAnchor="text" w:horzAnchor="margin" w:tblpY="1""#,
    ];
    let to_text = Command::ConvertTableToText {
        separator: bridge::TextSeparator::Tab,
    };
    for place in places {
        for cmd in [Command::SplitTable, to_text.clone()] {
            let body = format!("{}{}{}", long(1), table(&placed(place), "", 6), long(12));
            let docx = format_docx::test_fixtures::docx_with_body(&format!("{body}{PAGE}"));
            let mut e = crate::table_geometry_tests::open(&docx);
            let whole = pages_of(&e);
            let (start, caret) = (at(&[1, 3, 0], 0), at(&[1, 3, 1], 1));
            let range = BridgeLogicalRange {
                start,
                end: caret.clone(),
            };
            apply(&mut e, Command::SetSelection { range, caret });
            apply(&mut e, cmd.clone());
            let cut = pages_of(&e);
            let parts = tables(&cut[0]);
            let [first, behind] = parts[..] else {
                panic!("{cmd:?} at {place}: {parts:?}");
            };
            assert_eq!(first[..2], tables(&whole[0])[0][..2], "{place}");
            /* Below it, or beside it where the page has room. */
            let apart = behind[1] >= first[3] - 0.5
                || behind[2] <= first[0] + 0.5
                || behind[0] >= first[2] - 0.5;
            assert!(apart, "{cmd:?} at {place}: {parts:?}");
            let between = cut[0].blocks[2].as_paragraph().expect("the line between");
            let end = cut[0].margins.top + between.origin.y + between.size.height;
            assert!(
                behind[1] >= end - 0.5,
                "{cmd:?} at {place}: {end}, {parts:?}"
            );

            let saved = crate::picture_wrap_tests::saved(&mut e);
            assert_eq!(part(&saved).matches("<w:tblpPr").count(), 1);
            let again = crate::table_geometry_tests::open(&saved);
            assert_eq!(tables(&pages_of(&again)[0]), parts);

            apply(&mut e, Command::Undo);
            assert_eq!(pages_of(&e), whole);
            apply(&mut e, Command::Redo);
            assert_eq!(tables(&pages_of(&e)[0]), parts);
        }
    }
}
