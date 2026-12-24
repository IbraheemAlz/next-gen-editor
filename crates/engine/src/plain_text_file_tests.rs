//! Issue #1091 - a `.txt` file has the text of the notes and boxes too.

use crate::{
    Block, DocumentTree, InlineKind, InlineObject, NoteAnchor, NoteKind, NoteStory, NoteType,
    Paragraph, SpanStyle, Table, TableCell, TableRow, TextBoxStory,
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

fn reference(kind: NoteKind, id: u32, custom_mark_follows: bool) -> InlineKind {
    match kind {
        NoteKind::Footnote => InlineKind::FootnoteRef {
            id,
            custom_mark_follows,
        },
        NoteKind::Endnote => InlineKind::EndnoteRef {
            id,
            custom_mark_follows,
        },
    }
}

fn own_number(kind: NoteKind) -> InlineKind {
    InlineKind::NoteSelfRef { kind }
}

fn with_note(mut doc: DocumentTree, anchor: NoteAnchor, body: Vec<Paragraph>) -> DocumentTree {
    let id = anchor.id as i32;
    let story = NoteStory {
        id,
        kind: anchor.kind,
        note_type: NoteType::Normal,
        body: body.into_iter().map(Block::Paragraph).collect(),
        ..NoteStory::default()
    };
    match anchor.kind {
        NoteKind::Footnote => doc.footnote_stories.insert(id, story),
        NoteKind::Endnote => doc.endnote_stories.insert(id, story),
    };
    doc
}

fn doc(paragraphs: Vec<Paragraph>) -> DocumentTree {
    DocumentTree {
        blocks: paragraphs.into_iter().map(Block::Paragraph).collect(),
        ..DocumentTree::from_text("")
    }
}

fn text_box(paragraphs: Vec<Paragraph>) -> InlineKind {
    InlineKind::TextBox {
        width_emu: 914_400,
        height_emu: 914_400,
        story: Box::new(TextBoxStory {
            body: paragraphs.into_iter().map(Block::Paragraph).collect(),
            ..TextBoxStory::default()
        }),
    }
}

fn picture() -> InlineKind {
    InlineKind::Image {
        rel_id: "rId1".into(),
        width_emu: 914_400,
        height_emu: 914_400,
        media_key: None,
        framing: Default::default(),
    }
}

#[test]
fn every_note_stands_once_behind_the_text_with_its_number() {
    use NoteKind::{Endnote, Footnote};
    let note = |kind, id| NoteAnchor { kind, id };
    let mut d = doc(vec![
        paragraph(
            "one\u{fffc} two\u{fffc} mark\u{fffc}*.",
            vec![
                reference(Footnote, 7, false),
                reference(Endnote, 2, false),
                reference(Footnote, 9, true),
            ],
        ),
        paragraph("three\u{fffc}", vec![reference(Footnote, 3, false)]),
    ]);
    for (anchor, body) in [
        (
            note(Footnote, 7),
            vec![
                paragraph("\u{fffc} First note,", vec![own_number(Footnote)]),
                paragraph("with a second line.", vec![]),
            ],
        ),
        (note(Footnote, 9), vec![paragraph("* By hand.", vec![])]),
        /* Its number was deleted from its text; the reader needs it. */
        (note(Footnote, 3), vec![paragraph("Bare.", vec![])]),
        (
            note(Endnote, 2),
            vec![paragraph("\u{fffc}Glued.", vec![own_number(Endnote)])],
        ),
        /* Nothing refers to it: no page shows it. */
        (note(Footnote, 11), vec![paragraph("Nowhere.", vec![])]),
    ] {
        d = with_note(d, anchor, body);
    }
    assert_eq!(
        d.to_plain_text_file(),
        "one[1] two[i] mark*.\nthree[2]\n\n\
         [1] First note,\nwith a second line.\n* By hand.\n[2] Bare.\n\n\
         [i] Glued."
    );
    /* A document without notes ends with its text. */
    assert_eq!(
        doc(vec![paragraph("end", vec![])]).to_plain_text_file(),
        "end"
    );
}

/// Hidden text stays in the document, in a note as in the body, and so does
/// the note of a hidden reference.
#[test]
fn hidden_notes_stay_in_the_document() {
    let kind = NoteKind::Footnote;
    let mut body = paragraph(
        "a\u{fffc}b\u{fffc}",
        vec![reference(kind, 1, false), reference(kind, 2, false)],
    );
    let hidden = || SpanStyle {
        vanish: Some(true),
        ..SpanStyle::default()
    };
    body = body.set_style(1, 4, hidden());
    let shown = paragraph("\u{fffc} seen, secret", vec![own_number(kind)]);
    let secret = shown.text.len() as u32;
    let shown = shown.set_style(secret - 8, secret, hidden());
    let d = doc(vec![body]);
    let d = with_note(
        d,
        NoteAnchor { kind, id: 1 },
        vec![paragraph("unseen", vec![])],
    );
    let d = with_note(d, NoteAnchor { kind, id: 2 }, vec![shown]);
    assert_eq!(d.to_plain_text_file(), "ab[1]\n\n[1] seen");
}

#[test]
fn the_text_of_a_box_has_lines_of_its_own_and_a_picture_none() {
    let two = || {
        text_box(vec![
            paragraph("In the box", vec![]),
            paragraph("line two", vec![]),
        ])
    };
    let d = doc(vec![
        paragraph("Before\u{fffc} and after", vec![two()]),
        paragraph("\u{fffc}", vec![two()]),
        paragraph("The logo\u{fffc}.", vec![picture()]),
    ]);
    assert_eq!(
        d.to_plain_text_file(),
        "Before and after\nIn the box\nline two\nIn the box\nline two\nThe logo."
    );
}

/// Issue #131 - a cell of a table refers to a note like any other text.
#[test]
fn the_notes_of_a_table_stand_among_the_others() {
    let refers = |text: &str, id| paragraph(text, vec![reference(NoteKind::Footnote, id, false)]);
    let cell = |p| TableCell {
        blocks: vec![Block::Paragraph(p)],
        ..TableCell::default()
    };
    let row = TableRow {
        cells: vec![
            cell(refers("cell\u{fffc}", 2)),
            cell(paragraph("plain", vec![])),
        ],
        ..TableRow::default()
    };
    let mut d = doc(vec![refers("before\u{fffc}", 1)]);
    d.blocks.push_back(Block::Table(Table {
        rows: vec![row].into(),
        ..Table::default()
    }));
    d.blocks
        .push_back(Block::Paragraph(refers("after\u{fffc}", 3)));
    for (id, text) in [(1, "one"), (2, "two"), (3, "three")] {
        let kind = NoteKind::Footnote;
        d = with_note(d, NoteAnchor { kind, id }, vec![paragraph(text, vec![])]);
    }
    assert_eq!(
        d.to_plain_text_file(),
        "before[1]\ncell[2]\tplain\nafter[3]\n\n[1] one\n[2] two\n[3] three"
    );
}
