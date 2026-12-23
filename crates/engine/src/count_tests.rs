//! Issue #717 — the document counts (images, words, characters) reach
//! every paragraph that paints: tables nested in cells, text-box stories
//! and the referenced footnote / endnote stories. The walk they shared
//! stopped one cell level deep, and the word / character counts ignored
//! note and text-box text.

use super::*;

fn para(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

fn image(at: u32, rel: &str) -> InlineObject {
    InlineObject {
        at,
        kind: InlineKind::Image {
            rel_id: rel.into(),
            width_emu: 1,
            height_emu: 1,
            media_key: None,
            framing: Default::default(),
        },
        anchor: None,
        source_xml: None,
        drawing: None,
    }
}

fn table(cells: Vec<Vec<Block>>) -> Block {
    Block::Table(Table {
        grid: vec![1000; cells.len()],
        rows: vec![TableRow {
            cells: cells
                .into_iter()
                .map(|blocks| TableCell {
                    blocks,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }],
        ..Default::default()
    })
}

/// A body table whose only cell holds a table whose cell holds `inner`.
fn nested(inner: Vec<Block>) -> DocumentTree {
    let mut d = DocumentTree::from_text("top");
    d.blocks
        .push_back(table(vec![vec![para("outer cell"), table(vec![inner])]]));
    d
}

#[test]
fn a_picture_in_a_nested_table_is_counted() {
    let mut pictured = Paragraph {
        text: "\u{FFFC}".into(),
        inline_objects: vec![image(0, "deep")],
        ..Default::default()
    };
    let d = nested(vec![Block::Paragraph(pictured.clone())]);
    assert_eq!(d.count_inline_images(), 1, "the nested cell's picture");
    assert_eq!(d.count_floating_images(), 0);

    if let Some(io) = pictured.inline_objects.first_mut() {
        io.anchor = Some(Box::new(FloatAnchor::default()));
    }
    let d = nested(vec![Block::Paragraph(pictured)]);
    assert_eq!(d.count_floating_images(), 1, "a floating one too");
}

#[test]
fn words_and_characters_of_a_nested_table_are_counted() {
    let d = nested(vec![para("deep inner words")]);
    /* "top" + "outer cell" + "deep inner words" */
    assert_eq!(d.word_count(), 1 + 2 + 3);
    assert_eq!(d.character_count(), 3 + 10 + 16);
}

#[test]
fn a_continuation_cell_paints_nothing_and_counts_nothing() {
    let mut d = DocumentTree::from_text("top");
    d.blocks.push_back(Block::Table(Table {
        grid: vec![1000],
        rows: vec![
            TableRow {
                cells: vec![TableCell {
                    props: CellProperties {
                        v_merge: VMergeRole::Restart,
                        ..Default::default()
                    },
                    blocks: vec![para("shown")],
                    ..Default::default()
                }],
                ..Default::default()
            },
            TableRow {
                cells: vec![TableCell {
                    props: CellProperties {
                        v_merge: VMergeRole::Continue,
                        ..Default::default()
                    },
                    blocks: vec![para("hidden words here")],
                    ..Default::default()
                }],
                ..Default::default()
            },
        ],
        ..Default::default()
    }));
    assert_eq!(d.word_count(), 2);
}

#[test]
fn text_box_and_note_text_is_counted_and_objects_are_not_characters() {
    let d = DocumentTree::from_text("one two");
    assert_eq!((d.word_count(), d.character_count()), (2, 7));

    /* A text box anchored in the body: its anchor is no character, its
    story's text is. */
    let (d, host, at) =
        d.insert_text_box_at(LogicalPos::new(BlockPath::top(0), 7), 914_400, 914_400);
    let d = d.with_updated_text_box(&host, at, vec![para("box words")]);
    assert_eq!(d.word_count(), 2 + 2);
    assert_eq!(d.character_count(), 7 + 9);

    /* A footnote: the reference mark and the note's own mark are
    objects; the note text counts. */
    let (mut d, id) = d.insert_note_at(LogicalPos::new(BlockPath::top(0), 3), NoteKind::Footnote);
    let story = d
        .footnote_stories
        .get_mut(&(id as i32))
        .expect("the minted note");
    if let Some(Block::Paragraph(p)) = story.body.first_mut() {
        p.text.push_str("note text here");
    }
    /* The note body opens with its self-mark and a space. */
    assert_eq!(d.word_count(), 2 + 2 + 3);
    assert_eq!(d.character_count(), 7 + 9 + 1 + 14);

    /* An unreferenced (orphan / separator) note never counts. */
    d.footnote_stories.insert(
        -1,
        NoteStory {
            id: -1,
            body: vec![para("separator words never counted")],
            ..Default::default()
        },
    );
    assert_eq!(d.word_count(), 2 + 2 + 3);
}
