//! Issue #1148 — what is kept from one state of a document to the next says
//! what reading all of it says, and reads only what changed.

use std::cell::Cell;

use crate::resolve_map_tests::{Rng, change, edit, random_doc, random_pos};
use crate::{
    Block, BlockPath, BlockTally, ChangeTally, DocumentTree, LogicalPos, NoteKind, Paragraph,
    PathStep, ReviewLens, ReviewView, Revision, RevisionKind, Table, TableCell, TableRow,
};

const VIEWS: [ReviewView; 3] = [
    ReviewView::SimpleMarkup,
    ReviewView::NoMarkup,
    ReviewView::Original,
];

thread_local! {
    static READ: Cell<usize> = const { Cell::new(0) };
}

/// The letters in a paragraph or in a table without tables in it.
fn letters(block: &Block) -> u32 {
    let count = |block: &Block| {
        READ.set(READ.get() + 1);
        block.as_paragraph().map_or(0, |p| p.text.len() as u32)
    };
    match block {
        Block::Paragraph(_) => count(block),
        Block::Table(t) => {
            let cells = t.rows.iter().flat_map(|row| &row.cells);
            cells.flat_map(|cell| &cell.blocks).map(count).sum()
        }
    }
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

/// One block, however long: a key in a table reads its row (issue #1071).
#[test]
fn a_letter_in_a_long_table_reads_and_makes_its_row() {
    let row = |cell: Block| TableRow {
        cells: vec![TableCell {
            blocks: vec![cell],
            ..Default::default()
        }],
        ..Default::default()
    };
    let plain = |i: u32| {
        Block::Paragraph(Paragraph {
            text: format!("Row {i}"),
            ..Default::default()
        })
    };
    let mut rows: Vec<TableRow> = (0..500).map(|i| row(plain(i))).collect();
    rows[0] = row(reviewed("first new"));
    rows[499] = row(reviewed("last new"));
    let mut doc = long(1);
    doc.blocks.push_back(Block::Table(Table {
        rows: rows.into_iter().collect(),
        ..Default::default()
    }));
    let mut cell = BlockPath::top(1);
    cell.steps.push(PathStep::Cell { row: 250, col: 0 });
    cell.steps.push(PathStep::Block(0));
    let typed = doc.insert_text(LogicalPos::new(cell, 0), "x");

    let mut tally = BlockTally::new(letters);
    let all = tally.sum(&doc.blocks);
    READ.set(0);
    assert_eq!(tally.sum(&typed.blocks), all + 1);
    assert_eq!(READ.get(), 2, "the row as it was and as it is");

    let rows = |lens: &ReviewLens| match lens.shown().blocks.get(1) {
        Some(Block::Table(t)) => t.rows.clone(),
        other => panic!("{other:?}"),
    };
    for view in VIEWS {
        let before = ReviewLens::new(&doc, view).expect("changes");
        let new = ReviewLens::new(&typed, view).expect("changes");
        let kept = new.clone().sharing(&before);
        let changed = rows(&kept).changed_since(&rows(&before));
        assert_eq!(changed, (250..251, 250..251), "{view:?}");
        assert_eq!(rows(&kept), rows(&new), "{view:?}");
    }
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

/// Issue #1337 — a view shows the other notes and headers as they were, too.
#[test]
fn a_letter_in_a_note_leaves_the_other_ones_of_a_view_the_same() {
    let mut doc = long(5);
    doc.blocks[0] = reviewed("first new");
    let story = |text: &str| vec![reviewed(text)];
    for id in 1..=3 {
        doc = doc.with_updated_note_story(NoteKind::Footnote, id, story("note new"));
        doc = doc.with_updated_header_part(&format!("rId{id}"), story("head new"));
    }
    let typed = doc.with_updated_note_story(NoteKind::Footnote, 2, story("note newer"));
    let typed = typed.with_updated_header_part("rId3", story("head newer"));
    for view in VIEWS {
        let before = ReviewLens::new(&doc, view).expect("changes");
        let plain = ReviewLens::new(&typed, view).expect("changes");
        let lens = plain.clone().sharing(&before);
        let (then, now) = (before.shown(), lens.shown());
        let notes = now.footnote_stories.written_since(&then.footnote_stories);
        let notes: Vec<_> = notes.map(|(id, ..)| *id).collect();
        assert_eq!(notes, [2], "{view:?}");
        let headers = now.headers.written_since(&then.headers);
        let headers: Vec<_> = headers.map(|(rid, ..)| &rid[..]).collect();
        assert_eq!(headers, ["rId3"], "{view:?}");
        let plain = plain.shown();
        assert!(now.footnote_stories == plain.footnote_stories, "{view:?}");
        assert!(now.headers == plain.headers, "{view:?}");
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
