//! Issue #915 — a row nothing of which shows: on the page, under the keys, in
//! what is read out and in the file.

use super::*;
use crate::a11y_semantics_tests::apply_patches;
use crate::cell_flow::tests::open;
use crate::tab_layout_tests::apply;

const SECRET: &str = "SECRET";
const LINES: &str = concat!(
    r#"<w:tblBorders><w:top w:val="single" w:sz="8" w:color="808080"/>"#,
    r#"<w:left w:val="single" w:sz="8" w:color="808080"/>"#,
    r#"<w:bottom w:val="single" w:sz="8" w:color="808080"/>"#,
    r#"<w:right w:val="single" w:sz="8" w:color="808080"/>"#,
    r#"<w:insideH w:val="single" w:sz="8" w:color="808080"/>"#,
    r#"<w:insideV w:val="single" w:sz="8" w:color="808080"/></w:tblBorders>"#
);

fn cell(tc_pr: &str, text: &str, hidden: bool) -> String {
    let off = if hidden { "<w:vanish/>" } else { "" };
    format!(
        "<w:tc><w:tcPr>{tc_pr}</w:tcPr><w:p><w:pPr><w:rPr>{off}</w:rPr></w:pPr>\
         <w:r><w:rPr>{off}</w:rPr><w:t>{text}</w:t></w:r></w:p></w:tc>"
    )
}

/// `len` rows of three cells under a head of two, the first cell merged over
/// three rows at a time. `hidden`: with a row that hides behind the first
/// row of the head, one in every merged cell and one behind the last row,
/// all of them high and with lines of their own.
fn table(len: usize, hidden: bool) -> String {
    let red = r#"<w:tcBorders><w:top w:val="double" w:sz="24" w:color="FF0000"/><w:bottom w:val="double" w:sz="24" w:color="FF0000"/></w:tcBorders>"#;
    let secret = |head: &str, first: &str| {
        if !hidden {
            return String::new();
        }
        let cells = [first, "", ""].map(|merge| cell(&format!("{merge}{red}"), SECRET, true));
        format!(
            r#"<w:tr><w:trPr><w:trHeight w:val="900"/>{head}</w:trPr>{}</w:tr>"#,
            cells.concat()
        )
    };
    let (starts, goes_on) = (r#"<w:vMerge w:val="restart"/>"#, "<w:vMerge/>");
    let row = |head: &str, first: &str, name: String| {
        let cells = [
            cell(first, &format!("{name}a"), false),
            cell("", &format!("{name}b"), false),
            cell("", &format!("{name}c"), false),
        ];
        format!("<w:tr><w:trPr>{head}</w:trPr>{}</w:tr>", cells.concat())
    };
    let head = "<w:tblHeader/>";
    let mut rows = row(head, "", "h0".into()) + &secret(head, "") + &row(head, "", "h1".into());
    for i in 0..len {
        let merge = if i % 3 == 0 { starts } else { goes_on };
        rows += &row("", merge, format!("r{i}"));
        if i % 3 == 0 {
            rows += &secret("", goes_on);
        }
    }
    rows += &secret("", "");
    format!(
        r#"<w:p><w:r><w:t>before</w:t></w:r></w:p><w:tbl><w:tblPr>{LINES}</w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>{rows}</w:tbl><w:p><w:r><w:t>behind</w:t></w:r></w:p>"#
    )
}

fn at(row: u32, col: u32, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 1 },
                BridgePathStep::Cell { row, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset,
    }
}

fn select(e: &mut Engine, from: BridgeLogicalPos, to: BridgeLogicalPos) {
    let range = BridgeLogicalRange {
        start: from,
        end: to.clone(),
    };
    apply(e, Command::SetSelection { range, caret: to });
}

/// The cell the caret is in.
fn caret_cell(e: &Engine) -> (u32, u32) {
    let caret = &e.selection.as_ref().expect("a selection").caret;
    match caret.path.steps.get(1) {
        Some(&BridgePathStep::Cell { row, col }) => (row, col),
        other => panic!("not in the table: {other:?}"),
    }
}

/// What is painted on every page.
fn painted(e: &Engine) -> Vec<render::scene::DisplayList> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages.iter().map(render::scene::build_page_scene).collect()
}

/// The rows of the document the first table shows, page by page.
fn rows_shown(e: &Engine) -> Vec<Vec<u32>> {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let tables = |p: &PageBox| -> Vec<u32> {
        let tables = p.blocks.iter().filter_map(LayoutBlock::as_table);
        tables
            .flat_map(|t| t.rows.iter().map(|r| r.source_row))
            .collect()
    };
    pages.iter().map(tables).collect()
}

