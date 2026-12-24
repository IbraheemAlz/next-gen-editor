//! Where a table stands beside the text around it (issues #925, #939, #182,
//! #183) and what its style says about that and about its rows and cells
//! (issue #726): in points from the start of the text area, which is 451.3 pt
//! wide, against Word's page rendering.

use crate::table_geometry_tests::{open, pages_at, tables};
use crate::*;
use format_docx::test_fixtures::*;

const FIXED: &str = "<w:tblLayout w:type=\"fixed\"/>";

fn round(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// The first table of a document saved with compatibility mode `mode`,
/// `styles` its table styles.
fn table(body: &str, styles: &str, mode: u8) -> TableBox {
    let e = open(&table_look_docx(body, styles, mode));
    tables(&pages_at(&e, 1.0))[0].clone()
}

/// The first and the last grid line of `t`.
fn grid(t: &TableBox) -> [f32; 2] {
    [t.placement_dx, t.placement_dx + t.size.width].map(round)
}

/// Where the text of cell `(row, cell)` begins, from the text area's start
/// and the table's top.
fn text(t: &TableBox, row: usize, cell: usize) -> [f32; 2] {
    let r = &t.rows[row];
    let c = &r.cells[cell];
    let p = c.content[0].as_paragraph().expect("a paragraph");
    [
        t.placement_dx + c.origin.x + c.padding_left + p.lines[0].origin.x,
        r.origin.y + c.padding_top + p.origin.y,
    ]
    .map(round)
}

/// Two columns of 100 pt with 1 pt lines, `tbl_pr` in front of them.
fn two_columns(tbl_pr: &str) -> String {
    let row = look_row("", &[look_cell("", "a"), look_cell("", "b")]);
    let tbl_pr = format!("{tbl_pr}{}{FIXED}", look_borders(8, 8));
    look_table(&tbl_pr, &[2000, 2000], &[row])
}

/// Issue #183 (measured, `nge-19-table-place`) — up to Word 2010 a table
/// stands by its text: the first grid line is the cell margin outside the
/// text area. Since Word 2013 it stands by its lines.
#[test]
fn an_older_documents_table_stands_by_its_text() {
    let own_margin = "<w:tblCellMar><w:left w:w=\"200\" w:type=\"dxa\"/></w:tblCellMar>";
    let indent = "<w:tblInd w:w=\"720\" w:type=\"dxa\"/>";
    let jc = |v: &str| format!("<w:jc w:val=\"{v}\"/>");
    let rtl = "<w:bidiVisual/>";
    /* What the table says, its first grid line before and since Word 2013. */
    let cases = [
        (String::new(), -5.4, 0.5),
        (indent.into(), 30.6, 36.5),
        (own_margin.into(), -10.0, 0.5),
        (jc("right"), 256.7, 250.8),
        (jc("end"), 256.7, 250.8),
        (jc("center"), 125.65, 125.65),
        /* The indent counts only from the start (measured). */
        (jc("center") + indent, 125.65, 125.65),
        (rtl.into(), 256.7, 250.8),
        (format!("{rtl}{indent}"), 220.7, 214.8),
        (rtl.to_string() + &jc("end"), -5.4, 0.5),
    ];
    for (tbl_pr, older, newer) in cases {
        let at = |mode: u8| {
            let t = table(&two_columns(&tbl_pr), LOOK_NORMAL_TABLE, mode);
            assert_eq!(t.size.width, 200.0);
            round(t.placement_dx)
        };
        assert_eq!([at(12), at(14), at(15)], [older, older, newer], "{tbl_pr}");
    }
    let t = table(&two_columns(""), LOOK_NORMAL_TABLE, 14);
    assert_eq!(text(&t, 0, 0)[0], 0.0, "the text at the margin");
}

/// Issue #182 — `left` and `right` are the start and the end of the reading
/// direction: a right-to-left table with `<w:jc w:val="left"/>` stands at the
/// right margin.
#[test]
fn left_is_the_start_of_a_right_to_left_table() {
    let at = |tbl_pr: &str| table(&two_columns(tbl_pr), "", 15).placement_dx;
    let jc = |v: &str| format!("<w:jc w:val=\"{v}\"/>");
    for (dir, start, end) in [("", 0.5, 250.8), ("<w:bidiVisual/>", 250.8, 0.5)] {
        for (word, want) in [
            ("left", start),
            ("start", start),
            ("right", end),
            ("end", end),
        ] {
            let got = at(&format!("{dir}{}", jc(word)));
            assert_eq!(round(got), want, "{dir} {word}");
        }
    }
}

/// 100 % is the text area with the cell margins outside it, and since Word
/// 2013 the text area from the first line's outer edge to the last one's.
#[test]
fn a_full_width_table_is_as_wide_as_its_mode_says() {
    let body = |fixed: &str| {
        let row = look_row("", &[look_cell("", "a"), look_cell("", "b")]);
        let tbl_pr = format!(
            "<w:tblW w:w=\"5000\" w:type=\"pct\"/>{}{fixed}",
            look_borders(8, 8)
        );
        look_table(&tbl_pr, &[], &[row])
    };
    for fixed in ["", FIXED] {
        let at = |mode| grid(&table(&body(fixed), LOOK_NORMAL_TABLE, mode));
        assert_eq!(at(14), [-5.4, 456.7], "{fixed}");
        assert_eq!(at(15), [0.5, 450.8], "{fixed}");
    }
}

/// No style and no table says an indent: the first grid line is at the
/// margin (measured). A table in a cell stands by its lines in every mode.
#[test]
fn a_table_without_an_indent_and_one_in_a_cell() {
    assert_eq!(table(&two_columns(""), "", 12).placement_dx, 0.0);
    let inner = two_columns("");
    let cell = format!("<w:tc><w:tcPr/>{inner}</w:tc>");
    let outer = look_table(FIXED, &[8000], &[look_row("", &[cell])]);
    for mode in [12, 15] {
        let t = table(&outer, LOOK_NORMAL_TABLE, mode);
        let nested = t.rows[0].cells[0].content[0].as_table().expect("a table");
        assert_eq!(nested.placement_dx, 0.5, "{mode}");
    }
}

/// Issue #925 (measured, `nge-12`) — a table nobody gives a cell margin has
/// none; the one Word writes for every table is 5.4 pt at the sides.
#[test]
fn cells_have_the_margins_somebody_names() {
    let body = || {
        let row = look_row("", &[look_cell("", "a"), look_cell("", "b")]);
        look_table(FIXED, &[2000, 2000], &[row])
    };
    let at = |styles: &str| [0, 1].map(|c| text(&table(&body(), styles, 15), 0, c)[0]);
    assert_eq!(at(""), [0.0, 100.0]);
    assert_eq!(at(LOOK_NORMAL_TABLE), [5.4, 105.4]);
    /* A line keeps the text off itself. */
    let lined = table(&two_columns(""), "", 15);
    assert_eq!(text(&lined, 0, 0)[0], 0.5 + 0.5);
}

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    match std::pin::pin!(fut).as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

/// Issue #939 — a table made here reaches from margin to margin with its
/// lines, its text 5.4 pt inside; after saving and opening it still does.
#[test]
fn a_new_table_reaches_from_margin_to_margin() {
    for text_before in ["", "\u{0645}"] {
        let mut e = open(&table_look_docx(&look_para(""), LOOK_NORMAL_TABLE, 15));
        block_on(e.apply(Command::CloseDocument { defaults: None }));
        if !text_before.is_empty() {
            block_on(e.apply(Command::InsertText {
                at: None,
                text: text_before.into(),
            }));
        }
        block_on(e.apply(Command::InsertTableAtCaret { rows: 2, cols: 3 }));
        let width = {
            let page = &pages_at(&e, 1.0)[0];
            page.size.width - page.margins.left - page.margins.right
        };
        let check = |e: &Engine, when: &str| {
            let t = tables(&pages_at(e, 1.0))[0].clone();
            let [first, last] = grid(&t);
            /* Word's 0.5 pt lines, half of them outside the grid. */
            assert_eq!(first, 0.25, "{when}");
            assert!(
                (last + 0.25 - width).abs() < 0.03,
                "{when}: {last} of {width}"
            );
            let c = &t.rows[0].cells[0];
            assert_eq!([c.padding_left, c.padding_right].map(round), [5.4; 2]);
        };
        check(&e, "inserted");
        let Event::DocumentSaved { bytes, .. } = e.save_docx_bytes("SaveDocument") else {
            panic!("saves");
        };
        check(&open(&bytes), "saved");
    }
}

/// Issue #726 — a table is laid out with what its style says about it, its
/// rows and its cells, and what it says itself goes before that.
#[test]
fn a_table_has_the_properties_of_its_style() {
    let styles = format!("{LOOK_NORMAL_TABLE}{LOOK_STYLE}");
    let laid = |tbl_pr: &str, tr_pr: &str, tc_pr: &str| {
        let body = styled_look_body(&format!("{tbl_pr}{FIXED}"), tr_pr, tc_pr, 3);
        table(&body, &styles, 15)
    };
    let heights = |t: &TableBox| t.rows.iter().map(|r| r.size.height).collect::<Vec<_>>();
    let flags = |t: &TableBox| {
        let rows = t.rows.iter();
        rows.map(|r| (r.header, r.cant_split)).collect::<Vec<_>>()
    };
    let t = laid("", "", "");
    let x = (451.3 - 200.0) / 2.0;
    assert_eq!(round(t.placement_dx), round(x), "centred");
    assert_eq!(heights(&t), [36.0; 3]);
    assert_eq!(flags(&t), [(true, true), (false, true), (false, true)]);
    /* The first row in the middle, 5 pt inside; the others at the bottom,
    20 pt inside. */
    assert_eq!(text(&t, 0, 0), [round(x + 5.0), 12.0]);
    assert_eq!(text(&t, 1, 0), [round(x + 20.0), 36.0 + 24.0]);
    assert_eq!(t.rows[1].cells[0].padding_right, 10.0);

    let own = laid(
        "<w:jc w:val=\"left\"/><w:tblCellMar><w:left w:w=\"60\" w:type=\"dxa\"/></w:tblCellMar>",
        "<w:cantSplit w:val=\"0\"/><w:trHeight w:val=\"960\"/><w:tblHeader w:val=\"0\"/>",
        "<w:vAlign w:val=\"top\"/>",
    );
    assert_eq!(own.placement_dx, 0.0);
    assert_eq!(heights(&own), [48.0; 3]);
    assert_eq!(flags(&own), [(false, false); 3]);
    assert_eq!(text(&own, 1, 0), [3.0, 48.0]);
    /* The first row's margin is its cells' (§17.7.6), not the table's. */
    assert_eq!(text(&own, 0, 0), [5.0, 0.0]);

    /* An indent and a layout from the style. */
    let style = LOOK_STYLE
        .replace("<w:jc w:val=\"center\"/>", "")
        .replace("<w:tblInd w:w=\"0\"", "<w:tblInd w:w=\"600\"")
        .replace("</w:tblPr>", "<w:tblLayout w:type=\"fixed\"/></w:tblPr>");
    let styles = format!("{LOOK_NORMAL_TABLE}{style}");
    let body = styled_look_body("", "", "", 1).replace("a1", &"long".repeat(20));
    let t = table(&body, &styles, 15);
    assert_eq!(grid(&t), [30.0, 230.0], "a fixed table does not grow");
}
