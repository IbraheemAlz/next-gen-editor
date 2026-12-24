//! Issues #686 / #687 / #679 - the restore door of a paragraph's BYTE
//! OFFSET tables and of the drawing / table measures.
//!
//! A crash-recovery snapshot is installed from bytes nothing guarded. Its
//! `StyleRun { start, end }`, `InlineObject::at`, hyperlink / field /
//! revision ranges and comment anchors are plain integers: a span past its
//! text or inside a multi-byte character used to reach the HTML serializer
//! (`html.rs` `emit_paragraph` slices `p.text[start..hi]` with them), so the
//! next copy / clipboard prefetch trapped the worker - and crash recovery
//! restored the same snapshot again. `Engine::restore_snapshot` now runs
//! `DocumentTree::repair_text_offsets` over every undo-window entry (body,
//! cells at any depth, text boxes, headers, footers, notes, comment
//! anchors), and `check_invariants_for_fuzzing` checks what it guarantees.
//!
//! Gated on `fuzz-native` like the other bridge-level tests that drive real
//! `Command`s (`Engine::apply_sync`, the fuzz invariants).

use super::*;
use engine::{
    Block, Field, FloatAnchor, FloatOffset, Hyperlink, InlineKind, InlineObject, Paragraph,
    Revision, RevisionKind, StyleRun, Table, TableCell, TableRow, TextBoxStory,
};

fn bold() -> SpanStyle {
    SpanStyle {
        bold: Some(true),
        ..Default::default()
    }
}

fn span(start: u32, end: u32) -> StyleRun {
    StyleRun {
        start,
        end,
        style: bold(),
    }
}

fn revision(start: u32, end: u32) -> Revision {
    Revision {
        start,
        end,
        kind: RevisionKind::Insert,
        author: "Mallory".to_string(),
        date: String::new(),
        id: None,
        prev_attrs: None,
        move_name: None,
    }
}

