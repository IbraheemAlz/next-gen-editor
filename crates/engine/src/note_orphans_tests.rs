//! Issue #1117 — which notes are deleted: those nothing refers to any more.

use super::*;

const KINDS: [NoteKind; 2] = [NoteKind::Footnote, NoteKind::Endnote];

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// What is lost of the notes of `kind`.
fn lost(doc: &DocumentTree, kind: NoteKind) -> bool {
    doc.lost_a_note(kind, &doc.all_note_reference_anchors())
}

/// A paragraph that holds one object and nothing else.
fn holding(kind: InlineKind) -> Block {
    let object = InlineObject {
        at: 0,
        kind,
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    };
    Block::Paragraph(Paragraph {
        text: "\u{FFFC}".into(),
        inline_objects: vec![object],
        ..Default::default()
    })
}

/// The mark of a note in a paragraph of its own.
fn mark(kind: NoteKind, id: u32) -> Block {
    let custom_mark_follows = false;
    holding(match kind {
        NoteKind::Footnote => InlineKind::FootnoteRef {
            id,
            custom_mark_follows,
        },
        NoteKind::Endnote => InlineKind::EndnoteRef {
            id,
            custom_mark_follows,
        },
    })
}

/// A reference counts wherever it stands: in a cell, in a header no section
/// shows, in a box in a box, and in a note that is referred to.
#[test]
fn a_reference_counts_wherever_it_stands() {
    let note = |id| NoteAnchor {
        kind: NoteKind::Footnote,
        id,
    };
    let block = |id| mark(NoteKind::Footnote, id);
    let boxed = |body: Vec<Block>| {
        let story = TextBoxStory {
            body,
            ..Default::default()
        };
        holding(InlineKind::TextBox {
            width_emu: 1,
            height_emu: 1,
            story: Box::new(story),
        })
    };
    let (mut doc, first) =
        DocumentTree::from_text("a").insert_note_at(at(0, 1), NoteKind::Footnote);
    assert_eq!(first, 1);
    let mut cell = crate::default_table_cell();
    cell.blocks = vec![block(2)];
    let row = crate::TableRow {
        cells: vec![cell],
        ..Default::default()
    };
    let table = crate::Table {
        rows: vec![row].into(),
        ..Default::default()
    };
    let more = [Block::Table(table), boxed(vec![boxed(vec![block(3)])])];
    doc.blocks = doc.blocks.iter().cloned().chain(more).collect();
    doc.headers.insert("rId9".into(), vec![block(4)]);
    /* The first note refers to an endnote, and that one to a footnote. */
    let mut stories = doc.footnote_stories.clone();
    let body = &mut stories.get_mut(&1).expect("the note").body;
    body.push(mark(NoteKind::Endnote, 5));
    doc.footnote_stories = stories;
    let endnote = NoteStory {
        id: 5,
        kind: NoteKind::Endnote,
        body: vec![block(6)],
        ..Default::default()
    };
    doc.endnote_stories.insert(5, endnote);
    let mut want: Vec<NoteAnchor> = (1..=4).chain([6]).map(note).collect();
    want.push(NoteAnchor {
        kind: NoteKind::Endnote,
        id: 5,
    });
    let want: std::collections::HashSet<NoteAnchor> = want.into_iter().collect();
    assert_eq!(doc.all_note_reference_anchors(), want);
}

/// A note the file has without a reference is not lost; one whose reference
/// goes is, and undo is the tree from before.
#[test]
fn a_note_is_lost_with_its_reference_and_not_before() {
    for kind in KINDS {
        let (mut doc, id) = DocumentTree::from_text("word\nnext").insert_note_at(at(0, 4), kind);
        let orphan = NoteStory {
            id: 9,
            kind,
            ..Default::default()
        };
        doc.note_stories_mut(kind).insert(9, orphan);
        doc.record_orphan_notes();
        assert_eq!((id, doc.notes_dirty.orphans.len()), (1, 1));
        assert!(!lost(&doc, kind));

        let gone = doc.delete_range(at(0, 4), at(0, 7));
        assert!(lost(&gone, kind) && !lost(&doc, kind), "{kind:?}");
        assert_eq!(gone.note_stories(kind).len(), 2, "its text waits for undo");
        /* The other kind has nothing to do with it. */
        assert!(KINDS.iter().all(|k| *k == kind || !lost(&gone, *k)));
    }
}

/// Review mode: a struck reference still refers, an accepted deletion does
/// not, and a rejected insertion takes the note along.
#[test]
fn a_struck_reference_keeps_its_note() {
    let kind = NoteKind::Footnote;
    let (doc, _) = DocumentTree::from_text("word").insert_note_at(at(0, 4), kind);
    let (author, date) = ("A".to_string(), "2026-12-24T00:00:00Z".to_string());
    let struck = doc.tracked_delete_range(at(0, 4), at(0, 7), author, date);
    assert!(!lost(&struck, kind));
    assert!(!lost(&struck.resolve_all_revisions(false), kind));
    assert!(lost(&struck.resolve_all_revisions(true), kind));
}

/// What was read as an orphan is one after a recovery too.
#[test]
fn a_snapshot_remembers_the_orphans() {
    let mut doc = DocumentTree::from_text("word");
    let orphan = NoteStory {
        id: 3,
        ..Default::default()
    };
    doc.footnote_stories.insert(3, orphan);
    assert!(lost(&doc, NoteKind::Footnote));
    doc.record_orphan_notes();
    let bytes = rmp_serde::to_vec_named(&doc.notes_dirty).expect("written");
    let again: NotesDirty = rmp_serde::from_slice(&bytes).expect("read");
    assert_eq!(again, doc.notes_dirty);
    /* A document without any says nothing about them. */
    let bytes = rmp_serde::to_vec_named(&NotesDirty::default()).expect("written");
    assert!(!bytes.windows(7).any(|w| w == b"orphans"));
}
