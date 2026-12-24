//! Issue #1071 — the undo steps a recovery snapshot carries are weighed with
//! the cells of the tables: a table is one block of the body, and nine copies
//! of a long one are more than the browser's store takes.

use super::*;
use crate::tests::test_engine_with_doc;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    match Box::pin(fut).as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn paragraph(text: String) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text,
        ..Default::default()
    })
}

/// A paragraph and a table of `rows` rows of three cells.
fn with_table(rows: usize) -> DocumentTree {
    let row = |r: usize| engine::TableRow {
        cells: vec![
            engine::TableCell {
                blocks: vec![paragraph(format!("cell {r}"))],
                ..Default::default()
            };
            3
        ],
        ..Default::default()
    };
    let table = engine::Table {
        rows: (0..rows).map(row).collect(),
        ..Default::default()
    };
    let blocks = [paragraph("above".into()), engine::Block::Table(table)];
    DocumentTree {
        blocks: blocks.into_iter().collect(),
        ..Default::default()
    }
}

fn snapshot(e: &mut Engine) -> Vec<u8> {
    let cmd = Command::Snapshot {
        seq: Some(1),
        detach_package: Some(true),
        known_package_hash: None,
        detach_parts: None,
    };
    match block_on(e.apply(cmd)) {
        Event::Snapshot { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_long_table_is_written_down_once() {
    for (rows, entries) in [(4, 9), (300, 2), (900, 1)] {
        let mut e = test_engine_with_doc(with_table(rows));
        let before = snapshot(&mut e).len();
        for bold in [true, false, true, false, true, false, true, false, true] {
            let at = bpos_top(0, 0);
            let cmd = Command::ApplyFormatting {
                range: Some(BridgeLogicalRange {
                    start: at.clone(),
                    end: BridgeLogicalPos { offset: 5, ..at },
                }),
                attrs: TextAttrsPatch {
                    bold: Some(bold),
                    ..Default::default()
                },
            };
            let answer = block_on(e.apply(cmd));
            assert!(!matches!(answer, Event::Error { .. }), "{answer:?}");
        }
        assert_eq!(e.undo.depth(), 10);
        assert_eq!(e.snapshot_undo_window(), (entries - 1, 0), "{rows} rows");
        let bytes = snapshot(&mut e);
        /* The entries are the document again, each. */
        let copies = bytes.len() as f64 / before as f64;
        assert!(
            (copies - entries as f64).abs() < 0.5,
            "{rows} rows: {copies} copies"
        );

        let doc = e.undo.current().clone();
        let mut fresh = test_engine_with_doc(DocumentTree::default());
        fresh.restore_from_bytes(&bytes).expect("restores");
        let text = |d: &DocumentTree| serde_json::to_string(&d.blocks).expect("json");
        assert!(text(fresh.undo.current()) == text(&doc), "{rows} rows");
    }
}

/// Issue #1428 — after a run of Ctrl+Z every step that Ctrl+Y brings back was
/// written as well, each the whole document.
#[test]
fn a_run_of_undo_does_not_fill_the_snapshot() {
    let mut e = test_engine_with_doc(with_table(300));
    let one = snapshot(&mut e).len();
    for step in 0..40 {
        let cmd = match step {
            0..20 => Command::SplitParagraph {
                at: Some(bpos_top(0, 0)),
            },
            _ => Command::Undo,
        };
        let answer = block_on(e.apply(cmd));
        assert!(!matches!(answer, Event::Error { .. }), "{answer:?}");
    }
    assert_eq!((e.undo.depth(), e.undo.can_undo()), (21, false));
    let copies = snapshot(&mut e).len() as f64 / one as f64;
    assert!((copies - 3.0).abs() < 0.5, "{copies} copies");
}

/// The bytes get their room at once, those of the package too: a document this
/// large must not leave the heap a multiple of itself.
#[test]
fn a_snapshot_is_counted_before_it_is_written() {
    let mut doc = with_table(300);
    doc.source_package = Some(std::sync::Arc::new(engine::SourcePackage {
        entries: vec![engine::PackageEntry {
            name: "word/document.xml".into(),
            data: vec![b'x'; 100_000].into(),
            media_ref: None,
        }],
        ..Default::default()
    }));
    let e = test_engine_with_doc(doc);
    let detach = snapshot_apart::Detach {
        package: true,
        parts: false,
    };
    let snapshot = e.snapshot_apart(detach, None).expect("encodes");
    let package = snapshot.package.expect("not stored yet");
    assert!(snapshot.package_hash.is_some() && package.len() > 100_000);
    for (what, bytes) in [("document", snapshot.bytes), ("package", package)] {
        assert_eq!(bytes.capacity(), bytes.len(), "{what}");
    }
}
