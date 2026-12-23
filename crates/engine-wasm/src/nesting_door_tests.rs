//! Issue #378 — the doors of the model's nesting bound, end to end through
//! the engine (`engine::nesting`): a crash-recovery snapshot nested past
//! `engine::MAX_TABLE_NESTING` table cells (or text boxes past
//! `engine::MAX_TEXT_BOX_NESTING`) is refused with a typed error before
//! anything walks it, a hostile HTML paste lands inside the bound at any
//! caret depth, and a document AT the bound — in every one of its stories
//! — survives every whole-document walker: layout, the a11y tree, plain
//! text, the clipboard, `.docx` save + re-read, PDF export, snapshot +
//! restore.
//!
//! Trees thousands of levels deep are built, encoded and DROPPED on a
//! thread with a big stack: the compiler's own `Drop` / `Clone` / serde
//! glue recurses per level. What the doors themselves run on such a tree
//! (`validate_payload`, `DocumentTree::nesting_excess`) is iterative.

use super::*;
use engine::{MAX_TABLE_NESTING, MAX_TEXT_BOX_NESTING, NestingExcess, NestingKind};

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    block_on(e.apply(cmd))
}

fn para(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.to_string(),
        ..Default::default()
    })
}

/// A one-cell table holding `blocks`.
fn wrap(blocks: Vec<engine::Block>) -> engine::Block {
    engine::Block::Table(engine::Table {
        grid: vec![2400],
        rows: vec![engine::TableRow {
            cells: vec![engine::TableCell {
                blocks,
                ..Default::default()
            }],
            ..Default::default()
        }],
        dirty: true,
        ..Default::default()
    })
}

/// `levels` one-cell tables, each cell a paragraph `level i` and the next
/// table, the innermost cell also `extra`; built inside out (no recursion).
/// The paragraph `level i` sits `i + 1` cells deep.
fn tower_with(levels: u32, extra: Vec<engine::Block>) -> engine::Block {
    let mut innermost = vec![para(&format!("level {}", levels - 1))];
    innermost.extend(extra);
    let mut block = wrap(innermost);
    for i in (0..levels - 1).rev() {
        block = wrap(vec![para(&format!("level {i}")), block]);
    }
    block
}

fn tower(levels: u32) -> engine::Block {
    tower_with(levels, Vec::new())
}

/// A paragraph anchoring a text box whose story is `body`.
fn boxed(body: Vec<engine::Block>) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: "\u{FFFC}".to_string(),
        inline_objects: vec![engine::InlineObject {
            at: 0,
            kind: engine::InlineKind::TextBox {
                width_emu: 1_828_800,
                height_emu: 914_400,
                story: Box::new(engine::TextBoxStory {
                    body,
                    ..Default::default()
                }),
            },
            anchor: None,
            source_xml: None,
        }],
        ..Default::default()
    })
}

fn doc_of(middle: engine::Block) -> DocumentTree {
    let mut doc = DocumentTree::new();
    doc.blocks.clear();
    doc.blocks.push_back(para("intro"));
    doc.blocks.push_back(middle);
    doc.blocks.push_back(para("outro"));
    doc
}

fn on_big_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(f)
        .expect("spawn")
        .join()
        .expect("join")
}

/// The snapshot of an engine whose undo history is `history` (oldest
/// first), encoded — and the engine dropped — on a big stack.
fn snapshot_of(history: impl FnOnce() -> Vec<DocumentTree> + Send + 'static) -> Vec<u8> {
    on_big_stack(move || {
        let mut docs = history().into_iter();
        let mut e = tests::test_engine_with_doc(docs.next().expect("a document"));
        for d in docs {
            e.undo.push(d);
        }
        e.snapshot_bytes().expect("encode")
    })
}

fn too_deep(depth: u32) -> SnapshotError {
    SnapshotError::NestingTooDeep(NestingExcess {
        kind: NestingKind::TableCells,
        depth,
    })
}

