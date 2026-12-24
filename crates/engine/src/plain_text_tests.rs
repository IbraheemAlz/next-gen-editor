//! Issues #835 / #1038 — what a copy says in plain text.

use crate::{
    Block, BlockPath, DocumentTree, InlineKind, InlineObject, LogicalPos, NoteKind, Paragraph,
    Table, TextBoxStory,
};

const OBJECT: char = '\u{fffc}';

/// `text` with `kinds` at its object characters.
fn paragraph(text: &str, kinds: Vec<InlineKind>) -> Paragraph {
    let places = text.match_indices(OBJECT).map(|(at, _)| at as u32);
    let object = |(at, kind)| InlineObject {
        at,
        kind,
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    };
    Paragraph {
        text: text.into(),
        inline_objects: places.zip(kinds).map(object).collect(),
        ..Paragraph::default()
    }
}

fn doc(blocks: Vec<Block>) -> DocumentTree {
    DocumentTree {
        blocks: blocks.into_iter().collect(),
        ..DocumentTree::from_text("")
    }
}

/// The plain text of a copy of the whole body.
fn copied(d: &DocumentTree) -> String {
    let first = d.path_to_first_paragraph_deep().expect("a paragraph");
    let last = d.path_to_last_paragraph_deep().expect("a paragraph");
    let end = d.paragraph_at_path(&last).expect("a paragraph").text.len();
    let range = d.range_targets(
        &LogicalPos::new(first, 0),
        &LogicalPos::new(last, end as u32),
    );
    d.targets_plain_text(&range)
}

fn footnote(id: u32, custom: bool) -> InlineKind {
    InlineKind::FootnoteRef {
        id,
        custom_mark_follows: custom,
    }
}

fn text_box(text: &str) -> InlineKind {
    InlineKind::TextBox {
        width_emu: 914_400,
        height_emu: 914_400,
        story: Box::new(TextBoxStory {
            body: vec![Block::Paragraph(paragraph(text, vec![]))],
            ..TextBoxStory::default()
        }),
    }
}

#[test]
fn no_object_character_leaves_the_document() {
    let tab = InlineKind::PositionalTab {
        alignment: Default::default(),
        relative_to: Default::default(),
        leader: Default::default(),
    };
    let d = doc(vec![
        Block::Paragraph(paragraph(
            "one\u{fffc} two\u{fffc}*",
            vec![footnote(2, false), footnote(3, true)],
        )),
        Block::Paragraph(paragraph("a\u{fffc}b\u{fffc}c", vec![text_box("in"), tab])),
        Block::Paragraph(paragraph(
            "\u{fffc} note",
            vec![InlineKind::NoteSelfRef {
                kind: NoteKind::Footnote,
            }],
        )),
    ]);
    assert_eq!(copied(&d), "one[1] two*\nab\tc\n note");
    assert!(!d.to_plain_text_file().contains(OBJECT));
}

#[test]
fn a_line_break_is_a_new_line() {
    let text = "a\u{2028}b\rc\u{e}d\u{c}e";
    let d = doc(vec![Block::Paragraph(paragraph(text, vec![]))]);
    assert_eq!(copied(&d), "a\nb\nc\nd\u{c}e");
    assert_eq!(d.to_plain_text_file(), "a\nb\nc\nd\u{c}e");
}

/// A row of a table is one line, whatever its cells hold.
#[test]
fn a_break_in_a_copied_cell_is_a_space() {
    let d = DocumentTree::from_text("");
    let (d, _) = d
        .insert_table_at_caret(&LogicalPos::new(BlockPath::top(0), 0), 1, 2, false, None)
        .expect("a table");
    let mut blocks: Vec<Block> = d.blocks.iter().cloned().collect();
    let cells = |t: &mut Table| {
        for (cell, text) in t.rows[0].cells.iter_mut().zip(["a\u{2028}b", "c\u{c}\td"]) {
            cell.blocks = vec![Block::Paragraph(paragraph(text, vec![]))];
        }
    };
    for block in &mut blocks {
        if let Block::Table(t) = block {
            cells(t);
        }
    }
    let d = doc(blocks);
    assert_eq!(copied(&d).trim_matches('\n'), "a b\tc  d");
    assert_eq!(d.to_plain_text_file().trim_matches('\n'), "a b\tc  d");
}
