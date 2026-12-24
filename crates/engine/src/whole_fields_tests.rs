//! Issue #1177 — an edit never leaves half of a field over several paragraphs.

use std::sync::Arc;

use super::*;
use crate::{
    LogicalPos, NoteKind, PathStep, SourceMarkup, Table, TableCell, TableRow, TextBoxStory,
};

fn end(span: FieldSpan, start: u32, end: u32) -> Field {
    let code = match span {
        FieldSpan::Head => "TOC \\h \\z \\c \"Figure\"",
        FieldSpan::Tail => "",
    };
    Field {
        start,
        end,
        instruction: code.to_owned(),
        span: Some(span),
        source: None,
    }
}

fn paragraph(text: &str, fields: Vec<Field>) -> Block {
    Block::Paragraph(Paragraph {
        text: text.to_owned(),
        fields,
        ..Default::default()
    })
}

/// `above`, a list of three entries that is one field, `below`.
fn list() -> Vec<Block> {
    vec![
        paragraph("above", vec![]),
        paragraph("Figure 1", vec![end(FieldSpan::Head, 0, 8)]),
        paragraph("Figure 2", vec![]),
        paragraph("Figure 3", vec![end(FieldSpan::Tail, 0, 8)]),
        paragraph("below", vec![]),
    ]
}

fn mark(kind: &str) -> Vec<u8> {
    format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>").into_bytes()
}

/// `block` with the runs of markup `runs` at the byte `at`.
fn with_markup(block: &mut Block, at: u32, runs: Vec<Vec<u8>>) {
    let p = block.as_paragraph_mut().expect("a paragraph");
    p.fields.clear();
    let markers = runs.into_iter().map(|xml| SourceMarker::verbatim(at, xml));
    p.source_markup = Some(Box::new(SourceMarkup {
        text_len: p.text.len() as u32,
        markers: markers.collect(),
        ..Default::default()
    }));
}

/// The same with the field as a file spells it: how one in a table cell is
/// kept.
fn marked_list() -> Vec<Block> {
    let code = b"<w:r><w:instrText xml:space=\"preserve\"> TOC \\o </w:instrText></w:r>";
    let mut blocks = list();
    let begin = vec![mark("begin"), code.to_vec(), mark("separate")];
    with_markup(&mut blocks[1], 0, begin);
    with_markup(&mut blocks[3], 8, vec![mark("end")]);
    blocks
}

const LISTS: [fn() -> Vec<Block>; 2] = [list, marked_list];

/// The parts of the fields over several paragraphs in `blocks`, one word each.
fn parts<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> String {
    let word = |part: Part| match part {
        Part::Begin => "begin",
        Part::Code => "code",
        Part::End => "end",
    };
    let parts = outline(blocks).into_iter().flatten();
    let mut words: Vec<&str> = parts.map(word).collect();
    words.dedup();
    words.join(" ")
}

const WHOLE: &str = "begin code end";

fn texts<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> Vec<&'a str> {
    let texts = blocks.into_iter().filter_map(Block::as_paragraph);
    texts.map(|p| p.text.as_str()).collect()
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(block),
        offset,
    }
}

/// `before` with the text between two places deleted, as it is committed.
fn deleted(before: &DocumentTree, from: (u32, u32), to: (u32, u32)) -> DocumentTree {
    before
        .delete_range(at(from.0, from.1), at(to.0, to.1))
        .with_whole_fields(before)
}

#[test]
fn a_list_that_lost_an_end_is_text() {
    for list in LISTS {
        let before = DocumentTree::from_blocks(list());
        let gone = deleted(&before, (2, 3), (4, 2));
        assert_eq!(texts(&gone.blocks), ["above", "Figure 1", "Figlow"]);
        assert_eq!(parts(&gone.blocks), "");
        let gone = deleted(&before, (0, 2), (2, 3));
        assert_eq!(texts(&gone.blocks), ["abure 2", "Figure 3", "below"]);
        assert_eq!(parts(&gone.blocks), "");
    }
}

