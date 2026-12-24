//! Issues #745 / #601 — Tab in a table's last cell appends a row, so that
//! step is a structural edit although `MoveCaret` is classified as a
//! selection move: an enforced document protection refuses it exactly like
//! `InsertRow`, an accepted one moves the document revision (the
//! unsaved-changes signal), and with review mode on the row is recorded as
//! an inserted row — in the body, a nested table and a story table.

use super::story_tab_tests::{apply, engine_with, header_rid, header_table_engine};
use super::*;
use engine::{DocumentProtection, ProtectionEdit, RevisionKind};

/// The modes that refuse a new row.
const MODES: [ProtectionEdit; 3] = [
    ProtectionEdit::ReadOnly,
    ProtectionEdit::Comments,
    ProtectionEdit::Forms,
];

/// The two wire forms of the step: the key, and the motion it becomes.
fn tab_forms() -> [Command; 2] {
    [
        Command::TabKey { shift: false },
        Command::MoveCaret {
            direction: MoveDirection::NextCell,
            extend: false,
        },
    ]
}

fn tab(e: &mut Engine) -> Event {
    apply(e, Command::TabKey { shift: false })
}

/// A position from `(block, [(row, col, block)…])`.
fn at(block: u32, cells: &[(u32, u32, u32)]) -> BridgeLogicalPos {
    let mut steps = vec![BridgePathStep::Block { idx: block }];
    for &(row, col, idx) in cells {
        steps.push(BridgePathStep::Cell { row, col });
        steps.push(BridgePathStep::Block { idx });
    }
    BridgeLogicalPos {
        path: BridgeBlockPath { steps },
        offset: 0,
    }
}

fn caret_at(e: &mut Engine, pos: BridgeLogicalPos) {
    let evt = apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: pos.clone(),
                end: pos.clone(),
            },
            caret: pos,
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    e.selection.as_ref().expect("a selection").caret.clone()
}

/// `intro`, a 1 × 2 table, `outro`.
fn table_doc() -> DocumentTree {
    DocumentTree::from_paragraphs(["intro".to_string(), "outro".to_string()]).insert_table(
        EngineBlockPath::top(1),
        1,
        2,
    )
}

/// [`table_doc`] with a 1 × 2 table nested in its last cell.
fn nested_doc() -> DocumentTree {
    table_doc().insert_table(bridge_to_engine_path(at(1, &[(0, 1, 0)]).path), 1, 2)
}

/// Where the nested table of [`nested_doc`] is.
fn nested_table_path() -> EngineBlockPath {
    bridge_to_engine_path(at(1, &[(0, 1, 0)]).path)
}

/// Enforce `mode` on the engine's document.
fn protect(e: &mut Engine, mode: ProtectionEdit) {
    let mut doc = e.undo.current().clone();
    doc.settings.protection = Some(DocumentProtection {
        edit: Some(mode),
        enforcement: true,
        ..Default::default()
    });
    e.undo = UndoStack::new(doc, 100);
}

fn is_protected(evt: &Event) -> bool {
    matches!(
        evt,
        Event::Error {
            kind: Some(bridge::ErrorKind::Protected),
            ..
        }
    )
}

fn row_kinds(t: &engine::Table) -> Vec<Vec<RevisionKind>> {
    t.rows
        .iter()
        .map(|r| r.props.revisions.iter().map(|x| x.kind).collect())
        .collect()
}

fn body_table(e: &Engine) -> engine::Table {
    e.undo.current().blocks[1]
        .as_table()
        .expect("the table")
        .clone()
}

fn header_table(e: &Engine, rid: &str) -> engine::Table {
    e.undo.current().headers[rid]
        .iter()
        .find_map(|b| b.as_table())
        .expect("the header table")
        .clone()
}

/// Refused in every mode, with the document, the caret, the history and
/// the revision left alone; walking the cells is no edit and still works.
#[test]
fn a_protected_table_does_not_grow_by_tab() {
    for mode in MODES {
        for cmd in tab_forms() {
            for (doc, first, last) in [
                (table_doc(), at(1, &[(0, 0, 0)]), at(1, &[(0, 1, 0)])),
                (
                    nested_doc(),
                    at(1, &[(0, 1, 0), (0, 0, 0)]),
                    at(1, &[(0, 1, 0), (0, 1, 0)]),
                ),
            ] {
                let mut e = engine_with(doc);
                protect(&mut e, mode);
                caret_at(&mut e, first);
                let before = e.undo.current().clone();
                let (seq, depth) = (e.mutation_seq, e.undo.depth());

                let evt = apply(&mut e, cmd.clone());
                assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
                assert_eq!(caret(&e), last, "{mode:?}: Tab still walks the cells");

                let evt = apply(&mut e, cmd.clone());
                assert!(is_protected(&evt), "{mode:?} {cmd:?}: {evt:?}");
                assert!(
                    e.undo.current().blocks.ptr_eq(&before.blocks),
                    "{mode:?}: nothing changed"
                );
                assert_eq!((e.mutation_seq, e.undo.depth()), (seq, depth));
                assert_eq!(caret(&e), last, "{mode:?}: the caret stays");
            }
        }
    }
}