/// Issue #378 — the restore door: a snapshot whose tree nests past the
/// bound (current document or an undo step; tables or text boxes) is
/// refused with the typed error, and the engine keeps what it had. The
/// 5 000-level tree never reaches the decoder: `validate_payload` (also
/// iterative) refuses its container depth first.
#[test]
fn a_snapshot_nested_past_the_bound_is_refused_typed_and_changes_nothing() {
    /* The decode of a payload ~850 containers deep recurses per container
    (rmp-serde, under `MAX_PAYLOAD_DEPTH`): more than 2 MiB unoptimized. */
    on_big_stack(refused_snapshots);
}

fn refused_snapshots() {
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text("kept"));
    let depth = e.undo.depth();
    let mut refuse = |bytes: &[u8]| {
        let err = e.restore_from_bytes(bytes).expect_err("refused");
        assert_eq!(e.undo.current().to_plain_text(), "kept");
        assert_eq!(e.undo.depth(), depth);
        err
    };

    let one_past = snapshot_of(|| vec![doc_of(tower(MAX_TABLE_NESTING + 1))]);
    assert_eq!(refuse(&one_past), too_deep(MAX_TABLE_NESTING + 1));
    /* Deep, but under the payload's container-depth limit: only the
    nesting check stands between it and the walkers. */
    let deep = snapshot_of(|| vec![doc_of(tower(120))]);
    assert_eq!(refuse(&deep), too_deep(MAX_TABLE_NESTING + 1));
    /* An undo step, not the current document. */
    let in_history = snapshot_of(|| {
        vec![
            doc_of(tower(MAX_TABLE_NESTING + 1)),
            DocumentTree::from_text("shallow"),
        ]
    });
    assert_eq!(refuse(&in_history), too_deep(MAX_TABLE_NESTING + 1));
    /* A header story. */
    let in_header = snapshot_of(|| {
        let mut d = DocumentTree::from_text("body");
        d.headers
            .insert("rIdH".to_string(), vec![tower(MAX_TABLE_NESTING + 1)]);
        vec![d]
    });
    assert_eq!(refuse(&in_header), too_deep(MAX_TABLE_NESTING + 1));
    /* Text boxes three deep. */
    let boxes = snapshot_of(|| {
        let mut story = vec![para("innermost")];
        for _ in 0..=MAX_TEXT_BOX_NESTING {
            story = vec![boxed(story)];
        }
        vec![DocumentTree::from_blocks(story)]
    });
    assert_eq!(
        refuse(&boxes),
        SnapshotError::NestingTooDeep(NestingExcess {
            kind: NestingKind::TextBoxes,
            depth: MAX_TEXT_BOX_NESTING + 1,
        })
    );
    /* The hand-built 5 000-level tree. */
    let hostile = snapshot_of(|| vec![doc_of(tower(5_000))]);
    assert!(
        matches!(refuse(&hostile), SnapshotError::TooDeep { .. }),
        "the payload walk refuses it"
    );
}

/// Issue #378 — `Command::Recover` with a snapshot past the bound replays
/// onto a fresh document and says so (`snapshot_restored: false`), so the
/// shell's recovery scorer moves on to an older snapshot (#241 / #268).
#[test]
fn recover_reports_a_snapshot_past_the_bound_as_not_restored() {
    on_big_stack(recover_refusals);
}

fn recover_refusals() {
    for levels in [MAX_TABLE_NESTING + 1, 5_000] {
        let bytes = snapshot_of(move || vec![doc_of(tower(levels))]);
        let mut e = tests::test_engine_with_doc(DocumentTree::from_text("x"));
        let evt = apply(
            &mut e,
            Command::Recover {
                snapshot: bytes,
                log_tail: Vec::new(),
                renderer_downgrade: None,
                package: None,
            },
        );
        assert!(
            matches!(
                evt,
                Event::Recovered {
                    snapshot_restored: false,
                    ..
                }
            ),
            "{levels} levels: {evt:?}"
        );
        assert_eq!(e.undo.current().nesting_excess(), None);
    }
}

