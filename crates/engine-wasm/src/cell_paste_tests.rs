//! Issue #833 — cells copied and pasted over a table's cells, through
//! `Engine::apply` with the HTML flavour the clipboard carries.

use super::review_record_tests::{A4, assert_same_package, check, open, p, parts, save, track};
use super::table_delete_command_tests::{at, grid, select, source};
use super::*;
use crate::story_tab_tests::apply;
use bridge::ErrorKind;
use format_docx::test_fixtures as fixtures;

fn copy(e: &mut Engine) -> String {
    match apply(e, Command::GetSelectionAsClipboard { include_docx: None }) {
        Event::ClipboardPayload { html, .. } => html,
        other => panic!("not copied: {other:?}"),
    }
}

/// The text of every row's cells of the first table of the open story, a
/// nested table as `[table]`.
fn rows(e: &Engine) -> Vec<Vec<String>> {
    let text = |b: &engine::Block| match b {
        engine::Block::Paragraph(p) => p.text.clone(),
        engine::Block::Table(_) => "[table]".to_owned(),
    };
    let cell = |c: &engine::TableCell| c.blocks.iter().map(text).collect::<Vec<_>>().join("|");
    e.with_selection_doc(|d| {
        let t = d.blocks.iter().find_map(|b| b.as_table()).expect("a table");
        let row = |r: &engine::TableRow| r.cells.iter().map(cell).collect();
        t.rows.iter().map(row).collect()
    })
}

fn paste(e: &mut Engine, html: &str) -> Event {
    let html = html.to_owned();
    let evt = apply(
        e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    assert_eq!(e.undo.stored().table_shape_defects(), 0);
    evt
}

#[test]
fn a_copied_block_of_cells_overwrites_the_cells_it_is_pasted_on() {
    let mut e = open(&source());
    let before = parts(&save(&mut e));
    select(&mut e, at(1, 0, 0), at(2, 1, 0));
    let html = copy(&mut e);
    select(&mut e, at(3, 1, 2), at(3, 1, 2));
    let depth = e.undo.depth();
    paste(&mut e, &html);
    let now = rows(&e);
    assert_eq!(now[2], ["r2c0", "r2c1", "r2c2"]);
    assert_eq!(now[3], ["r3c0", "r1c0", "r1c1"]);
    assert_eq!(now[4], ["r4c0", "r2c0", "r2c1"]);
    assert_eq!(e.undo.depth(), depth + 1);
    let caret = e.selection.clone().expect("a caret").caret;
    assert_eq!(caret, at(4, 2, 4));
    let saved = save(&mut e);
    assert_eq!(rows(&open(&saved)), now);
    apply(&mut e, Command::Undo);
    assert_same_package(&before, &parts(&save(&mut e)), "undone");
}

#[test]
fn over_selected_cells_the_paste_starts_at_the_first() {
    let mut e = open(&source());
    select(&mut e, at(0, 0, 0), at(0, 1, 0));
    let html = copy(&mut e);
    /* Selected from the bottom right to the top left. */
    select(&mut e, at(3, 2, 0), at(2, 1, 0));
    paste(&mut e, &html);
    assert_eq!(rows(&e)[2], ["r2c0", "r0c0", "r0c1"]);
    assert_eq!(rows(&e)[3], ["r3c0", "r3c1", "r3c2"]);
}

#[test]
fn past_the_edge_the_table_grows() {
    let mut e = open(&source());
    select(&mut e, at(0, 0, 0), at(1, 1, 0));
    let html = copy(&mut e);
    select(&mut e, at(4, 2, 0), at(4, 2, 0));
    paste(&mut e, &html);
    let now = rows(&e);
    assert_eq!(now[0], ["r0c0", "r0c1", "r0c2", ""]);
    assert_eq!(now[4], ["r4c0", "r4c1", "r0c0", "r0c1"]);
    assert_eq!(now[5], ["", "", "r1c0", "r1c1"]);
    let saved = save(&mut e);
    assert_eq!(rows(&open(&saved)), now);
}

#[test]
fn text_around_the_table_makes_it_a_nested_one() {
    let mut e = open(&source());
    select(&mut e, at(0, 0, 0), at(0, 1, 0));
    let html = format!("<p>beside</p>{}", copy(&mut e));
    select(&mut e, at(2, 1, 0), at(2, 1, 0));
    paste(&mut e, &html);
    assert!(rows(&e)[2][1].contains("[table]"), "{:?}", rows(&e)[2]);
}

#[test]
fn a_nested_tables_cells_are_overwritten_like_any() {
    let host = format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"6000\"/></w:tblGrid>\
         <w:tr><w:tc><w:tcPr/>{}{}</w:tc></w:tr></w:tbl>",
        grid(2, 2),
        p("host")
    );
    let body = format!("{}{host}{}", p("before"), p("after"));
    let mut e = open(&fixtures::settings_docx(&body, A4, "", ""));
    let inner = |row, col| {
        let mut pos = at(0, 0, 0);
        pos.path.steps.push(BridgePathStep::Cell { row, col });
        pos.path.steps.push(BridgePathStep::Block { idx: 0 });
        pos
    };
    select(&mut e, inner(1, 1), inner(1, 1));
    paste(&mut e, "<table><tr><td>one</td><td>two</td></tr></table>");
    assert_eq!(rows(&e), [["[table]|host"]]);
    let text = e.undo.current().to_plain_text();
    assert!(text.contains("one") && text.contains("two"), "{text}");
    assert!(text.contains("r1c0") && !text.contains("r1c1"), "{text}");
}