#[test]
fn a_list_with_both_ends_stays_one() {
    for list in LISTS {
        let before = DocumentTree::from_blocks(list());
        for (from, to, left) in [
            ((1, 3), (3, 3), vec!["above", "Figure 3", "below"]),
            /* Its first entries, its last ones, the line above it. */
            (
                (1, 0),
                (2, 0),
                vec!["above", "Figure 2", "Figure 3", "below"],
            ),
            ((2, 0), (3, 8), vec!["above", "Figure 1", "", "below"]),
            (
                (0, 5),
                (1, 0),
                vec!["aboveFigure 1", "Figure 2", "Figure 3", "below"],
            ),
        ] {
            let after = deleted(&before, from, to);
            assert_eq!(texts(&after.blocks), left);
            assert_eq!(parts(&after.blocks), WHOLE, "{from:?} {to:?}");
        }
        for (from, to) in [((0, 5), (4, 0)), ((1, 0), (3, 8)), ((1, 0), (4, 0))] {
            let after = deleted(&before, from, to);
            assert_eq!(parts(&after.blocks), "", "{from:?} {to:?}");
        }
    }
}

/// [`list`] with its end on a line of its own, in front of `below`.
fn ends_on_a_line_of_its_own() -> [Vec<Block>; 2] {
    let line = |mut blocks: Vec<Block>, line: Block| {
        blocks[3] = paragraph("Figure 3", vec![]);
        blocks.insert(4, line);
        blocks
    };
    let mut marked = paragraph("", vec![]);
    with_markup(&mut marked, 0, vec![mark("end")]);
    let field = paragraph("", vec![end(FieldSpan::Tail, 0, 0)]);
    [line(list(), field), line(marked_list(), marked)]
}

/// [`list`] with its end in the middle of its last line.
fn ends_in_a_line() -> [Vec<Block>; 2] {
    let (mut fields, mut marked) = (list(), marked_list());
    fields[3] = paragraph("Figure 3", vec![end(FieldSpan::Tail, 0, 5)]);
    with_markup(&mut marked[3], 5, vec![mark("end")]);
    [fields, marked]
}

/// The texts and the fields of `doc`.
fn said(doc: &DocumentTree) -> (Vec<&str>, String) {
    (texts(&doc.blocks), parts(&doc.blocks))
}

/// Accepted, a deletion of review mode leaves what a plain one leaves, down to
/// the ends of the fields; rejected, all.
#[test]
fn an_accepted_deletion_leaves_what_a_plain_one_leaves() {
    let lists = LISTS.map(|list| list()).into_iter();
    let lists = lists.chain(ends_on_a_line_of_its_own());
    for blocks in lists.chain(ends_in_a_line()) {
        let before = DocumentTree::from_blocks(blocks);
        let mut places: Vec<(u32, u32)> = Vec::new();
        for (block, text) in (0..).zip(texts(&before.blocks)) {
            let len = text.len() as u32;
            places.extend([0, 3, len].map(|offset| (block, offset.min(len))));
        }
        places.dedup();
        for (n, from) in places.iter().enumerate() {
            for to in &places[n + 1..] {
                let (a, b) = (at(from.0, from.1), at(to.0, to.1));
                let tracked = before.try_tracked_delete_range(a, b, "A", "d");
                let tracked = tracked.expect("review mode records it").doc;
                let accepted = tracked.resolve_all_revisions(true);
                let plain = deleted(&before, *from, *to);
                assert_eq!(said(&accepted), said(&plain), "{from:?} {to:?}");
                let rejected = tracked.resolve_all_revisions(false);
                assert_eq!(said(&rejected), said(&before), "{from:?} {to:?}");
            }
        }
    }
}

/// Enter behind the end of a list, taken back: the line that goes is the new
/// one, not the one that holds the end.
#[test]
fn a_rejected_line_leaves_the_end_in_front_of_it() {
    for blocks in ends_on_a_line_of_its_own() {
        let before = DocumentTree::from_blocks(blocks);
        let split = before.tracked_split_paragraph(at(4, 0), "A", "d");
        assert_eq!(split.blocks.len(), before.blocks.len() + 1);
        let back = split.resolve_all_revisions(false);
        assert_eq!(said(&back), said(&before));
        assert_eq!(parts(&back.blocks), WHOLE);
    }
}

