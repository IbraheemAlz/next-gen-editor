//! Issue #1263 — a file's separators need a name.

use crate::{Block, DocumentTree, NoteKind, NoteStory, NoteType, Paragraph};

const KINDS: [NoteKind; 2] = [NoteKind::Footnote, NoteKind::Endnote];

/// A special story as the reader makes it.
fn brought(id: i32, note_type: NoteType) -> NoteStory {
    NoteStory {
        id,
        note_type,
        body: vec![Block::Paragraph(Paragraph::default())],
        source_xml: Some(b"<w:footnote/>".to_vec()),
        ..NoteStory::default()
    }
}

/// Of the file's stories the named ones show, each kind by its own list.
#[test]
fn a_story_of_the_file_shows_when_it_is_named() {
    let kinds = [
        NoteType::Separator,
        NoteType::ContinuationSeparator,
        NoteType::ContinuationNotice,
    ];
    let mut doc = DocumentTree::from_text("word");
    for (id, note_type) in (-1..).zip(kinds) {
        doc.footnote_stories.insert(id, brought(id, note_type));
        doc.endnote_stories.insert(id, brought(id, note_type));
    }
    let shown = |doc: &DocumentTree, kind| {
        kinds.map(|note_type| doc.special_note(kind, note_type).map(|story| story.id))
    };
    let [footnotes, endnotes] = KINDS;
    assert_eq!(shown(&doc, footnotes), [None; 3]);
    doc.settings.footnote_separators.named = vec![-1, 1, 7];
    assert_eq!(shown(&doc, footnotes), [Some(-1), None, Some(1)]);
    assert_eq!(shown(&doc, endnotes), [None; 3]);
    doc.settings.endnote_separators.named = vec![0];
    assert_eq!(shown(&doc, endnotes), [None, Some(0), None]);
    /* One that no file brought along needs no name. */
    let own = |story: &mut NoteStory| story.source_xml = None;
    doc.endnote_stories.values_mut().for_each(own);
    assert_eq!(shown(&doc, endnotes), [Some(-1), Some(0), Some(1)]);
}

/// Snapshots of documents without a word about separators stay as they were.
#[test]
fn settings_that_say_nothing_are_not_written_down() {
    let bytes = |doc: &DocumentTree| rmp_serde::to_vec_named(&doc.settings).expect("written");
    let names = |bytes: &[u8]| String::from_utf8_lossy(bytes).contains("separators");
    let mut doc = DocumentTree::from_text("word");
    assert!(!names(&bytes(&doc)));
    doc.settings.footnote_separators.named = vec![-1, 0];
    let again: crate::DocumentSettings = rmp_serde::from_slice(&bytes(&doc)).expect("read");
    assert_eq!(again, doc.settings);
}
