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
//!
//! Issue #694 — the snapshot decoder recurses per MessagePack container, so
//! `engine::snapshot::MAX_PAYLOAD_DEPTH` bounds it before it runs: hostile
//! towers are hand-built as BYTES here (no tree, no recursion) and refused
//! on a small stack, the deepest documents the doors admit are pinned
//! under the bound, and a release-profile `wasm-pack test` checks the decode
//! at the bound against the real wasm stack.

use super::*;
use engine::snapshot::{HEADER_LEN, MAX_PAYLOAD_DEPTH, payload_depth};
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
        }]
        .into(),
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
            drawing: None,
            look: None,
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

/// The bare MessagePack of `v`, as a snapshot payload spells it.
fn raw<T: ::serde::Serialize>(v: &T) -> Vec<u8> {
    engine::snapshot::encode(v).expect("encode")[HEADER_LEN..].to_vec()
}

/// `haystack` split around the one occurrence of `needle`.
fn split_around<'a>(haystack: &'a [u8], needle: &[u8]) -> (&'a [u8], &'a [u8]) {
    let at = haystack
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("the marker is encoded once");
    (&haystack[..at], &haystack[at + needle.len()..])
}

/// Issue #694 — the snapshot of an engine whose document is `wrap(marker)`
/// nested `levels` times, written straight as bytes: no tree is built, so
/// nothing recurses however deep it is. `wrap` must put exactly the block
/// it is given where the next level goes; the one-level snapshot (shallow:
/// no thread needed, so this also runs in wasm) is split at the marker
/// paragraph, and the tower is the wrapper's prefix `levels` times, the
/// marker, its suffix `levels` times.
fn nested_snapshot_bytes(wrap_one: fn(engine::Block) -> engine::Block, levels: usize) -> Vec<u8> {
    let marker = para("#694 innermost");
    let outer = wrap_one(marker.clone());
    let snap = tests::test_engine_with_doc(doc_of(outer.clone()))
        .snapshot_bytes()
        .expect("encode");
    splice_levels(&snap, &raw(&outer), &raw(&marker), levels)
}

/// `snap` with the one occurrence of `outer` (which holds `marker` once)
/// replaced by `outer`'s prefix `levels` times, `marker`, its suffix
/// `levels` times.
fn splice_levels(snap: &[u8], outer: &[u8], marker: &[u8], levels: usize) -> Vec<u8> {
    let (head, tail) = split_around(snap, outer);
    let (open, close) = split_around(outer, marker);
    let mut out = head.to_vec();
    for _ in 0..levels {
        out.extend_from_slice(open);
    }
    out.extend_from_slice(marker);
    for _ in 0..levels {
        out.extend_from_slice(close);
    }
    out.extend_from_slice(tail);
    out
}

/// Issue #378 x #382 — a snapshot whose one paragraph's direct properties
/// carry a chain of recorded property changes `levels` deep (each record's
/// recorded properties holding the next), spliced as bytes like
/// [`nested_snapshot_bytes`]: the model holds one level, so only a hostile
/// snapshot has a chain.
fn change_chain_snapshot_bytes(levels: usize) -> Vec<u8> {
    let marker = engine::ParaProperties {
        tab_stops: vec![engine::TabStop {
            position_pt: 694.5,
            ..Default::default()
        }],
        ..Default::default()
    };
    let wrap_one = |props: engine::ParaProperties| engine::ParaProperties {
        change: Some(Box::new(engine::ParaPropsChange {
            revision: engine::Revision {
                start: 0,
                end: 0,
                kind: engine::RevisionKind::FormatChange,
                author: "#694".into(),
                date: String::new(),
                id: None,
                prev_attrs: None,
                move_name: None,
            },
            style_id: None,
            props,
            list_item: None,
        })),
        ..Default::default()
    };
    let outer = wrap_one(marker.clone());
    let doc = DocumentTree::from_blocks([engine::Block::Paragraph(engine::Paragraph {
        text: "recorded".into(),
        direct_overrides: outer.clone(),
        ..Default::default()
    })]);
    let snap = tests::test_engine_with_doc(doc)
        .snapshot_bytes()
        .expect("encode");
    splice_levels(&snap, &raw(&outer), &raw(&marker), levels)
}

/// The recorded-change chain of the current document's first paragraph,
/// counted: how many typed levels a restore installed.
fn installed_change_levels(e: &Engine) -> usize {
    let doc = e.undo.current();
    let mut props = doc
        .blocks
        .front()
        .and_then(|b| b.as_paragraph())
        .map(|p| p.direct_overrides.clone());
    let mut levels = 0;
    while let Some(change) = props.and_then(|p| p.change) {
        levels += 1;
        props = Some(change.props);
    }
    levels
}

