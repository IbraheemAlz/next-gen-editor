//! Issue #1104 — where the caret is after a command took the cell it stood
//! in, or put a new one there: beside that place, in the same story, never
//! at the end of the document.

use super::review_record_tests::{A4, open, p, track};
use super::story_tab_tests::{apply, engine_with};
use super::table_delete_command_tests::{at, grid, select};
use super::*;
use bridge::InsertSide;
use format_docx::test_fixtures as fx;

fn ok(e: &mut Engine, cmd: Command) {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

fn table() -> BridgeBlockPath {
    BridgeBlockPath {
        steps: vec![BridgePathStep::Block { idx: 1 }],
    }
}

/// `before`, a table of 3 x 3 (cell (r, c) reads `r{r}c{c}`), `behind` and
/// two more paragraphs.
fn doc() -> Engine {
    let rest = [p("behind"), p("more"), p("the end")].concat();
    let body = format!("{}{}{rest}", p("before"), grid(3, 3));
    open(&fx::settings_docx(&body, A4, "", ""))
}

fn caret_in(e: &mut Engine, row: u32, col: u32) {
    select(e, at(row, col, 2), at(row, col, 2));
}

/// The paragraph the caret is in and its offset, nothing selected.
fn stands(e: &Engine) -> (String, u32) {
    let sel = e.selection.clone().expect("a caret");
    assert_eq!(sel.anchor, sel.caret, "nothing is selected");
    let path = bridge_to_engine_path(sel.caret.path.clone());
    let text = e.with_selection_doc(|d| d.paragraph_at_path(&path).map(|p| p.text.clone()));
    (text.expect("a paragraph"), sel.caret.offset)
}

fn delete_row(row: u32) -> Command {
    Command::DeleteRow {
        table_path: table(),
        row,
    }
}

fn delete_column(col: u32) -> Command {
    Command::DeleteColumn {
        table_path: table(),
        col,
    }
}

fn delete_table() -> Command {
    Command::DeleteTable { path: table() }
}

/// A command, the cell the caret is in before it, and where it stands behind it.
type Deletion = (Command, (u32, u32), (&'static str, u32));

/// What goes, where the caret was, and where it stands then: Word for the
/// web and Google Docs agree about a table and a column, the last row is
/// Google Docs', any other row keeps the caret's column.
fn deletions() -> [Deletion; 7] {
    [
        (delete_table(), (0, 1), ("behind", 0)),
        (delete_row(2), (2, 1), ("r1c2", 4)),
        (delete_row(1), (1, 2), ("r2c2", 0)),
        (delete_row(0), (0, 0), ("r1c0", 0)),
        (delete_column(2), (1, 2), ("r0c1", 0)),
        (delete_column(1), (2, 1), ("r0c2", 0)),
        (delete_column(0), (0, 0), ("r0c1", 0)),
    ]
}

#[test]
fn the_caret_stays_where_the_deleted_cell_was() {
    for (cmd, (row, col), (text, offset)) in deletions() {
        let mut e = doc();
        caret_in(&mut e, row, col);
        ok(&mut e, cmd.clone());
        assert_eq!(stands(&e), (text.to_string(), offset), "{cmd:?}");
        ok(&mut e, Command::Undo);
        let back = e.selection.clone().expect("a caret").caret;
        assert_eq!(back, at(row, col, 2), "undo of {cmd:?}");
    }
}

/// Deleted columns leave the view: the first row may be pages above it.
#[test]
fn only_columns_leave_the_caret_out_of_view() {
    let selected = |axis| Command::DeleteTableSelection { axis };
    for (cmd, reveals) in [
        (delete_column(1), false),
        (selected(bridge::TableAxis::Columns), false),
        (delete_row(1), true),
        (selected(bridge::TableAxis::Rows), true),
        (delete_table(), true),
    ] {
        let mut e = doc();
        caret_in(&mut e, 1, 1);
        let Event::SelectionChanged { reveal_caret, .. } = apply(&mut e, cmd.clone()) else {
            panic!("{cmd:?}");
        };
        assert_eq!(reveal_caret, reveals, "{cmd:?}");
    }
}

/// The commands that open a header, a footer, a note and a text box.
fn stories() -> [Command; 4] {
    let band = |area| Command::EnterHeaderFooter {
        page: 0,
        area,
        slot: None,
    };
    [
        band(bridge::HeaderFooterArea::Header),
        band(bridge::HeaderFooterArea::Footer),
        Command::InsertFootnote { at: None },
        Command::InsertTextBox {
            at: None,
            width_emu: 4_000_000,
            height_emu: 2_000_000,
        },
    ]
}

/// [`doc`]'s table in the story that `story` opens.
fn doc_in(story: &Command) -> Engine {
    let html = "<p>before</p><table>\
        <tr><td>r0c0</td><td>r0c1</td><td>r0c2</td></tr>\
        <tr><td>r1c0</td><td>r1c1</td><td>r1c2</td></tr>\
        <tr><td>r2c0</td><td>r2c1</td><td>r2c2</td></tr></table>\
        <p>behind</p><p>the story's end</p>";
    let mut e = engine_with(DocumentTree::from_text("body\nand its last line"));
    ok(&mut e, story.clone());
    let html = html.to_string();
    ok(
        &mut e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    e
}

#[test]
fn it_is_the_same_in_every_story() {
    for story in stories() {
        for (cmd, (row, col), (text, offset)) in deletions() {
            let mut e = doc_in(&story);
            caret_in(&mut e, row, col);
            ok(&mut e, cmd.clone());
            assert!(e.story_active());
            let there = (text.to_string(), offset);
            assert_eq!(stands(&e), there, "{story:?} {cmd:?}");
            ok(&mut e, Command::Undo);
            assert!(e.story_active());
            let back = e.selection.clone().expect("a caret").caret;
            assert_eq!(back, at(row, col, 2), "{story:?}: undo of {cmd:?}");
        }
    }
}

/// The last thing in its section: the section keeps a paragraph, and the
/// caret is in it.
#[test]
fn a_section_that_held_only_the_table_keeps_the_caret() {
    let first = "<w:p><w:pPr><w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr></w:pPr>\
        <w:r><w:t>first</w:t></w:r></w:p>";
    let ends = first.replace("first", "own end");
    for (body, text) in [
        (
            format!("{first}{}{ends}{}", grid(3, 3), p("last")),
            "own end",
        ),
        (format!("{first}{}", grid(3, 3)), ""),
    ] {
        let mut e = open(&fx::settings_docx(&body, A4, "", ""));
        let sections = e.undo.current().section_props().count();
        caret_in(&mut e, 1, 1);
        ok(&mut e, delete_table());
        assert_eq!(stands(&e), (text.to_string(), 0));
        assert_eq!(e.undo.current().section_props().count(), sections);
        let caret = e.selection.clone().expect("a caret").caret;
        assert_eq!(caret.path, bpos_top(1, 0).path);
    }
}

/// A table inside a cell: the caret goes on in that cell.
#[test]
fn a_nested_table_leaves_the_caret_in_its_cell() {
    let inner = grid(2, 2).replace("r0", "s0").replace("r1", "s1");
    let host = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"6000\"/></w:tblGrid><w:tr><w:tc>\
         <w:tcPr><w:tcW w:w=\"6000\" w:type=\"dxa\"/></w:tcPr>{}{inner}{}</w:tc></w:tr></w:tbl>",
        p("in the cell"),
        p("cell end")
    );
    let body = format!("{}{host}{}", p("before"), p("the end"));
    let nested = BridgeBlockPath {
        steps: vec![
            BridgePathStep::Block { idx: 1 },
            BridgePathStep::Cell { row: 0, col: 0 },
            BridgePathStep::Block { idx: 1 },
        ],
    };
    let inside = |row: u32, col: u32| {
        let mut path = nested.clone();
        path.steps.push(BridgePathStep::Cell { row, col });
        path.steps.push(BridgePathStep::Block { idx: 0 });
        BridgeLogicalPos { path, offset: 1 }
    };
    let row = Command::DeleteRow {
        table_path: nested.clone(),
        row: 1,
    };
    let whole = Command::DeleteTable {
        path: nested.clone(),
    };
    for (cmd, text, offset) in [(row, "s0c1", 4), (whole, "cell end", 0)] {
        let mut e = open(&fx::settings_docx(&body, A4, "", ""));
        select(&mut e, inside(1, 1), inside(1, 1));
        ok(&mut e, cmd);
        assert_eq!(stands(&e), (text.to_string(), offset));
    }
}

/// Merging selected cells used to leave everything from the table to the end
/// of the document selected: the next letter replaced it.
#[test]
fn merged_cells_hold_the_caret() {
    for (from, to) in [
        ((0, 0), (0, 2)),
        ((0, 1), (2, 2)),
        ((2, 2), (1, 0)),
        ((0, 2), (2, 2)),
    ] {
        let mut e = doc();
        select(&mut e, at(from.0, from.1, 0), at(to.0, to.1, 4));
        ok(
            &mut e,
            Command::MergeCells {
                table_path: table(),
                from_row: from.0,
                from_col: from.1,
                to_row: to.0,
                to_col: to.1,
            },
        );
        let (row, col) = (from.0.min(to.0), from.1.min(to.1));
        assert_eq!(stands(&e), (format!("r{row}c{col}"), 0));
        let text = "Q".to_string();
        ok(&mut e, Command::InsertText { at: None, text });
        let plain = e.undo.current().to_plain_text();
        assert!(plain.contains(&format!("Qr{row}c{col}")), "{plain}");
        assert!(plain.ends_with("behind\nmore\nthe end"), "{plain}");
    }
}

/// Issue #1249 — nor does the letter typed next take the cell beside them.
#[test]
fn merged_cells_leave_their_neighbour_alone_in_every_story() {
    for story in stories() {
        let mut e = doc_in(&story);
        select(&mut e, at(1, 0, 0), at(1, 1, 4));
        ok(
            &mut e,
            Command::MergeCells {
                table_path: table(),
                from_row: 1,
                from_col: 0,
                to_row: 1,
                to_col: 1,
            },
        );
        assert_eq!(stands(&e), ("r1c0".to_string(), 0), "{story:?}");
        let text = "Q".to_string();
        ok(&mut e, Command::InsertText { at: None, text });
        let plain = e.selection_doc().to_plain_text();
        let cells = ["r0c0", "Qr1c0", "r1c1", "r1c2", "r2c0"];
        assert!(
            cells.iter().all(|c| plain.contains(c)),
            "{story:?}: {plain}"
        );
    }
}

/// A new row or column is there to be written in, above and below, left and
/// right alike.
#[test]
fn a_new_row_or_column_takes_the_caret() {
    let row = |side| Command::InsertRow {
        table_path: table(),
        row: 1,
        side,
    };
    let column = |side| Command::InsertColumn {
        table_path: table(),
        col: 1,
        side,
    };
    for (cmd, place) in [
        (row(InsertSide::Before), (1, 1)),
        (row(InsertSide::After), (2, 1)),
        (column(InsertSide::Before), (1, 1)),
        (column(InsertSide::After), (1, 2)),
    ] {
        let mut e = doc();
        caret_in(&mut e, 1, 1);
        ok(&mut e, cmd.clone());
        assert_eq!(stands(&e), (String::new(), 0), "{cmd:?}");
        let caret = e.selection.clone().expect("a caret").caret;
        assert_eq!(caret, at(place.0, place.1, 0), "{cmd:?}");
    }
}

/// A command that names a table the caret is not in leaves the caret in its
/// own text, wherever that went.
#[test]
fn a_caret_outside_the_table_stays_in_its_text() {
    for (cmd, blocks) in [
        (delete_table(), 1),
        (delete_row(2), 2),
        (delete_column(0), 2),
    ] {
        for (block, text) in [(0, "before"), (3, "more")] {
            let mut e = doc();
            select(&mut e, bpos_top(block, 2), bpos_top(block, 2));
            ok(&mut e, cmd.clone());
            assert_eq!(stands(&e), (text.to_string(), 2), "{cmd:?}");
            let shown = if block == 0 { 0 } else { blocks + 1 };
            let caret = e.selection.clone().expect("a caret").caret;
            assert_eq!(caret, bpos_top(shown, 2), "{cmd:?}");
        }
    }
}

/// With review mode on nothing goes yet: the caret stands in the row that is
/// marked, and a column, which cannot be recorded, is refused.
#[test]
fn review_mode_leaves_the_caret_in_the_marked_rows() {
    for (cmd, text) in [(delete_row(2), "r2c1"), (delete_table(), "r0c0")] {
        let mut e = doc();
        track(&mut e, true);
        caret_in(&mut e, 2, 1);
        ok(&mut e, cmd);
        assert_eq!(stands(&e), (text.to_string(), 0));
    }
    let mut e = doc();
    track(&mut e, true);
    caret_in(&mut e, 2, 1);
    let depth = e.undo.depth();
    let evt = apply(&mut e, delete_column(1));
    assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
    assert_eq!(e.undo.depth(), depth);
}