/// Issue #378 — a document AT the bound in every story (a full tower in
/// the body, in a text box, and in that box's own text box) restores, and
/// every whole-document walker answers on it: layout, the a11y tree,
/// plain text, the clipboard, `.docx` save (whose re-read keeps the
/// bound), PDF export, and a second snapshot round trip.
#[test]
fn a_document_at_the_bound_restores_and_every_walker_answers() {
    /* The deepest shape the doors let in: a full tower in the body and,
    beside it, a text box holding a full tower and a box with a third (a
    box in a CELL is reader-only, and the reader's 256-level XML cap keeps
    the cells around and inside it far fewer). */
    let at_bound = || {
        let inner_box = boxed(vec![tower(MAX_TABLE_NESTING)]);
        let mut doc = doc_of(tower(MAX_TABLE_NESTING));
        doc.blocks
            .push_back(boxed(vec![tower(MAX_TABLE_NESTING), inner_box]));
        doc
    };
    assert_eq!(at_bound().nesting_excess(), None);
    let bytes = snapshot_of(move || vec![at_bound()]);
    on_big_stack(move || {
        let mut e = tests::test_engine_with_doc(DocumentTree::from_text("x"));
        e.restore_from_bytes(&bytes)
            .expect("a document at the bound restores");
        assert_eq!(e.undo.current().nesting_excess(), None);
        e.build_pages(1.0, false, None).expect("layout");
        assert!(!e.build_a11y_nodes().is_empty());
        let plain = e.undo.current().to_plain_text();
        assert!(plain.contains("level 63"), "the deepest body cell's text");
        let _ = apply(&mut e, Command::SelectAll);
        assert!(matches!(
            e.do_get_selection_as_clipboard(true),
            Event::ClipboardPayload { .. }
        ));
        let Event::DocumentSaved { bytes: docx, .. } = e.save_docx_bytes("test") else {
            panic!("the save answers");
        };
        let reread = format_docx::read_docx(&docx).expect("the save re-reads");
        assert_eq!(reread.document.nesting_excess(), None);
        assert!(matches!(
            e.do_export_pdf(format_pdf::PdfProfile::Plain),
            Event::PdfExported { .. }
        ));
        let again = e.snapshot_bytes().expect("encode");
        let mut f = tests::test_engine_with_doc(DocumentTree::from_text("y"));
        f.restore_from_bytes(&again)
            .expect("its own snapshot restores");
    });
}

/// `[b(1), c(0,0)]` then `[b(1), c(0,0)]` per further level, then the
/// innermost paragraph `b(0)`: the caret in `level {levels - 1}` of a
/// [`doc_of`] tower.
fn innermost_caret(levels: u32) -> BridgeLogicalPos {
    let mut steps = Vec::new();
    for _ in 0..levels {
        steps.push(BridgePathStep::Block { idx: 1 });
        steps.push(BridgePathStep::Cell { row: 0, col: 0 });
    }
    steps.push(BridgePathStep::Block { idx: 0 });
    BridgeLogicalPos {
        path: BridgeBlockPath { steps },
        offset: 0,
    }
}

fn hostile_html(levels: usize, inner: &str) -> String {
    let mut html = "<table><tr><td>".repeat(levels);
    html.push_str(inner);
    html.push_str(&"</table>".repeat(levels));
    html
}