/// [`nested_snapshot_bytes`] for a [`doc_of`] tower `levels` tables deep.
fn tower_snapshot_bytes(levels: usize) -> Vec<u8> {
    nested_snapshot_bytes(|b| wrap(vec![b]), levels)
}

/// [`nested_snapshot_bytes`] for text boxes nested `levels` deep (each
/// box's story the next box's anchor paragraph).
fn box_tower_snapshot_bytes(levels: usize) -> Vec<u8> {
    nested_snapshot_bytes(|b| boxed(vec![b]), levels)
}

/// How deeply a snapshot's payload nests its containers.
fn depth_of(snapshot: &[u8]) -> Result<usize, SnapshotError> {
    payload_depth(&snapshot[HEADER_LEN..])
}

/// Issue #694 — the deepest [`doc_of`] tower whose snapshot the payload
/// bound admits (a table level is 7 containers).
fn deepest_admitted_tower() -> usize {
    deepest_admitted(tower_snapshot_bytes, 7)
}

/// The most `levels` for which `snapshot(levels)` stays under the payload
/// bound, one level costing `per_level` containers.
fn deepest_admitted(snapshot: fn(usize) -> Vec<u8>, per_level: usize) -> usize {
    let one = depth_of(&snapshot(1)).expect("one level");
    assert_eq!(depth_of(&snapshot(2)), Ok(one + per_level));
    let deepest = 1 + (MAX_PAYLOAD_DEPTH - one) / per_level;
    assert!(depth_of(&snapshot(deepest)).expect("admitted") <= MAX_PAYLOAD_DEPTH);
    assert!(matches!(
        depth_of(&snapshot(deepest + 1)),
        Err(SnapshotError::TooDeep { .. })
    ));
    deepest
}

/// Runs `f` with `spend` bytes of the (wasm shadow) stack already used:
/// the frames of the callers a real dispatch has above the code under
/// test. Recursion with a fixed pad per frame, so the spend is exact to a
/// frame.
#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
fn with_stack_spent<R>(spend: usize, f: &mut dyn FnMut() -> R) -> R {
    #[inline(never)]
    fn burn<R>(floor: usize, f: &mut dyn FnMut() -> R) -> R {
        let pad = [0u8; 2048];
        let here = std::hint::black_box(&pad) as *const [u8; 2048] as usize;
        let r = if here > floor { burn(floor, f) } else { f() };
        std::hint::black_box(&pad);
        r
    }
    let probe = 0u8;
    let top = std::hint::black_box(&probe) as *const u8 as usize;
    /* The stack sits below the data (`--stack-first`, rustc's wasm32
    default): an address on it is what is left, and running off its bottom
    traps instead of corrupting statics. */
    assert!(top <= STACK, "stack-first layout expected, stack top {top}");
    burn(top.saturating_sub(spend), f)
}

/// The stack `.cargo/config.toml` gives the module.
#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
const STACK: usize = 4 << 20;

/// Issue #694 — the payload bound against the real stack, in the release
/// profile (a dev build spends several times more stack per frame, so CI's
/// dev-profile `wasm-pack test` does not build this — run `wasm-pack test
/// --release --headless --chrome crates/engine-wasm` when the bound, the
/// model or the toolchain moves): `Command::Recover` with the costliest
/// payloads the bound admits — a table tower 72 levels deep and a text-box
/// tower 63 deep — decodes them and refuses them typed (`snapshot_restored:
/// false`) with half of the stack already used. What a level costs depends
/// on what the compiler inlined: the frames of one text box add up to
/// 15 KiB in this test's module and to 7.5 KiB in the shipped one, whose
/// own numbers are at [`MAX_PAYLOAD_DEPTH`]. The #382 change record is the
/// model's third recursive type; a chain of them (decoded one typed level
/// deep, the rest skipped untyped) restores under the same budget.
#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
#[wasm_bindgen_test::wasm_bindgen_test]
fn decode_at_the_payload_depth_fits_the_wasm_stack() {
    /// Far more than the frames above the decoder use.
    const STACK_SPENT_BY_CALLERS: usize = STACK / 2;
    let tables = tower_snapshot_bytes(deepest_admitted_tower());
    let boxes = box_tower_snapshot_bytes(deepest_admitted(box_tower_snapshot_bytes, 8));
    let changes = change_chain_snapshot_bytes(deepest_admitted(change_chain_snapshot_bytes, 2));
    {
        let mut e = tests::test_engine_with_doc(DocumentTree::from_text("kept"));
        let evt = with_stack_spent(STACK_SPENT_BY_CALLERS, &mut || {
            apply(
                &mut e,
                Command::Recover {
                    snapshot: changes.clone(),
                    log_tail: Vec::new(),
                    renderer_downgrade: None,
                    package: None,
                },
            )
        });
        assert!(
            matches!(
                evt,
                Event::Recovered {
                    snapshot_restored: true,
                    ..
                }
            ),
            "change chain: {evt:?}"
        );
        assert_eq!(installed_change_levels(&e), 1);
    }
    for (what, bytes) in [("tables", tables), ("text boxes", boxes)] {
        let mut e = tests::test_engine_with_doc(DocumentTree::from_text("kept"));
        let evt = with_stack_spent(STACK_SPENT_BY_CALLERS, &mut || {
            apply(
                &mut e,
                Command::Recover {
                    snapshot: bytes.clone(),
                    log_tail: Vec::new(),
                    renderer_downgrade: None,
                    package: None,
                },
            )
        });
        assert!(
            matches!(
                evt,
                Event::Recovered {
                    snapshot_restored: false,
                    ..
                }
            ),
            "{what}: {evt:?}"
        );
    }
}

