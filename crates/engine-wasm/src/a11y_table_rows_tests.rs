//! Issue #1071 — an edit in a table sends the screen reader the rows it
//! changed, never the table.

use super::*;
use crate::a11y_semantics_tests::apply_patches;
use crate::tests::test_engine_with_doc;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    match Box::pin(fut).as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn paragraph(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

/// A paragraph, a table of 200 rows of two cells, a paragraph.
fn long_table() -> DocumentTree {
    let row = |r: usize| engine::TableRow {
        cells: [format!("name {r}"), format!("{r}")]
            .iter()
            .map(|text| engine::TableCell {
                blocks: vec![paragraph(text)],
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let table = engine::Table {
        rows: (0..200).map(row).collect(),
        ..Default::default()
    };
    let blocks = [
        paragraph("above"),
        engine::Block::Table(table),
        paragraph("below"),
    ];
    DocumentTree {
        blocks: blocks.into_iter().collect(),
        ..Default::default()
    }
}

fn caret_in(e: &mut Engine, row: u32, col: u32, offset: u32) {
    let at = BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 1 },
                BridgePathStep::Cell { row, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset,
    };
    e.selection = Some(SelectionState {
        anchor: at.clone(),
        caret: at,
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
}

/// What the delta sends of rows: `(from, removed, sent)` per patch. Nothing
/// else may be in it.
fn rows_sent(delta: &[A11yPatch]) -> Vec<(u32, u32, usize)> {
    let rows = delta.iter().map(|p| match p {
        A11yPatch::Rows {
            index: 1,
            from,
            removed,
            rows,
        } => (*from, *removed, rows.len()),
        other => panic!("{other:?}"),
    });
    rows.collect()
}

#[test]
fn an_edit_in_a_table_sends_its_rows_alone() {
    let mut e = test_engine_with_doc(long_table());
    let mut mirror = Vec::new();
    apply_patches(&mut mirror, e.build_a11y_delta());
    let letter = || Command::InsertText {
        at: None,
        text: "x".into(),
    };
    let row = |side| Command::InsertRow {
        table_path: BridgeBlockPath::top(1),
        row: 120,
        side,
    };
    caret_in(&mut e, 120, 1, 0);
    let steps = [
        (letter(), vec![(120, 1, 1)]),
        (Command::SplitParagraph { at: None }, vec![(120, 1, 1)]),
        (Command::Undo, vec![(120, 1, 1)]),
        (row(bridge::InsertSide::After), vec![(121, 0, 1)]),
        (Command::Undo, vec![(121, 1, 0)]),
        (row(bridge::InsertSide::Before), vec![(120, 0, 1)]),
        (
            Command::DeleteRow {
                table_path: BridgeBlockPath::top(1),
                row: 0,
            },
            vec![(0, 1, 0)],
        ),
        /* A selection is no edit. */
        (Command::SelectAll, vec![]),
    ];
    for (cmd, sent) in steps {
        let what = format!("{cmd:?}");
        let answer = block_on(e.apply(cmd));
        assert!(!matches!(answer, Event::Error { .. }), "{what}: {answer:?}");
        let delta = e.build_a11y_delta();
        assert_eq!(rows_sent(&delta), sent, "{what}");
        apply_patches(&mut mirror, delta);
        assert!(mirror == e.build_a11y_nodes(), "{what}: the mirror");
    }
}

/// The formatting of the table reaches past the changed row: the style's last
/// row, the bands behind a new one.
#[test]
fn rows_that_read_otherwise_are_sent_too() {
    let mut doc = long_table();
    let bold = engine::TableStylePart {
        run: SpanStyle {
            bold: Some(true),
            ..Default::default()
        },
        ..Default::default()
    };
    let style = engine::TableStyle {
        id: "Bands".into(),
        parts: [(engine::TableRegion::Band1Horz, bold)].into(),
        ..Default::default()
    };
    doc.table_styles.insert("Bands".into(), style);
    if let Some(engine::Block::Table(t)) = doc.blocks.get_mut(1) {
        t.props.table_style_id = Some("Bands".into());
    }
    let mut e = test_engine_with_doc(doc);
    let mut mirror = Vec::new();
    apply_patches(&mut mirror, e.build_a11y_delta());
    caret_in(&mut e, 150, 0, 0);
    let text = Command::InsertText {
        at: None,
        text: "x".into(),
    };
    let row = Command::InsertRow {
        table_path: BridgeBlockPath::top(1),
        row: 150,
        side: bridge::InsertSide::After,
    };
    for cmd in [text, row, Command::Undo, Command::Undo] {
        let what = format!("{cmd:?}");
        block_on(e.apply(cmd));
        apply_patches(&mut mirror, e.build_a11y_delta());
        assert!(mirror == e.build_a11y_nodes(), "{what}: the mirror");
    }
}