#[test]
fn only_the_paragraph_of_the_other_end_is_changed() {
    let before = DocumentTree::from_blocks(list());
    let after = deleted(&before, (2, 3), (4, 2));
    let block = |doc: &DocumentTree, k: usize| Arc::clone(doc.blocks.shared(k).expect("there"));
    let same = |k: usize| Arc::ptr_eq(&block(&before, k), &block(&after, k));
    assert!(same(0));
    assert!(!same(1), "it held the other end");
    let first = after.blocks[1].as_paragraph().expect("the first entry");
    assert!(first.dirty && first.source_xml.is_none());

    let typed = before.insert_text(at(4, 0), "x");
    let settled = typed.clone().with_whole_fields(&before);
    assert!(settled.blocks.ptr_eq(&typed.blocks));
}

/// What a file brought half is no work of the edit.
#[test]
fn a_lone_field_character_of_a_file_stays() {
    let mut blocks = marked_list();
    with_markup(&mut blocks[0], 0, vec![mark("end")]);
    with_markup(&mut blocks[4], 5, vec![mark("begin"), mark("separate")]);
    let before = DocumentTree::from_blocks(blocks);
    let after = deleted(&before, (2, 3), (3, 8));
    assert_eq!(parts(&after.blocks), "end begin code end begin code");
    let after = deleted(&before, (2, 3), (4, 2));
    assert_eq!(parts(&after.blocks), "end begin code");
    let markers = |k: usize| {
        let p = after.blocks[k].as_paragraph().expect("a paragraph");
        p.source_markup.as_deref().map_or(0, |m| m.markers.len())
    };
    assert_eq!([markers(0), markers(1), markers(2)], [1, 0, 2]);
}

#[test]
fn a_field_around_another_loses_only_its_own_ends() {
    let inner = Field {
        instruction: "IF".into(),
        ..end(FieldSpan::Head, 2, 8)
    };
    let mut blocks = list();
    blocks[2] = paragraph("Figure 2", vec![inner]);
    let ends = vec![end(FieldSpan::Tail, 0, 4), end(FieldSpan::Tail, 0, 8)];
    blocks[3] = paragraph("Figure 3", ends);
    let before = DocumentTree::from_blocks(blocks);
    let after = deleted(&before, (0, 2), (1, 4));
    assert_eq!(parts(&after.blocks), WHOLE);
    let codes = after.blocks.iter().filter_map(Block::as_paragraph);
    let codes: Vec<&str> = codes
        .flat_map(|p| &p.fields)
        .map(|f| f.instruction.as_str())
        .collect();
    assert_eq!(codes, ["IF", ""]);
}