#[test]
fn a_table_with_hidden_rows_looks_like_the_table_without_them() {
    for len in [3, 90] {
        let with = painted(&open(&table(len, true)));
        let without = painted(&open(&table(len, false)));
        assert_eq!(with.len(), without.len(), "{len} rows");
        assert!(len == 3 || with.len() > 1, "over pages");
        for (page, (with, without)) in with.iter().zip(&without).enumerate() {
            assert!(with == without, "{len} rows, page {page}");
        }
    }
    let e = open(&table(3, true));
    assert_eq!(rows_shown(&e), [[0, 2, 3, 5, 6]]);
}

/// A second layout takes the table out of the cache, and checks it.
#[test]
fn the_cached_table_is_the_same() {
    let e = open(&table(90, true));
    let first = painted(&e);
    assert!(painted(&e) == first);
}

#[test]
fn the_keys_step_over_a_row_that_does_not_show() {
    let mut e = open(&table(3, true));
    let press = |e: &mut Engine, direction, from: BridgeLogicalPos| {
        select(e, from.clone(), from);
        let extend = false;
        apply(e, Command::MoveCaret { direction, extend });
        caret_cell(e)
    };
    use MoveDirection::*;
    assert_eq!(press(&mut e, Down, at(0, 1, 1)), (2, 1));
    assert_eq!(press(&mut e, Up, at(2, 1, 1)), (0, 1));
    assert_eq!(press(&mut e, Right, at(0, 2, 3)), (2, 0));
    assert_eq!(press(&mut e, Left, at(2, 0, 0)), (0, 2));
    assert_eq!(press(&mut e, NextCell, at(0, 2, 0)), (2, 0));
    assert_eq!(press(&mut e, PrevCell, at(2, 0, 0)), (0, 2));
    /* A caret sent into the row goes on to the next one. */
    let secret = at(1, 1, 2);
    select(&mut e, secret.clone(), secret);
    assert_eq!(caret_cell(&e), (2, 0));
}

#[test]
fn a_row_is_hidden_by_command_and_comes_back() {
    let mut e = open(&table(3, false));
    let before = painted(&e);
    select(&mut e, at(1, 0, 0), at(1, 2, 2));
    let hide = |hidden: bool| Command::ApplyFormatting {
        range: None,
        attrs: bridge::TextAttrsPatch {
            effects: Some(bridge::TextEffectsPatch {
                hidden: Some(hidden),
                ..Default::default()
            }),
            ..Default::default()
        },
    };
    apply(&mut e, hide(true));
    assert_eq!(rows_shown(&e), [[0, 2, 3, 4]]);
    apply(&mut e, Command::Undo);
    assert_eq!(rows_shown(&e), [[0, 1, 2, 3, 4]]);
    assert!(painted(&e) == before);
}

#[test]
fn a_hidden_row_is_not_read_out_and_stays_in_the_file() {
    let docx = format_docx::test_fixtures::docx_with_body(&table(3, true));
    let archive = format_docx::read_docx(&docx).expect("read");
    let e = crate::tests::test_engine_with_doc(archive.document.clone());
    let nodes = e.build_a11y_nodes();
    let table = nodes.iter().find_map(|n| match n {
        A11yNode::Table(t) => Some(t),
        _ => None,
    });
    let table = table.expect("the table");
    assert_eq!(table.rows.len(), 5);
    let merged = table.rows[2].cells.first().expect("the merged cell");
    assert_eq!((merged.row, merged.row_span), (3, 3));
    assert!(!format!("{nodes:?}").contains(SECRET));
    let saved = format_docx::write_docx(&archive, e.undo.current()).expect("write");
    let again = format_docx::read_docx(&saved).expect("read").document;
    let rows = |d: &DocumentTree| d.blocks.get(1).unwrap().as_table().unwrap().rows.len();
    assert_eq!([rows(&again), rows(e.undo.current())], [8, 8]);
}

/// Issue #1071 sends a screen reader the rows an edit changed, by their place:
/// the rows of its table are the ones that show.
#[test]
fn the_mirror_follows_a_key_beside_a_hidden_row() {
    let mut e = open(&table(12, true));
    let mut mirror = Vec::new();
    apply_patches(&mut mirror, e.build_a11y_delta());
    for row in [0, 2, 9] {
        select(&mut e, at(row, 1, 0), at(row, 1, 0));
        let letter = Command::InsertText {
            at: None,
            text: "x".into(),
        };
        for cmd in [letter, Command::Undo] {
            apply(&mut e, cmd);
            apply_patches(&mut mirror, e.build_a11y_delta());
            assert!(mirror == e.build_a11y_nodes(), "row {row}");
        }
    }
}