/// The refusal is `InsertRow`'s own: whatever a mode decides about a new
/// row, the key and the command agree.
#[test]
fn tab_and_insert_row_are_refused_alike() {
    for mode in MODES {
        let mut e = engine_with(table_doc());
        protect(&mut e, mode);
        caret_at(&mut e, at(1, &[(0, 1, 0)]));
        let by_command = apply(
            &mut e,
            Command::InsertRow {
                table_path: BridgeBlockPath::top(1),
                row: 0,
                side: bridge::InsertSide::After,
            },
        );
        let by_key = tab(&mut e);
        let why = |evt: &Event| match evt {
            Event::Error { message, kind, .. } => (
                message.split_once(": ").map(|(_, why)| why.to_string()),
                *kind,
            ),
            other => panic!("{mode:?}: {other:?}"),
        };
        assert_eq!(why(&by_key), why(&by_command), "{mode:?}");
    }
}

/// A document for tracked changes takes the new row and records it, by the key
/// as by the command (issue #814).
#[test]
fn a_document_for_tracked_changes_records_the_new_row() {
    let row = Command::InsertRow {
        table_path: BridgeBlockPath::top(1),
        row: 0,
        side: bridge::InsertSide::After,
    };
    for cmd in tab_forms().into_iter().chain([row]) {
        let mut e = engine_with(table_doc());
        protect(&mut e, ProtectionEdit::TrackedChanges);
        /* Opening such a file turns it on. */
        e.tracking_changes = true;
        caret_at(&mut e, at(1, &[(0, 1, 0)]));
        let evt = apply(&mut e, cmd.clone());
        assert!(!matches!(evt, Event::Error { .. }), "{cmd:?}: {evt:?}");
        assert_eq!(
            row_kinds(&body_table(&e)),
            [vec![], vec![RevisionKind::Insert]],
            "{cmd:?} is recorded"
        );
    }
}

/// A header table of a protected document does not grow either.
#[test]
fn a_protected_header_table_does_not_grow_by_tab() {
    let (mut e, rid) = header_table_engine();
    protect(&mut e, ProtectionEdit::ReadOnly);
    assert!(matches!(tab(&mut e), Event::SelectionChanged { .. }));
    let evt = tab(&mut e);
    assert!(is_protected(&evt), "{evt:?}");
    assert_eq!(header_table(&e, &rid).rows.len(), 1);
}

/// Issue #745 / #742 — the engine's document revision (what the
/// unsaved-changes fold reads) moves with the append and only with it.
#[test]
fn the_append_moves_the_document_revision_a_cell_step_does_not() {
    for cmd in tab_forms() {
        let mut e = engine_with(table_doc());
        caret_at(&mut e, at(1, &[(0, 0, 0)]));
        let seq = e.document_mutation_seq();
        apply(&mut e, cmd.clone());
        assert_eq!(e.document_mutation_seq(), seq, "{cmd:?}: a pure move");
        let evt = apply(&mut e, cmd.clone());
        assert_eq!(body_table(&e).rows.len(), 2);
        assert_eq!(e.document_mutation_seq(), seq + 1.0, "{cmd:?}: an edit");
        let Event::SelectionChanged {
            document_revision, ..
        } = evt
        else {
            panic!("{evt:?}");
        };
        assert_eq!(document_revision as f64, seq + 1.0);
    }
}

fn track(e: &mut Engine) {
    let evt = apply(e, Command::ToggleTrackChanges { enabled: true });
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

/// Issue #601 — review mode on: the appended row is an inserted row, the
/// review pane lists it, Reject removes it (with what was typed in it) and
/// Accept keeps it.
#[test]
fn review_mode_records_the_appended_row() {
    let grown = || {
        let mut e = engine_with(table_doc());
        track(&mut e);
        caret_at(&mut e, at(1, &[(0, 1, 0)]));
        let depth = e.undo.depth();
        let evt = tab(&mut e);
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        assert_eq!(e.undo.depth(), depth + 1, "one undo step");
        assert_eq!(caret(&e), at(1, &[(1, 0, 0)]));
        e
    };
    let mut e = grown();
    assert_eq!(
        row_kinds(&body_table(&e)),
        [vec![], vec![RevisionKind::Insert]]
    );
    let listed = revision_rows(e.undo.current());
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!((listed[0].row, listed[0].kind), (Some(1), "insert"));
    apply(&mut e, Command::AcceptAllRevisions);
    assert_eq!(row_kinds(&body_table(&e)), [vec![], vec![]]);

    let mut e = grown();
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "typed".into(),
        },
    );
    apply(&mut e, Command::RejectAllRevisions);
    assert_eq!(body_table(&e).rows.len(), 1, "Reject removes the row");
    assert!(!e.undo.current().has_revisions());
    assert!(!e.undo.current().to_plain_text().contains("typed"));
    let c = bridge_to_engine_path(caret(&e).path);
    assert!(
        e.undo.current().paragraph_at_path(&c).is_some(),
        "the caret left the removed row: {c:?}"
    );

    /* Undo removes the row and its record together. */
    let mut e = grown();
    apply(&mut e, Command::Undo);
    assert_eq!(row_kinds(&body_table(&e)), [vec![]]);
}