fn picture(at: u32) -> InlineObject {
    InlineObject {
        at,
        kind: InlineKind::Image {
            rel_id: "rIdX".to_string(),
            width_emu: 914_400,
            height_emu: 914_400,
            media_key: None,
            framing: Default::default(),
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    }
}

fn para(text: &str) -> Paragraph {
    Paragraph {
        text: text.to_string(),
        ..Default::default()
    }
}

/// Snapshot `doc` with a headless engine and restore it into a fresh one,
/// the way `Command::Recover` does.
fn restored(doc: DocumentTree) -> Engine {
    let bytes = Engine::new_headless(doc)
        .snapshot_bytes()
        .expect("snapshot");
    let mut e = Engine::new_headless(DocumentTree::from_text("fresh"));
    e.restore_for_fuzzing(&bytes, None).expect("restore");
    e
}

/// Select all and copy, as the shell's clipboard prefetch / Ctrl+C do.
fn copy_all(e: &mut Engine) -> Event {
    let _ = e.apply_sync(Command::SelectAll);
    e.apply_sync(Command::GetSelectionAsClipboard {
        include_docx: Some(true),
    })
}

fn plain(evt: &Event) -> &str {
    match evt {
        Event::ClipboardPayload { plain, .. } => plain,
        other => panic!("expected ClipboardPayload, got {other:?}"),
    }
}

/// Three body paragraphs; the MIDDLE one (cloned whole by `slice_targets`,
/// so its spans reach the serializer untouched) is `middle`.
fn three(middle: Paragraph) -> DocumentTree {
    DocumentTree::from_blocks([
        Block::Paragraph(para("first")),
        Block::Paragraph(middle),
        Block::Paragraph(para("last")),
    ])
}

/// The issue's own shape: a span ending four billion bytes into a
/// three-byte paragraph. Copying the restored document used to trap
/// (`byte index 4000000000 is out of bounds`).
#[test]
fn a_restored_span_past_its_text_is_clamped_and_copy_survives() {
    let mut mid = para("abc");
    mid.spans.push(span(0, 4_000_000_000));
    let mut e = restored(three(mid));
    e.check_invariants_for_fuzzing().expect("invariants");
    let evt = copy_all(&mut e);
    assert_eq!(plain(&evt), "first\nabc\nlast");
    let p = e.undo.current().nth_paragraph(1).expect("paragraph");
    assert_eq!((p.spans[0].start, p.spans[0].end), (0, 3));
}

/// A span ending inside `é` (`not a char boundary`) snaps down to the
/// character's start; one left empty goes.
#[test]
fn a_restored_span_inside_a_character_snaps_to_its_boundary() {
    let mut mid = para("xéy");
    mid.spans.push(span(0, 2));
    mid.spans.push(span(2, 2));
    mid.spans.push(span(1, 2));
    let mut e = restored(three(mid));
    e.check_invariants_for_fuzzing().expect("invariants");
    let evt = copy_all(&mut e);
    assert_eq!(plain(&evt), "first\nxéy\nlast");
    let p = e.undo.current().nth_paragraph(1).expect("paragraph");
    let ranges: Vec<(u32, u32)> = p.spans.iter().map(|s| (s.start, s.end)).collect();
    assert_eq!(
        ranges,
        vec![(0, 1)],
        "[0,2) -> [0,1); [2,2) and [1,2) -> empty"
    );
}

/// Unsorted / overlapping spans come back sorted and disjoint (the model's
/// "non-overlapping, sorted by start" rule the serializer walks by).
#[test]
fn restored_spans_are_sorted_and_made_disjoint() {
    let mut mid = para("abcdefgh");
    mid.spans.push(span(4, 8));
    mid.spans.push(span(0, 6));
    let e = restored(three(mid));
    e.check_invariants_for_fuzzing().expect("invariants");
    let p = e.undo.current().nth_paragraph(1).expect("paragraph");
    let ranges: Vec<(u32, u32)> = p.spans.iter().map(|s| (s.start, s.end)).collect();
    assert_eq!(ranges, vec![(0, 6), (6, 8)]);
}

/// An inline object whose `at` is not the start of a U+FFFC (inside `é`,
/// on a letter, past the text, or a second object on one sentinel) is
/// dropped: the serializer resumes at `at + 3`, which lands mid-character
/// for anything but the 3-byte sentinel.
#[test]
fn a_restored_object_off_its_sentinel_is_dropped() {
    let text = "é\u{FFFC}b";
    let mut mid = para(text);
    let sentinel = "é".len() as u32;
    mid.inline_objects = vec![
        picture(1),            // inside é
        picture(sentinel),     // on the sentinel: kept
        picture(sentinel),     // a second object on the same sentinel
        picture(sentinel + 3), // on `b`
        picture(99),           // past the text
    ];
    let mut e = restored(three(mid));
    e.check_invariants_for_fuzzing().expect("invariants");
    let evt = copy_all(&mut e);
    assert!(plain(&evt).starts_with("first\né"), "{evt:?}");
    let p = e.undo.current().nth_paragraph(1).expect("paragraph");
    let ats: Vec<u32> = p.inline_objects.iter().map(|o| o.at).collect();
    assert_eq!(ats, vec![sentinel]);
}

/// Hyperlink and field ranges are held to the text too; an emptied link
/// goes, a field keeps its (possibly empty) cached result.
#[test]
fn restored_hyperlink_and_field_ranges_are_clamped() {
    let mut mid = para("aé");
    mid.hyperlinks.push(Hyperlink {
        start: 2,
        end: 2,
        target: "https://example.invalid".into(),
        ..Default::default()
    });
    mid.hyperlinks.push(Hyperlink {
        start: 0,
        end: 77,
        target: "https://example.invalid".into(),
        ..Default::default()
    });
    mid.fields.push(Field {
        start: 9,
        end: 2,
        instruction: "PAGE".into(),
        span: None,
        source: None,
    });
    let mut e = restored(three(mid));
    e.check_invariants_for_fuzzing().expect("invariants");
    let _ = copy_all(&mut e);
    let p = e.undo.current().nth_paragraph(1).expect("paragraph");
    let links: Vec<(u32, u32)> = p.hyperlinks.iter().map(|h| (h.start, h.end)).collect();
    assert_eq!(links, vec![(0, 3)]);
    assert_eq!((p.fields[0].start, p.fields[0].end), (1, 1));
}

/// Issue #687 items 1-2 - the repair reaches every story: a table cell, a
/// text-box story, a header and a footnote; revision ranges included (the
/// old `repair_revision_ranges` skipped text boxes).
#[test]
fn the_repair_reaches_cells_text_boxes_headers_and_notes() {
    let hostile = || {
        let mut p = para("aé");
        p.spans.push(span(0, 2));
        p.revisions.push(revision(1, 50));
        p
    };
    let cell = TableCell {
        blocks: vec![Block::Paragraph(hostile())],
        ..Default::default()
    };
    let table = Table {
        grid: vec![2000],
        rows: vec![TableRow {
            cells: vec![cell],
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    };
    let mut host = para("\u{FFFC}");
    host.inline_objects.push(InlineObject {
        at: 0,
        kind: InlineKind::TextBox {
            width_emu: 914_400,
            height_emu: 457_200,
            story: Box::new(TextBoxStory {
                body: vec![Block::Paragraph(hostile())],
                ..Default::default()
            }),
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    let mut doc = DocumentTree::from_blocks([
        Block::Paragraph(para("lead")),
        Block::Table(table),
        Block::Paragraph(host),
        Block::Paragraph(para("tail")),
    ]);
    doc.headers
        .insert("rIdH".into(), vec![Block::Paragraph(hostile())]);
    doc.footnote_stories.insert(
        1,
        engine::NoteStory {
            body: vec![Block::Paragraph(hostile())],
            ..Default::default()
        },
    );
    assert!(engine::check_text_offsets(&doc).is_err());
    let mut e = restored(doc);
    e.check_invariants_for_fuzzing().expect("invariants");
    assert_eq!(engine::check_text_offsets(e.undo.current()), Ok(()));
    let _ = copy_all(&mut e);
}

/// Every undo-window entry is repaired, not only the current one: an Undo
/// after the restore must not bring a hostile span back.
#[test]
fn every_undo_entry_is_repaired() {
    let mut mid = para("abc");
    mid.spans.push(span(0, 4_000_000_000));
    let mut session = Engine::new_headless(three(mid));
    let _ = session.apply_sync(Command::SetSelection {
        range: BridgeLogicalRange {
            start: bpos_top(0, 0),
            end: bpos_top(0, 0),
        },
        caret: bpos_top(0, 0),
    });
    let _ = session.apply_sync(Command::InsertText {
        at: None,
        text: "Z".into(),
    });
    let bytes = session.snapshot_bytes().expect("snapshot");
    let mut e = Engine::new_headless(DocumentTree::from_text("fresh"));
    e.restore_for_fuzzing(&bytes, None).expect("restore");
    e.check_invariants_for_fuzzing().expect("invariants");
    let _ = e.apply_sync(Command::Undo);
    assert_eq!(
        e.undo.current().nth_paragraph(0).map(|p| p.text.as_str()),
        Some("first")
    );
    e.check_invariants_for_fuzzing()
        .expect("invariants after undo");
    let evt = copy_all(&mut e);
    assert_eq!(plain(&evt), "first\nabc\nlast");
}

/// Comment anchors: an end whose path addresses no paragraph drops the
/// range; an offset past its paragraph is clamped.
#[test]
fn restored_comment_ranges_are_held_to_the_document() {
    let mut doc = three(para("abc"));
    doc.comment_defs.insert(1, engine::CommentDef::default());
    doc.comment_defs.insert(2, engine::CommentDef::default());
    doc.comment_ranges.push(engine::CommentRange {
        id: 1,
        start: engine::LogicalPos {
            path: engine::BlockPath::top(1),
            offset: 1,
        },
        end: engine::LogicalPos {
            path: engine::BlockPath::top(1),
            offset: 4_000_000,
        },
    });
    doc.comment_ranges.push(engine::CommentRange {
        id: 2,
        start: engine::LogicalPos {
            path: engine::BlockPath::top(0),
            offset: 0,
        },
        end: engine::LogicalPos {
            path: engine::BlockPath::top(77),
            offset: 0,
        },
    });
    assert!(engine::check_text_offsets(&doc).is_err());
    let mut e = restored(doc);
    e.check_invariants_for_fuzzing().expect("invariants");
    let ranges = &e.undo.current().comment_ranges;
    assert_eq!(ranges.len(), 1);
    assert_eq!((ranges[0].id, ranges[0].end.offset), (1, 3));
    let _ = copy_all(&mut e);
}

/// The count reaches `Event::Recovered.bounds_repaired` (the user is told
/// the recovered document changed).
#[test]
fn offset_repairs_are_counted_on_recovered() {
    let mut mid = para("abc");
    mid.spans.push(span(0, 4_000_000_000));
    mid.inline_objects.push(picture(1));
    let bytes = Engine::new_headless(three(mid))
        .snapshot_bytes()
        .expect("snapshot");
    let mut e = Engine::new_headless(DocumentTree::from_text("fresh"));
    let evt = e.apply_sync(Command::Recover {
        snapshot: bytes,
        log_tail: Vec::new(),
        renderer_downgrade: None,
        package: None,
    });
    let Event::Recovered {
        bounds_repaired, ..
    } = evt
    else {
        panic!("expected Recovered, got {evt:?}");
    };
    assert_eq!(bounds_repaired, 2, "one span clamped, one object dropped");
}

/// A clean session snapshots and restores with nothing to repair.
#[test]
fn a_clean_snapshot_repairs_nothing() {
    let mut mid = para("x\u{FFFC}y");
    mid.spans.push(span(0, 1));
    mid.inline_objects.push(picture(1));
    let bytes = Engine::new_headless(three(mid))
        .snapshot_bytes()
        .expect("snapshot");
    let mut e = Engine::new_headless(DocumentTree::from_text("fresh"));
    let evt = e.apply_sync(Command::Recover {
        snapshot: bytes,
        log_tail: Vec::new(),
        renderer_downgrade: None,
        package: None,
    });
    assert!(
        matches!(
            evt,
            Event::Recovered {
                bounds_repaired: 0,
                ..
            }
        ),
        "{evt:?}"
    );
}

/// Issue #679 - a restored picture / text box / anchor holds Word's 22 in
/// on every drawing measure, not only the picture extent: text-box extent
/// and insets, outline width, wrap distances, `simplePos`, a text box's
/// fixed offset.
#[test]
fn restored_drawing_measures_are_held_to_22_inches() {
    let huge = i64::MAX;
    let anchor = FloatAnchor {
        position_h: engine::HPosition {
            relative_from: Default::default(),
            offset: FloatOffset::Emu(huge),
        },
        simple_pos_x_emu: i64::MIN,
        simple_pos_y_emu: huge,
        dist_top_emu: -5,
        dist_bottom_emu: huge,
        dist_left_emu: huge,
        dist_right_emu: huge,
        ..Default::default()
    };
    let mut host = para("\u{FFFC}\u{FFFC}");
    host.inline_objects.push(InlineObject {
        at: 0,
        kind: InlineKind::Image {
            rel_id: "rIdX".into(),
            width_emu: huge,
            height_emu: -1,
            media_key: None,
            framing: Default::default(),
        },
        anchor: Some(Box::new(anchor.clone())),
        source_xml: None,
        drawing: None,
        look: None,
    });
    host.inline_objects.push(InlineObject {
        at: 3,
        kind: InlineKind::TextBox {
            width_emu: huge,
            height_emu: i64::MIN,
            story: Box::new(TextBoxStory {
                inset_left_emu: huge,
                inset_top_emu: i64::MIN,
                outline: Some(engine::ShapeOutline {
                    color: [0, 0, 0, 255],
                    width_emu: huge,
                }),
                ..Default::default()
            }),
        },
        anchor: Some(Box::new(anchor)),
        source_xml: None,
        drawing: None,
        look: None,
    });
    let doc = three(host);
    assert!(engine::first_image_beyond_bound(&doc).is_some());
    let e = restored(doc);
    assert_eq!(e.check_image_bounds_for_fuzzing(), Ok(()));
}

/// Issue #687 item 5 — the inline source package rehydrates against the
/// entry the rebuilt stack installs as current. A snapshot whose cursor ran
/// past its window used to look up `doc_history[undo_cursor]` raw, find
/// nothing and report the package lost, although `UndoStack::from_history`
/// clamps the same cursor to the newest entry.
#[test]
fn a_cursor_past_the_window_keeps_the_inline_package() {
    let mut doc = DocumentTree::from_text("packaged");
    doc.source_package = Some(Arc::new(engine::SourcePackage {
        entries: vec![engine::PackageEntry {
            name: "word/styles.xml".into(),
            data: b"<w:styles/>".to_vec().into(),
            media_ref: None,
        }],
        ..Default::default()
    }));
    let mut snap = Engine::new_headless(doc).capture_snapshot();
    assert!(
        snap.source_package.is_some(),
        "an inline package rides along"
    );
    snap.undo_cursor = 50;
    let bytes = engine::snapshot::encode(&snap).expect("encode");
    let mut e = Engine::new_headless(DocumentTree::from_text("fresh"));
    let (_, package_lost) = e.restore_for_fuzzing(&bytes, None).expect("restore");
    assert!(!package_lost, "the clamped cursor's entry rehydrates it");
    assert!(e.undo.current().source_package.is_some());
}

/// Issue #687 item 4 — `bounds_repaired` counts the repairs of the entry
/// that BECOMES current. With a window longer than the undo cap and a
/// cursor among the entries the cap drops, the old count read the dropped
/// entry (here: the only hostile one) instead of the installed one.
#[test]
fn repairs_are_counted_on_the_entry_the_stack_installs() {
    let mut hostile = para("abc");
    hostile.spans.push(span(0, 99));
    let mut snap = Engine::new_headless(DocumentTree::from_text("x")).capture_snapshot();
    let mut history = vec![three(hostile)];
    history.extend((0..UNDO_CAP + 1).map(|i| DocumentTree::from_text(&format!("entry {i}"))));
    snap.doc_history = history;
    snap.undo_cursor = 0;
    let bytes = engine::snapshot::encode(&snap).expect("encode");
    let mut e = Engine::new_headless(DocumentTree::from_text("fresh"));
    let evt = e.apply_sync(Command::Recover {
        snapshot: bytes,
        log_tail: Vec::new(),
        renderer_downgrade: None,
        package: None,
    });
    let Event::Recovered {
        bounds_repaired, ..
    } = evt
    else {
        panic!("expected Recovered, got {evt:?}");
    };
    /* The cap drops the two oldest entries: entry 2 ("entry 1") is current. */
    assert_eq!(
        e.undo.current().nth_paragraph(0).map(|p| p.text.as_str()),
        Some("entry 1")
    );
    assert_eq!(
        bounds_repaired, 0,
        "the dropped entry's repair is not counted"
    );
    assert_eq!(engine::UndoStack::history_current(102, 0, 100), Some(2));
    assert_eq!(engine::UndoStack::history_current(3, 99, 100), Some(2));
    assert_eq!(engine::UndoStack::history_current(0, 0, 100), None);
}