#[test]
fn arabic_cells_from_elsewhere_read_from_the_right() {
    let mut e = open(&source());
    select(&mut e, at(1, 1, 0), at(1, 1, 0));
    paste(
        &mut e,
        "<table><tr><td>مرحبا</td></tr><tr><td>12</td></tr></table>",
    );
    let direction = |e: &Engine, r| {
        let path = bridge_to_engine_path(at(r, 1, 0).path);
        let p = e.undo.current().paragraph_at_path(&path).unwrap().clone();
        p.direct_overrides.direction
    };
    assert_eq!(direction(&e, 1), Some(engine::TextDirection::Rtl));
    assert_eq!(direction(&e, 2), None);
}

#[test]
fn review_mode_records_a_paste_over_cells_and_refuses_new_columns() {
    let html = "<table><tr><td>one</td><td>two</td></tr><tr><td>three</td><td></td></tr></table>";
    check(&source(), &|e| {
        select(e, at(4, 1, 0), at(4, 1, 0));
        let evt = paste(e, html);
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    });
    let mut e = open(&source());
    track(&mut e, true);
    select(&mut e, at(1, 2, 0), at(1, 2, 0));
    let depth = e.undo.depth();
    let evt = paste(&mut e, html);
    assert!(
        matches!(
            &evt,
            Event::Error {
                kind: Some(ErrorKind::CannotTrackChange),
                ..
            }
        ),
        "{evt:?}"
    );
    assert_eq!(e.undo.depth(), depth);
}

/// Issue #1134 — a comment on one's own new text: the paste takes the text
/// away, the comment stays in the file at its place.
#[test]
fn review_mode_keeps_the_comments_of_a_cell_it_pastes_over() {
    let mut e = open(&source());
    track(&mut e, true);
    select(&mut e, at(1, 0, 0), at(1, 0, 0));
    let typed = |text: &str| Command::InsertText {
        at: None,
        text: text.to_owned(),
    };
    apply(&mut e, typed("one"));
    apply(&mut e, Command::SplitParagraph { at: None });
    apply(&mut e, typed("two"));
    let end = e.selection.clone().expect("a caret").caret;
    let mut start = end.clone();
    start.offset = 0;
    let comment = Command::InsertComment {
        range: Some(BridgeLogicalRange { start, end }),
        text: "why two?".to_owned(),
        author: "Ada".to_owned(),
    };
    assert!(!matches!(apply(&mut e, comment), Event::Error { .. }));
    select(&mut e, at(1, 0, 0), at(1, 0, 0));
    paste(&mut e, "<table><tr><td>new</td></tr></table>");
    assert_eq!(rows(&e)[1][0], "r1c0new");
    let saved = parts(&save(&mut e));
    let body = &saved["word/document.xml"];
    for element in ["commentRangeStart", "commentRangeEnd", "commentReference"] {
        assert_eq!(body.matches(&format!("<w:{element} ")).count(), 1, "{body}");
    }
}

#[test]
fn a_locked_control_in_a_cell_keeps_its_text() {
    let locked = "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/>\
         </w:tblGrid><w:tr><w:tc><w:tcPr/><w:p><w:r><w:t>free</w:t></w:r></w:p></w:tc>\
         <w:tc><w:tcPr/><w:p><w:sdt><w:sdtPr><w:lock w:val=\"sdtContentLocked\"/></w:sdtPr>\
         <w:sdtContent><w:r><w:t>locked</w:t></w:r></w:sdtContent></w:sdt></w:p></w:tc></w:tr>\
         <w:tr><w:tc><w:tcPr/><w:p/></w:tc><w:tc><w:tcPr/><w:p/></w:tc></w:tr></w:tbl>";
    let body = format!("{}{locked}{}", p("before"), p("after"));
    let mut e = open(&fixtures::settings_docx(&body, A4, "", ""));
    select(&mut e, at(0, 0, 0), at(0, 0, 0));
    let refused = |evt: Event| {
        let kinds = [ErrorKind::ControlContentLocked, ErrorKind::ControlLocked];
        let Event::Error { kind: Some(k), .. } = &evt else {
            panic!("{evt:?}");
        };
        assert!(kinds.contains(k), "{evt:?}");
    };
    refused(paste(
        &mut e,
        "<table><tr><td>a</td><td>b</td></tr></table>",
    ));
    for axis in [bridge::TableAxis::Rows, bridge::TableAxis::Columns] {
        select(&mut e, at(0, 0, 0), at(0, 1, 0));
        refused(apply(&mut e, Command::DeleteTableSelection { axis }));
    }
    assert_eq!(rows(&e)[0], ["free", "locked"]);
    select(&mut e, at(0, 0, 0), at(0, 0, 0));
    paste(&mut e, "<table><tr><td>a</td></tr></table>");
    assert_eq!(rows(&e)[0], ["a", "locked"]);
}