/// Issue #601 — a nested table's row is recorded on the nested table.
#[test]
fn review_mode_records_a_nested_tables_appended_row() {
    let mut e = engine_with(nested_doc());
    track(&mut e);
    caret_at(&mut e, at(1, &[(0, 1, 0), (0, 1, 0)]));
    tab(&mut e);
    assert_eq!(caret(&e), at(1, &[(0, 1, 0), (1, 0, 0)]));
    let nested = |e: &Engine| {
        e.undo
            .current()
            .table_at_path(&nested_table_path())
            .expect("the nested table")
            .clone()
    };
    assert_eq!(row_kinds(&nested(&e)), [vec![], vec![RevisionKind::Insert]]);
    assert_eq!(row_kinds(&body_table(&e)), [vec![]], "the outer table");
    apply(&mut e, Command::RejectAllRevisions);
    assert_eq!(row_kinds(&nested(&e)), [vec![]]);
    assert_eq!(row_kinds(&body_table(&e)), [vec![]]);
}

/// Issue #601 — and a header table's in its own part.
#[test]
fn review_mode_records_a_header_tables_appended_row() {
    let (mut e, rid) = header_table_engine();
    /* Review mode is switched from the body (the toggle is refused inside
    a story) and stays on when a header is entered. */
    e.tracking_changes = true;
    tab(&mut e);
    assert_eq!(row_kinds(&header_table(&e, &rid)), [vec![]]);
    tab(&mut e);
    assert_eq!(header_rid(&e), rid);
    assert_eq!(
        row_kinds(&header_table(&e, &rid)),
        [vec![], vec![RevisionKind::Insert]]
    );
    apply(&mut e, Command::Undo);
    assert_eq!(row_kinds(&header_table(&e, &rid)), [vec![]]);
}

/// Review mode off: nothing is recorded, in any story.
#[test]
fn an_untracked_append_records_nothing() {
    let mut e = engine_with(table_doc());
    caret_at(&mut e, at(1, &[(0, 1, 0)]));
    tab(&mut e);
    assert_eq!(row_kinds(&body_table(&e)), [vec![], vec![]]);
    let (mut e, rid) = header_table_engine();
    tab(&mut e);
    tab(&mut e);
    assert_eq!(row_kinds(&header_table(&e, &rid)), [vec![], vec![]]);
}

/// Crash recovery (#85): the journal holds the key as it was sent, and its
/// replay — on an engine with no font and no layout — appends the same
/// row, recorded the same way, and types into it.
#[test]
fn a_replayed_tab_appends_the_same_row() {
    let mut live = engine_with(table_doc());
    caret_at(&mut live, at(1, &[(0, 0, 0)]));
    let snapshot = live.snapshot_bytes().expect("snapshot");
    let tail = vec![
        Command::ToggleTrackChanges { enabled: true },
        Command::TabKey { shift: false },
        Command::TabKey { shift: false },
        Command::InsertText {
            at: None,
            text: "typed".into(),
        },
    ];
    for cmd in &tail {
        apply(&mut live, cmd.clone());
    }
    let mut recovered = assemble_engine(None, None);
    let evt = apply(
        &mut recovered,
        Command::Recover {
            snapshot,
            log_tail: tail,
            renderer_downgrade: None,
            package: None,
        },
    );
    assert!(
        matches!(
            evt,
            Event::Recovered {
                snapshot_restored: true,
                ..
            }
        ),
        "{evt:?}"
    );
    for e in [&live, &recovered] {
        assert_eq!(
            row_kinds(&body_table(e)),
            [vec![], vec![RevisionKind::Insert]]
        );
        let typed = at(1, &[(1, 0, 0)]);
        assert_eq!(
            e.undo
                .current()
                .paragraph_at_path(&bridge_to_engine_path(typed.path.clone()))
                .map(|p| p.text.as_str()),
            Some("typed")
        );
        assert_eq!(caret(e).path, typed.path);
    }
}
