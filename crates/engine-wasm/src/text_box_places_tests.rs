//! Issue #162 - a text box can be put into, entered and edited in every place
//! that can hold one: the body, a table's cell, a header, a footer.

use super::picture_wrap_tests::{open_docx, saved};
use super::story_tab_tests::{apply, engine_with};
use super::text_box_object_tests::{content, depth, ok, para};
use super::*;
use bridge::ErrorKind;

const INSERT: Command = Command::InsertTextBox {
    at: None,
    width_emu: 1_828_800,
    height_emu: 914_400,
};

fn typed(text: &str) -> Command {
    Command::InsertText {
        at: None,
        text: text.into(),
    }
}

fn caret_to(path: EngineBlockPath) -> Command {
    let at = BridgeLogicalPos {
        path: engine_to_bridge_path(path),
        offset: 0,
    };
    Command::SetSelection {
        range: bridge::LogicalRange {
            start: at.clone(),
            end: at.clone(),
        },
        caret: at,
    }
}

fn cell(path: EngineBlockPath, col: u32) -> EngineBlockPath {
    path.push(EnginePathStep::Cell { row: 0, col })
        .push(EnginePathStep::Block(0))
}

/// The text of the box in the paragraph `host` of the body.
fn told(e: &Engine, host: &EngineBlockPath) -> String {
    let doc = e.undo.current();
    let at = doc
        .paragraph_at_path(host)
        .expect("the host")
        .inline_objects[0]
        .at;
    let story = doc.text_box_at(host, at).expect("a box");
    let text = |b: &engine::Block| b.as_paragraph().map(|p| p.text.clone());
    story
        .body
        .iter()
        .filter_map(text)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Two paragraphs around a table of one row; its first cell holds a table.
fn tables() -> DocumentTree {
    let doc = DocumentTree::from_blocks(vec![para("before"), para("after")]);
    let doc = doc.insert_table(EngineBlockPath::top(1), 1, 2);
    doc.insert_table(cell(EngineBlockPath::top(1), 0), 1, 1)
}

#[test]
fn a_box_is_put_into_a_cell_and_typed_into() {
    let mut e = engine_with(tables());
    let host = cell(EngineBlockPath::top(1), 1);
    ok(&mut e, caret_to(host.clone()));
    let before = (depth(&e), content(&e));
    ok(&mut e, INSERT);
    assert_eq!(depth(&e), before.0 + 1, "one step");
    ok(&mut e, typed("in a cell"));
    assert_eq!(told(&e, &host), "in a cell");

    let bytes = saved(&mut e);
    let mut again = engine_with(tables());
    ok(&mut again, open_docx(bytes));
    assert_eq!(told(&again, &host), "in a cell");

    ok(&mut e, Command::Undo);
    ok(&mut e, Command::Undo);
    assert_eq!(content(&e), before.1, "both steps back");
}

#[test]
fn a_table_inside_a_table_cannot_hold_one() {
    let mut e = engine_with(tables());
    ok(&mut e, caret_to(cell(cell(EngineBlockPath::top(1), 0), 0)));
    let before = (depth(&e), content(&e));
    let evt = apply(&mut e, INSERT);
    let Event::Error { kind, .. } = evt else {
        panic!("{evt:?}");
    };
    assert_eq!(kind, Some(ErrorKind::InTableCell));
    assert_eq!((depth(&e), content(&e)), before, "nothing changed");
}