/// Issue #378 — the paste door: a hostile HTML tower pasted into a cell
/// already 40 (or 64) cells deep lands inside the bound — its grids down to
/// the room left, the rest as paragraphs, its innermost text kept — with
/// review mode off and on.
#[test]
fn a_hostile_paste_lands_inside_the_bound_at_any_caret_depth() {
    for (levels, tracked) in [(40, false), (40, true), (MAX_TABLE_NESTING, false)] {
        on_big_stack(move || {
            let mut e = tests::test_engine_with_doc(doc_of(tower(levels)));
            e.tracking_changes = tracked;
            let at = innermost_caret(levels);
            let set = apply(
                &mut e,
                Command::SetSelection {
                    range: BridgeLogicalRange {
                        start: at.clone(),
                        end: at.clone(),
                    },
                    caret: at,
                },
            );
            assert!(!matches!(set, Event::Error { .. }), "{set:?}");
            let evt = apply(
                &mut e,
                Command::PasteHtml {
                    html: hostile_html(5_000, "pasted deep"),
                },
            );
            assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
            let doc = e.undo.current();
            assert_eq!(
                doc.nesting_excess(),
                None,
                "{levels} levels, tracked {tracked}"
            );
            let deepest = engine::max_cell_depth(&doc.blocks.iter().cloned().collect::<Vec<_>>());
            assert_eq!(deepest, MAX_TABLE_NESTING);
            assert!(doc.to_plain_text().contains("pasted deep"));
        });
    }
}

/// Issue #378 — the fuzz-native sweep: the doors hold for every depth
/// around the bound through the real dispatcher (`apply_sync`), and the
/// `rpc_command` / `snapshot_decode` invariant (`check_invariants_for_fuzzing`,
/// which now includes the nesting bound) holds after every command.
#[cfg(feature = "fuzz-native")]
#[test]
fn the_nesting_doors_hold_across_a_depth_sweep() {
    on_big_stack(depth_sweep);
}

#[cfg(feature = "fuzz-native")]
fn depth_sweep() {
    let check = |e: &Engine, what: &str| {
        if let Err(msg) = e.check_invariants_for_fuzzing() {
            panic!("{what}: {msg}");
        }
    };
    let bound = MAX_TABLE_NESTING;
    for levels in [
        1,
        2,
        31,
        32,
        33,
        bound - 1,
        bound,
        bound + 1,
        bound + 2,
        100,
        120,
        1_000,
        5_000,
    ] {
        let bytes = snapshot_of(move || vec![doc_of(tower(levels))]);
        let mut e = Engine::new_headless(DocumentTree::from_text("seed"));
        let evt = e.apply_sync(Command::Recover {
            snapshot: bytes,
            log_tail: Vec::new(),
            renderer_downgrade: None,
            package: None,
        });
        let Event::Recovered {
            snapshot_restored, ..
        } = evt
        else {
            panic!("{levels} levels: {evt:?}");
        };
        assert_eq!(snapshot_restored, levels <= bound, "{levels} levels");
        check(&e, &format!("Recover {levels}"));
    }
    for levels in [1, bound - 1, bound, bound + 1, 2_000] {
        let mut e = Engine::new_headless(DocumentTree::from_text("seed"));
        let evt = e.apply_sync(Command::PasteHtml {
            html: hostile_html(levels as usize, "x"),
        });
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        check(&e, &format!("PasteHtml {levels}"));
    }
    /* `InsertTable` in the innermost cell, again and again: grids to the
    layout depth, refused after. */
    let mut e = Engine::new_headless(DocumentTree::from_text("seed"));
    let mut at = vec![BridgePathStep::Block { idx: 1 }];
    let mut refused = 0;
    for _ in 0..40 {
        let evt = e.apply_sync(Command::InsertTable {
            at: BridgeBlockPath { steps: at.clone() },
            rows: 1,
            cols: 1,
        });
        check(&e, "InsertTable");
        if matches!(evt, Event::Error { .. }) {
            refused += 1;
            continue;
        }
        /* The new table's first cell, then the slot after its paragraph. */
        at.push(BridgePathStep::Cell { row: 0, col: 0 });
        at.push(BridgePathStep::Block { idx: 1 });
    }
    assert_eq!(refused, 40 - MAX_TABLE_LAYOUT_DEPTH as usize);
}
