//! Issue #1269 — the document's first note puts the line over the notes on its
//! side of the page; issue #1263 — a file's separators need a name.

use crate::{
    Block, BlockPath, DocumentTree, LogicalPos, NoteKind, NoteStory, NoteType, Paragraph,
    TextDirection,
};

const KINDS: [NoteKind; 2] = [NoteKind::Footnote, NoteKind::Endnote];

/// Paragraphs in `directions`, one word each.
fn text(directions: &[Option<TextDirection>]) -> DocumentTree {
    let paragraph = |direction: &Option<TextDirection>| {
        let mut p = Paragraph {
            text: "word".into(),
            ..Paragraph::default()
        };
        p.direct_overrides.direction = *direction;
        p.props.direction = *direction;
        p
    };
    DocumentTree::from_rich_paragraphs(directions.iter().map(paragraph))
}

const RIGHT: Option<TextDirection> = Some(TextDirection::Rtl);
const LEFT: Option<TextDirection> = Some(TextDirection::Ltr);

/// `doc` with a note behind paragraph `block`, as an edit.
fn note(doc: &DocumentTree, block: u32, kind: NoteKind) -> DocumentTree {
    let at = LogicalPos::new(BlockPath::top(block), 4);
    doc.insert_note_at(at, kind).0.with_side_of_first_notes(doc)
}

fn on_the_right(doc: &DocumentTree) -> [bool; 2] {
    KINDS.map(|kind| {
        let own = doc.own_separator(kind).props.direction == RIGHT;
        assert_eq!(own, doc.settings.separators(kind).on_the_right);
        own
    })
}

/// Each kind of note for itself; the second note moves nothing.
#[test]
fn the_first_note_decides_and_no_other() {
    for (first, second, right) in [
        (RIGHT, LEFT, true),
        (LEFT, RIGHT, false),
        (None, RIGHT, false),
    ] {
        let doc = text(&[first, second]);
        for (k, kind) in KINDS.into_iter().enumerate() {
            let one = note(&doc, 0, kind);
            let mut want = [false; 2];
            want[k] = right;
            assert_eq!(on_the_right(&one), want, "{first:?}");
            assert_eq!(on_the_right(&note(&one, 1, kind)), want, "{first:?}");
            let other = KINDS[1 - k];
            want[1 - k] = second == RIGHT;
            assert_eq!(on_the_right(&note(&one, 1, other)), want, "{first:?}");
        }
    }
}

/// Once nothing refers to a note any more the next one is the first.
#[test]
fn a_deleted_note_decides_no_longer() {
    let kind = NoteKind::Footnote;
    let doc = text(&[RIGHT, LEFT]);
    let one = note(&doc, 0, kind);
    let from = LogicalPos::new(BlockPath::top(0), 4);
    let to = LogicalPos::new(BlockPath::top(0), 7);
    let gone = one.delete_range(from, to).with_side_of_first_notes(&one);
    assert_eq!(gone.all_note_reference_anchors().len(), 0);
    assert_eq!(on_the_right(&gone), [true, false], "an edit without a note");
    assert_eq!(on_the_right(&note(&gone, 1, kind)), [false; 2]);
}

/// A separator the file brought along: nothing of ours is saved beside it.
#[test]
fn a_separator_of_the_file_stays_where_it_is() {
    let kind = NoteKind::Footnote;
    let mut doc = text(&[RIGHT]);
    for note_type in [NoteType::Separator, NoteType::ContinuationSeparator] {
        let mut with_one = doc.clone();
        with_one.footnote_stories.insert(-1, brought(-1, note_type));
        assert_eq!(on_the_right(&note(&with_one, 0, kind)), [false; 2]);
    }
    doc.footnote_stories
        .insert(5, brought(5, NoteType::ContinuationNotice));
    assert_eq!(on_the_right(&note(&doc, 0, kind)), [true, false]);
}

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
    let mut doc = text(&[None]);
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
    let doc = text(&[RIGHT]);
    assert!(!names(&bytes(&doc)));
    let mut doc = note(&doc, 0, NoteKind::Endnote);
    doc.settings.footnote_separators.named = vec![-1, 0];
    let again: crate::DocumentSettings = rmp_serde::from_slice(&bytes(&doc)).expect("read");
    assert_eq!(again, doc.settings);
}
