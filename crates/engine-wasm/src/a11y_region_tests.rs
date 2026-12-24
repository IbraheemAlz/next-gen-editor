//! Issue #216 — an edit in a note or a text box that stands in a table cell
//! (or a header) is sent as that region alone, whatever the table holds.

use super::a11y_delta::{diff_a11y, region_id};
use super::a11y_semantics_tests::apply_patches;
use super::note_container_tests::{inline_text_box, one_cell_table, para, para_with};
use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{A11yCell, A11yNode, A11yNote, A11yPatch, A11yRow, A11yStory, A11yTable, PathStep};

fn ok(e: &mut Engine, cmd: Command) {
    let label = format!("{cmd:?}");
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{label}: {evt:?}");
}

fn typed(e: &mut Engine, text: &str) {
    let text = text.into();
    ok(e, Command::InsertText { at: None, text });
}

/// A table of `rows` rows with text in each, the caret in the note of its
/// first cell.
fn in_a_cells_note(rows: u32) -> Engine {
    let mut e = engine_with(DocumentTree::from_text("before\nafter"));
    let cell = |row: u32| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                PathStep::Block { idx: 1 },
                PathStep::Cell { row, col: 0 },
                PathStep::Block { idx: 0 },
            ],
        },
        offset: 0,
    };
    let at = BridgeBlockPath {
        steps: vec![PathStep::Block { idx: 1 }],
    };
    ok(&mut e, Command::InsertTable { at, rows, cols: 1 });
    for row in 0..rows {
        let (at, text) = (Some(cell(row)), "what a cell says".into());
        ok(&mut e, Command::InsertText { at, text });
    }
    let at = Some(cell(0));
    ok(&mut e, Command::InsertFootnote { at });
    typed(&mut e, "note");
    e
}

#[test]
fn a_letter_in_a_cells_note_sends_the_note_alone() {
    let sent = |rows: u32| {
        let mut e = in_a_cells_note(rows);
        let mut mirror = Vec::new();
        apply_patches(&mut mirror, e.build_a11y_delta());
        typed(&mut e, "x");
        let patches = e.build_a11y_delta();
        let [A11yPatch::UpdateRegion { index, id, node }] = patches.as_slice() else {
            panic!("{patches:#?}");
        };
        assert_eq!((*index, id.as_str()), (1, "footnote-1"));
        assert_eq!(region_id(node), Some("footnote-1"));
        let bytes = serde_json::to_string(&patches).expect("json").len();
        apply_patches(&mut mirror, patches);
        assert_eq!(mirror, e.build_a11y_nodes());
        bytes
    };
    assert_eq!(sent(1), sent(60));
}

/// What is not inside a region is sent with its row (issue #1071).
#[test]
fn a_letter_in_the_cell_sends_the_row() {
    let mut e = in_a_cells_note(3);
    ok(&mut e, Command::ExitHeaderFooter);
    let _ = e.build_a11y_delta();
    typed(&mut e, "x");
    let patches = e.build_a11y_delta();
    let [A11yPatch::Rows { rows, .. }] = patches.as_slice() else {
        panic!("{patches:#?}");
    };
    assert_eq!(rows.len(), 1);
}

/// A text box is part of its row: the row is read again, the box alone is
/// sent.
#[test]
fn a_letter_in_a_cells_text_box_sends_the_text_box_alone() {
    let table = |text: &str| {
        let boxed = inline_text_box(para(text, &[]));
        engine::Block::Table(one_cell_table(para_with("cell", boxed, " text")))
    };
    let mut doc = DocumentTree::from_text("before");
    doc.blocks.push_back(table("box"));
    let mut e = engine_with(doc.clone());
    let mut mirror = Vec::new();
    apply_patches(&mut mirror, e.build_a11y_delta());
    doc.blocks.set(1, table("boxx"));
    e.undo.push(doc);
    let patches = e.build_a11y_delta();
    let [A11yPatch::UpdateRegion { index: 1, node, .. }] = patches.as_slice() else {
        panic!("{patches:#?}");
    };
    assert!(matches!(node, A11yNode::TextBox(_)), "{node:#?}");
    apply_patches(&mut mirror, patches);
    assert_eq!(mirror, e.build_a11y_nodes());
}

fn table(nodes: Vec<A11yNode>) -> A11yNode {
    let cell = |nodes| A11yCell {
        row: 0,
        col: 0,
        row_span: 1,
        col_span: 1,
        nodes,
    };
    A11yNode::Table(A11yTable {
        block_index: 0,
        rows: vec![A11yRow {
            cells: vec![cell(nodes)],
            header: false,
        }],
    })
}

fn text_box(id: &str, name: &str) -> A11yNode {
    A11yNode::TextBox(bridge::A11yTextBox {
        id: id.into(),
        name: Some(name.into()),
        description: None,
        nodes: Vec::new(),
    })
}

fn note(id: &str, marker: &str) -> A11yNode {
    A11yNode::Note(A11yNote {
        id: id.into(),
        marker: marker.into(),
        ..Default::default()
    })
}

/// Text boxes, nested tables and header parts alike; more than one at a time;
/// a region that came, went or changed its place takes its table along.
#[test]
fn every_region_that_changed_is_named_and_nothing_else_is() {
    let of = |a: &str, b: &str| {
        let nested = table(vec![note("footnote-2", b)]);
        vec![table(vec![text_box("0.0x0.0@3", a), nested])]
    };
    let ids = |was: &[A11yNode], now: &[A11yNode]| -> Option<Vec<String>> {
        let patches = diff_a11y(was, now);
        let mut mirror = was.to_vec();
        apply_patches(&mut mirror, patches.clone());
        assert_eq!(mirror, now);
        let id = |p: A11yPatch| match p {
            A11yPatch::UpdateRegion { id, .. } => Some(id),
            _ => None,
        };
        patches.into_iter().map(id).collect()
    };
    let was = of("a", "1");
    assert_eq!(ids(&was, &was), Some(vec![]));
    assert_eq!(ids(&was, &of("b", "1")), Some(vec!["0.0x0.0@3".into()]));
    assert_eq!(ids(&was, &of("a", "2")), Some(vec!["footnote-2".into()]));
    assert_eq!(ids(&was, &of("b", "2")).map(|v| v.len()), Some(2));
    assert_eq!(ids(&was, &[table(vec![text_box("0.0x0.0@3", "a")])]), None);
    let header = |name: &str| {
        vec![A11yNode::Story(A11yStory {
            header: true,
            rid: "rId1".into(),
            nodes: vec![text_box("h@0", name)],
        })]
    };
    assert_eq!(ids(&header("a"), &header("b")), Some(vec!["h@0".into()]));
}