fn too_deep(depth: u32) -> SnapshotError {
    SnapshotError::NestingTooDeep(NestingExcess {
        kind: NestingKind::TableCells,
        depth,
    })
}

/// Issue #378 — the restore door: a snapshot whose tree nests past the
/// bound (current document or an undo step; tables or text boxes) is
/// refused with the typed error, and the engine keeps what it had.
#[test]
fn a_snapshot_nested_past_the_bound_is_refused_typed_and_changes_nothing() {
    /* The decode of a payload ~500 containers deep recurses per container
    (`engine::msgpack`, under `MAX_PAYLOAD_DEPTH`): some MiB unoptimized. */
    on_big_stack(refused_snapshots);
}

/// Issue #694 — a snapshot nested past the payload bound never reaches the
/// recursive decoder: a hand-built tower 5 000 tables (or text boxes) deep
/// is refused by `restore` and by `Command::Recover` on a 1 MiB stack
/// (decoding it would take hundreds of MiB unoptimized, over 35 MiB in the
/// shipped wasm). The first tower past the bound is refused the same way.
#[test]
fn a_snapshot_past_the_payload_bound_is_refused_before_it_is_decoded() {
    let past = tower_snapshot_bytes(deepest_admitted_tower() + 1);
    let hostile = tower_snapshot_bytes(5_000);
    let boxes_past = box_tower_snapshot_bytes(deepest_admitted(box_tower_snapshot_bytes, 8) + 1);
    let hostile_boxes = box_tower_snapshot_bytes(5_000);
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn_scoped(s, || {
                for bytes in [&past, &hostile, &boxes_past, &hostile_boxes] {
                    let mut e = tests::test_engine_with_doc(DocumentTree::from_text("kept"));
                    let err = e.restore_from_bytes(bytes).expect_err("refused");
                    assert!(matches!(err, SnapshotError::TooDeep { .. }), "{err:?}");
                    assert_eq!(e.undo.current().to_plain_text(), "kept");
                    let evt = apply(
                        &mut e,
                        Command::Recover {
                            snapshot: bytes.clone(),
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
                        "{evt:?}"
                    );
                }
            })
            .expect("spawn")
            .join()
            .expect("join");
    });
}

/// Issues #378 / #382 — a recorded property change holds no change (the
/// model's rule, the reader's too): a snapshot carrying a chain of them,
/// as deep as the payload bound allows, restores with ONE typed level —
/// the decoder skips the rest untyped (the release-profile wasm test below
/// measures that against the real stack) — and a chain past the bound
/// (5 000 records) is refused before it is decoded, on a 1 MiB stack.
#[test]
fn a_chain_of_recorded_property_changes_restores_one_level_deep() {
    let deepest = deepest_admitted(change_chain_snapshot_bytes, 2);
    assert!(deepest > 200);
    let admitted = change_chain_snapshot_bytes(deepest);
    /* The skipped records still cost the decoder a frame chain per
    container (bounded by the payload bound): unoptimized, more than this
    test thread's 2 MiB. */
    on_big_stack(move || {
        let mut e = tests::test_engine_with_doc(DocumentTree::from_text("kept"));
        e.restore_from_bytes(&admitted).expect("restores");
        assert_eq!(installed_change_levels(&e), 1);
        assert_eq!(e.undo.current().to_plain_text(), "recorded");
    });
    let hostile = change_chain_snapshot_bytes(5_000);
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn_scoped(s, || {
                let mut e = tests::test_engine_with_doc(DocumentTree::from_text("kept"));
                let err = e.restore_from_bytes(&hostile).expect_err("refused");
                assert!(matches!(err, SnapshotError::TooDeep { .. }), "{err:?}");
                assert_eq!(e.undo.current().to_plain_text(), "kept");
            })
            .expect("spawn")
            .join()
            .expect("join");
    });
}