/// The height the dialog shows and the one "Distribute Rows" shares out are
/// those of the rows that show, wherever others hide.
#[test]
fn heights_are_told_and_shared_by_the_rows_that_show() {
    let row = |name: &str, height: u32, hidden: bool| {
        let cell = cell("", name, hidden);
        format!(r#"<w:tr><w:trPr><w:trHeight w:val="{height}"/></w:trPr>{cell}</w:tr>"#)
    };
    let rows = row("a", 400, true) + &row("b", 600, false) + &row("c", 800, false);
    let mut e = open(&format!(
        r#"<w:p><w:r><w:t>before</w:t></w:r></w:p><w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>{rows}</w:tbl><w:p><w:r><w:t>behind</w:t></w:r></w:p>"#
    ));
    let shown = |e: &mut Engine| {
        [1, 2].map(|row| {
            let caret = at(row, 0, 0);
            let range = BridgeLogicalRange {
                start: caret.clone(),
                end: caret.clone(),
            };
            apply(e, Command::SetSelection { range, caret });
            let Event::TableProperties { table: Some(told) } =
                apply(e, Command::GetTableProperties)
            else {
                panic!("no table")
            };
            told.row_height_shown_pt
        })
    };
    assert_eq!(shown(&mut e), [Some(30.0), Some(40.0)]);
    let mut table_path = at(1, 0, 0).path;
    table_path.steps.truncate(1);
    apply(
        &mut e,
        Command::DistributeTable {
            table_path,
            axis: bridge::TableAxis::Rows,
            from: 0,
            to: 2,
            measured: Vec::new(),
        },
    );
    assert_eq!(shown(&mut e), [Some(35.0), Some(35.0)]);
}

/// Issue #1429 — where the first row hides, the next one opens the table: it
/// looks like a table that never had the row, its heading on every page, and a
/// click in its cells and what is typed then stay in it.
#[test]
fn a_table_may_open_with_a_row_that_hides() {
    let secret = [""; 3].map(|pr| cell(pr, SECRET, true)).concat();
    let secret = format!("</w:tblGrid><w:tr><w:trPr><w:tblHeader/></w:trPr>{secret}</w:tr>");
    for len in [3, 90] {
        let plain = table(len, false);
        let mut e = open(&plain.replacen("</w:tblGrid>", &secret, 1));
        assert!(painted(&e) == painted(&open(&plain)), "{len} rows");
        let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
        let laid = pages[0].blocks.iter().find_map(LayoutBlock::as_table);
        let (laid, margins) = (laid.expect("the table"), pages[0].margins);
        let row = &laid.rows[0];
        assert_eq!(row.source_row, 1);
        let x = margins.left + laid.origin.x + row.origin.x + row.size.width / 2.0;
        let y = margins.top + laid.origin.y + row.origin.y + row.size.height / 2.0;
        let s = e.scale();
        let press = Command::PlaceCaretAtPoint {
            page: 0,
            at: BridgePoint { x: x * s, y: y * s },
        };
        apply(&mut e, press);
        assert_eq!(caret_cell(&e), (1, 1), "{len} rows");
        let typed = Command::InsertText {
            at: None,
            text: "typed".into(),
        };
        apply(&mut e, typed);
        let doc = e.undo.current();
        let text = |b: &engine::Block| b.as_paragraph().expect("a paragraph").text.clone();
        assert_eq!(text(&doc.blocks[0]), "before");
        let table = doc.blocks[1].as_table().expect("the table");
        assert!(text(&table.rows[1].cells[1].blocks[0]).contains("typed"));
    }
}

/// Issue #1433 — behind a row that hides an export says the text that stands
/// there: what is searched, copied and read out is what the table without the
/// row says.
#[test]
fn an_export_says_the_text_behind_a_row_that_hides() {
    let said = |body: &str| {
        let exported = open(body).do_export_pdf(format_pdf::PdfProfile::A1b);
        let Event::PdfExported { bytes, .. } = exported else {
            panic!("no PDF");
        };
        format_pdf::test_support::extracted_text(&bytes)
    };
    let with = said(&table(4, true));
    assert_eq!(with, said(&table(4, false)));
    assert!(with.concat().contains("behind"), "{with:?}");
}