fn table(cells: Vec<Vec<Block>>) -> Block {
    let cell = |blocks| TableCell {
        blocks,
        ..Default::default()
    };
    Block::Table(Table {
        grid: vec![4000; cells.len()],
        rows: vec![TableRow {
            cells: cells.into_iter().map(cell).collect(),
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })
}

fn with_box(story: Vec<Block>) -> Block {
    let mut host = paragraph("\u{FFFC}", vec![]);
    let p = host.as_paragraph_mut().expect("a paragraph");
    p.inline_objects.push(crate::InlineObject {
        at: 0,
        kind: InlineKind::TextBox {
            width_emu: 914_400,
            height_emu: 914_400,
            story: Box::new(TextBoxStory {
                body: story,
                ..Default::default()
            }),
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    host
}

/// Two fields side by side, and the ends of one of them.
#[test]
fn an_empty_field_goes_only_when_the_edit_emptied_it() {
    for list in LISTS {
        let mut blocks = list();
        blocks.extend(list());
        let before = DocumentTree::from_blocks(blocks);
        let after = deleted(&before, (1, 0), (3, 8));
        assert_eq!(parts(&after.blocks), WHOLE);
        assert_eq!(texts(&after.blocks)[..3], ["above", "", "below"]);
        let first = after.blocks[1].as_paragraph().expect("a paragraph");
        assert!(pieces(first).is_empty());
    }
    /* What a file has: a field without a result. */
    let mut blocks = list();
    with_markup(&mut blocks[0], 2, vec![mark("begin"), mark("end")]);
    let before = DocumentTree::from_blocks(blocks);
    let after = deleted(&before, (2, 3), (4, 2));
    assert_eq!(parts(&after.blocks), "begin end");
}

/// The rule holds in every story, at any depth.
#[test]
fn every_story_has_whole_fields() {
    for list in LISTS {
        let cell = table(vec![vec![paragraph("left", vec![])], list()]);
        let nested = table(vec![vec![cell.clone()]]);
        let mut doc = DocumentTree::from_blocks(vec![cell, nested, with_box(list())]);
        doc.headers.insert("h".into(), list());
        doc.footers.insert("f".into(), vec![with_box(list())]);
        let edited = |blocks: &mut Vec<Block>| {
            /* The last entry goes, and the paragraph below with it. */
            blocks.truncate(blocks.len() - 2);
        };
        let whole = |doc: &DocumentTree| -> Vec<(StoryRef, String)> {
            let stories = doc.stories().into_iter();
            stories.map(|(at, blocks)| (at, parts(blocks))).collect()
        };
        assert_eq!(whole(&doc).len(), 5, "{:?}", whole(&doc));

        for (at, blocks) in doc.stories() {
            if at.is_body() {
                continue;
            }
            let mut blocks: Vec<Block> = blocks.into_iter().cloned().collect();
            if blocks.len() == 1 {
                /* The footer itself, only its box has the list. */
                continue;
            }
            edited(&mut blocks);
            let half = doc.with_story_blocks(&at, blocks).expect("there");
            let settled = half.with_whole_fields(&doc);
            for (story, parts) in whole(&settled) {
                let hosts = story.boxes.len() < at.boxes.len() && story.root == at.root;
                if story == at {
                    assert_eq!(parts, "", "{at:?}");
                } else if !hosts {
                    let was = whole(&doc).into_iter().find(|(s, _)| *s == story);
                    assert_eq!(Some(parts), was.map(|w| w.1), "{at:?}: {story:?}");
                }
            }
        }

        for path in [vec![(0, 1)], vec![(1, 0), (0, 1)]] {
            let mut half = doc.clone();
            let top = half.blocks.get_mut(path[0].0).expect("a table");
            let mut at = Some(top);
            let mut cell: Option<&mut Vec<Block>> = None;
            for (depth, (_, col)) in path.iter().enumerate() {
                let Some(Block::Table(t)) = at.take() else {
                    panic!("a table");
                };
                let blocks = &mut t.rows[0].cells[*col].blocks;
                if depth + 1 < path.len() {
                    at = blocks.first_mut();
                } else {
                    cell = Some(blocks);
                }
            }
            edited(cell.expect("the cell of the list"));
            let settled = half.with_whole_fields(&doc);
            let table = settled.blocks.get(path[0].0);
            assert_eq!(parts(table), "", "{path:?}");
            let Some(Block::Table(table)) = table else {
                panic!("a table");
            };
            assert!(table.dirty && table.source_xml.is_none());
            let other = settled.blocks.get(1 - path[0].0);
            assert_eq!(parts(other), WHOLE);
        }
    }
}

#[test]
fn a_note_has_whole_fields() {
    let doc = DocumentTree::from_text("text");
    let (mut before, id) = doc.insert_note_at(at(0, 4), NoteKind::Footnote);
    let id = id as i32;
    let body = |doc: &mut DocumentTree| {
        let note = doc.footnote_stories.get_mut(&id).expect("the note");
        std::mem::take(&mut note.body)
    };
    body(&mut before);
    let with = |doc: &DocumentTree, body: Vec<Block>| {
        let mut doc = doc.clone();
        let note = doc.footnote_stories.get_mut(&id).expect("the note");
        note.body = body;
        note.dirty = false;
        doc
    };
    let before = with(&before, list());
    let half = with(&before, list().into_iter().take(3).collect());
    let settled = half.with_whole_fields(&before);
    let note = &settled.footnote_stories[&id];
    assert_eq!(parts(&note.body), "");
    assert_eq!(texts(&note.body), ["above", "Figure 1", "Figure 2"]);
    assert!(note.dirty);
}

/// A copy of a part of a cell holds no half field either.
#[test]
fn a_slice_of_a_cell_has_whole_fields() {
    let doc = DocumentTree::from_blocks(vec![table(vec![list()])]);
    let inside = |k: u32, offset: u32| LogicalPos {
        path: BlockPath::top(0)
            .push(PathStep::Cell { row: 0, col: 0 })
            .push(PathStep::Block(k)),
        offset,
    };
    let part = doc.slice_blocks(inside(2, 3), inside(4, 2));
    assert_eq!(texts(&part), ["ure 2", "Figure 3", "be"]);
    assert_eq!(parts(&part), "");
    let all = doc.slice_blocks(inside(0, 2), inside(4, 2));
    assert_eq!(parts(&all), WHOLE);
}
