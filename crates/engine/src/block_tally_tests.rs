//! Issue #1148 — what is kept from one state of a document to the next says
//! what reading all of it says, and reads only what changed.

use std::cell::Cell;

use crate::resolve_map_tests::{Rng, change, edit, random_doc, random_pos};
use crate::{
    Block, BlockPath, BlockTally, ChangeTally, DocumentTree, LogicalPos, NoteKind, Paragraph,
    ReviewLens, ReviewView, Revision, RevisionKind,
};

const VIEWS: [ReviewView; 3] = [
    ReviewView::SimpleMarkup,
    ReviewView::NoMarkup,
    ReviewView::Original,
];

thread_local! {
    static READ: Cell<usize> = const { Cell::new(0) };
}

fn letters(block: &Block) -> u32 {
    READ.set(READ.get() + 1);
    block.as_paragraph().map_or(0, |p| p.text.len() as u32)
}

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn long(paragraphs: usize) -> DocumentTree {
    DocumentTree::from_paragraphs((0..paragraphs).map(|i| format!("Paragraph {i}")))
}

/// `text`, its last four bytes a tracked insertion.
fn reviewed(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.into(),
        revisions: vec![Revision {
            start: text.len() as u32 - 4,
            end: text.len() as u32,
            ..change(RevisionKind::Insert)
        }],
        ..Default::default()
    })
}

#[test]
fn a_tally_reads_the_blocks_that_changed() {
    let mut tally = BlockTally::new(letters);
    let mut ask = |doc: &DocumentTree| {
        READ.set(0);
        let sum = tally.sum(&doc.blocks);
        assert_eq!(
            sum,
            doc.blocks
                .iter()
                .map(|b| b.as_paragraph().map_or(0, |p| p.text.len() as u32))
                .sum::<u32>()
        );
        READ.get()
    };
    let doc = long(400);
    assert_eq!((ask(&doc), ask(&doc)), (400, 0));
    let typed = doc.insert_text(pos(200, 0), "x");
    assert_eq!(ask(&typed), 2, "as it was, as it is");
    let split = typed.split_paragraph(pos(300, 4));
    assert_eq!(ask(&split), 3);
    assert_eq!(ask(&typed), 3, "undone");
    assert_eq!(ask(&DocumentTree::default()), 400);
    assert_eq!(ask(&doc), 400);
}

#[test]
fn a_letter_leaves_the_rest_of_a_view_the_same() {
    let mut doc = long(400);
    let last = doc.blocks.len() - 1;
    doc.blocks[0] = reviewed("first new");
    doc.blocks[last] = reviewed("last new");
    doc.headers
        .insert("rId9".into(), vec![reviewed("head new")]);
    doc.body_section.header_refs.default = Some("rId9".into());
    let (mut doc, id) = doc.insert_note_at(pos(20, 3), NoteKind::Footnote);
    let note = doc.footnote_stories.get_mut(&(id as i32)).expect("a note");
    note.body = vec![reviewed("note new")];
    for view in VIEWS {
        let before = ReviewLens::new(&doc, view).expect("changes");
        let typed = doc.insert_text(pos(200, 0), "x");
        let plain = ReviewLens::new(&typed, view).expect("changes");
        let lens = plain.clone().sharing(&before);
        let (then, now) = (before.shown(), lens.shown());
        assert_eq!(then.blocks.common_ends(&now.blocks), (200, 199), "{view:?}");
        assert!(then.headers.same(&now.headers), "{view:?}");
        assert!(
            then.footnote_stories.same(&now.footnote_stories),
            "{view:?}"
        );
        assert_eq!(format!("{now:?}"), format!("{:?}", plain.shown()));
    }
}

/// Which parts beside the body count is for the body to say: a note without
/// its reference is no part of the document.
#[test]
fn a_change_beside_the_body_is_found() {
    let mut changes = ChangeTally::default();
    let (mut doc, id) = long(3).insert_note_at(pos(1, 3), NoteKind::Endnote);
    assert!(!changes.holds(&doc));
    let note = doc.endnote_stories.get_mut(&(id as i32)).expect("a note");
    note.body = vec![reviewed("note new")];
    assert!(changes.holds(&doc));
    let gone = doc.delete_range(pos(1, 0), pos(1, 9));
    assert!(!changes.holds(&gone));
    assert!(changes.holds(&doc));
    doc.endnote_stories = Default::default();
    assert!(!changes.holds(&doc));
    doc.footers
        .insert("rId9".into(), vec![reviewed("foot new")]);
    assert!(changes.holds(&doc));
}

#[test]
fn random_edits_say_the_same_as_reading_everything() {
    let mut shared = 0;
    for seed in 1..60 {
        let mut rng = Rng(seed * 0x9E37_79B9);
        let mut doc = random_doc(&mut rng);
        let mut states = vec![doc.clone()];
        let mut changes = ChangeTally::default();
        let mut tally = BlockTally::new(letters);
        let mut lens: Option<ReviewLens> = None;
        for step in 0..25 {
            doc = match rng.below(8) {
                0 => states[rng.below(states.len())].clone(),
                1 => doc.resolve_all_revisions(rng.below(2) == 0),
                2 | 3 => {
                    let at = random_pos(&mut rng, &doc);
                    doc.insert_text(at, "ab")
                }
                _ => edit(&mut rng, &doc),
            };
            states.push(doc.clone());
            let what = format!("seed {seed}, step {step}");
            assert_eq!(changes.holds(&doc), doc.has_revisions(), "{what}");
            let all: u32 = doc.blocks.iter().map(letters).sum();
            assert_eq!(tally.sum(&doc.blocks), all, "{what}");

            let Some(new) = ReviewLens::new(&doc, VIEWS[rng.below(3)]) else {
                lens = None;
                continue;
            };
            let kept = match &lens {
                Some(before) => new.clone().sharing(before),
                None => new.clone(),
            };
            assert_eq!(
                format!("{:?}", kept.shown()),
                format!("{:?}", new.shown()),
                "{what}"
            );
            if let Some(before) = &lens {
                let (front, back) = before.shown().blocks.common_ends(&kept.shown().blocks);
                let (alone, _) = before.shown().blocks.common_ends(&new.shown().blocks);
                shared += front + back - alone;
            }
            lens = Some(kept);
        }
    }
    assert!(shared > 1_000, "{shared}");
}