/// Issue #694 — what the payload bound leaves room for: the deepest
/// documents the doors admit — a tower at the model bound in the body and
/// in a text box in a text box (`at_bound` of the walker test), a tower at
/// the bound whose innermost cell holds the reader's richest leaf content
/// (nested text boxes with pictures; a box in a cell is reader-only), and
/// one whose innermost paragraph carries a recorded property change
/// (#382: borders and tabs inside the recorded `<w:pPr>`) — encode under
/// `MAX_PAYLOAD_DEPTH`.
#[test]
fn the_deepest_documents_the_doors_admit_fit_under_the_payload_bound() {
    let fixture = |name: &str| {
        let path = format!(
            "{}/../format-docx/tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let doc = format_docx::read_docx(&bytes).expect("reads").document;
        doc.blocks.iter().cloned().collect::<Vec<_>>()
    };
    let mut shapes = vec![(
        "at the bound in every story",
        snapshot_of(|| vec![at_bound()]),
    )];
    for name in ["text_boxes_nested.docx", "text_box_pictures.docx"] {
        let leaf = fixture(name);
        shapes.push((
            name,
            snapshot_of(move || vec![doc_of(tower_with(MAX_TABLE_NESTING, leaf))]),
        ));
    }
    let recorded = engine::Block::Paragraph(engine::Paragraph {
        text: "recorded".into(),
        direct_overrides: engine::ParaProperties {
            change: Some(Box::new(engine::ParaPropsChange {
                revision: engine::Revision {
                    start: 0,
                    end: 0,
                    kind: engine::RevisionKind::FormatChange,
                    author: "Ann".into(),
                    date: String::new(),
                    id: Some(7),
                    prev_attrs: None,
                    move_name: None,
                },
                style_id: Some("Quote".into()),
                props: engine::ParaProperties {
                    borders: Some(engine::CellBorders {
                        top: Some(engine::BorderStroke {
                            size_eighth_pt: 4,
                            ..Default::default()
                        }),
                        ..Default::default()
                    }),
                    tab_stops: vec![engine::TabStop::default()],
                    ..Default::default()
                },
                list_item: None,
            })),
            ..Default::default()
        },
        ..Default::default()
    });
    shapes.push((
        "a recorded property change at the bound in a box in a box",
        snapshot_of(move || {
            let tower = tower_with(MAX_TABLE_NESTING, vec![recorded]);
            vec![DocumentTree::from_blocks([boxed(vec![boxed(vec![tower])])])]
        }),
    ));
    for (what, bytes) in shapes {
        let depth = depth_of(&bytes).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert!(
            depth > MAX_TABLE_NESTING as usize * 7 && depth <= MAX_PAYLOAD_DEPTH,
            "{what}: {depth} containers deep"
        );
    }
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
    /* The deepest tower under the payload's container-depth bound: only
    the nesting check stands between it and the walkers. */
    let deepest = deepest_admitted_tower() as u32;
    assert!(deepest > MAX_TABLE_NESTING + 1);
    let deep = snapshot_of(move || vec![doc_of(tower(deepest))]);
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
    /* A tower one level past the payload bound (5 000 levels: the test
    below, on a small stack). */
    let past = snapshot_of(move || vec![doc_of(tower(deepest + 1))]);
    assert!(
        matches!(refuse(&past), SnapshotError::TooDeep { .. }),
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
        let bytes = tower_snapshot_bytes(levels as usize);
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

/// A document at the bound in every story: a full tower in the body and,
/// beside it, a text box holding a full tower and a box with a third (a
/// box in a CELL is reader-only: the leaf shapes of
/// `the_deepest_documents_the_doors_admit_fit_under_the_payload_bound`).
fn at_bound() -> DocumentTree {
    let inner_box = boxed(vec![tower(MAX_TABLE_NESTING)]);
    let mut doc = doc_of(tower(MAX_TABLE_NESTING));
    doc.blocks
        .push_back(boxed(vec![tower(MAX_TABLE_NESTING), inner_box]));
    doc
}

/// Issue #378 — a document AT the bound in every story (a full tower in
/// the body, in a text box, and in that box's own text box) restores, and
/// every whole-document walker answers on it: layout, the a11y tree,
/// plain text, the clipboard, `.docx` save (whose re-read keeps the
/// bound), PDF export, and a second snapshot round trip.
#[test]
fn a_document_at_the_bound_restores_and_every_walker_answers() {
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
                    media: Vec::new(),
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
            media: Vec::new(),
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
