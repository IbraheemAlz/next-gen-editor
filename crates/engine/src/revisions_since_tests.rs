//! Issue #1071 — whether an edit brought a tracked change is read off what it
//! changed ([`ChangeTally`]).

use super::*;

fn insertion() -> Revision {
    Revision {
        start: 0,
        end: 0,
        kind: RevisionKind::Insert,
        author: "Reviewer".into(),
        date: String::new(),
        id: None,
        prev_attrs: None,
        move_name: None,
    }
}

fn paragraph(text: &str, tracked: bool) -> Block {
    let mut p = Paragraph {
        text: text.into(),
        ..Default::default()
    };
    if tracked {
        p.mark_revisions.push(insertion());
    }
    Block::Paragraph(p)
}

fn table(rows: usize) -> Block {
    let row = |r: usize| TableRow {
        cells: vec![TableCell {
            blocks: vec![paragraph(&format!("row {r}"), false)],
            ..Default::default()
        }],
        ..Default::default()
    };
    Block::Table(Table {
        rows: (0..rows).map(row).collect(),
        ..Default::default()
    })
}

fn document() -> DocumentTree {
    DocumentTree {
        blocks: [
            paragraph("above", false),
            table(40),
            paragraph("below", false),
        ]
        .into_iter()
        .collect(),
        ..Default::default()
    }
}

/// [`ChangeTally::holds`] of a document that was `before`.
fn since(before: &DocumentTree, doc: &DocumentTree) -> bool {
    let mut tally = ChangeTally::default();
    tally.holds(before);
    tally.holds(doc)
}

/// Every way a change can come in, asked both ways.
#[test]
fn a_change_is_seen_wherever_it_comes_in() {
    let before = document();
    assert!(!before.has_revisions() && !since(&before, &before));
    let tracked = |b: &mut Block| *b = paragraph("new", true);
    type Edit = Box<dyn Fn(&mut DocumentTree)>;
    let in_row = |row: usize| -> Edit {
        Box::new(move |doc| {
            if let Some(Block::Table(t)) = doc.blocks.get_mut(1) {
                t.rows[row].cells[0].blocks[0] = paragraph("new", true);
            }
        })
    };
    let edits: Vec<(&str, Edit)> = vec![
        (
            "a paragraph",
            Box::new(move |d| d.blocks.iter_mut().take(1).for_each(tracked)),
        ),
        (
            "a new block",
            Box::new(|d| d.blocks.push_back(paragraph("new", true))),
        ),
        ("the first row", in_row(0)),
        ("a row", in_row(17)),
        ("the last row", in_row(39)),
        (
            "a row itself",
            Box::new(|d| {
                if let Some(Block::Table(t)) = d.blocks.get_mut(1) {
                    t.rows[3].props.revisions.push(insertion());
                }
            }),
        ),
        (
            "the table itself",
            Box::new(|d| {
                if let Some(Block::Table(t)) = d.blocks.get_mut(1) {
                    t.props.change = Some(Box::new(PropsChange {
                        revision: insertion(),
                        before: Default::default(),
                        grid: Vec::new(),
                    }));
                }
            }),
        ),
        (
            "a header",
            Box::new(|d| {
                d.headers
                    .insert("rId1".into(), vec![paragraph("new", true)]);
            }),
        ),
        (
            "the section",
            Box::new(|d| {
                d.body_section.change = Some(Box::new(SectionChange {
                    revision: insertion(),
                    before: Default::default(),
                }));
            }),
        ),
        (
            "a note the text now refers to",
            Box::new(|d| {
                let story = NoteStory {
                    id: 2,
                    kind: NoteKind::Footnote,
                    note_type: NoteType::Normal,
                    body: vec![paragraph("new", true)],
                    source_xml: None,
                    dirty: false,
                };
                d.footnote_stories.insert(2, story);
            }),
        ),
    ];
    for (what, edit) in edits {
        let mut after = before.clone();
        edit(&mut after);
        assert_eq!(since(&before, &after), after.has_revisions(), "{what}");
        assert!(!since(&after, &before), "{what}, undone");
    }
    let mut plain = before.clone();
    if let Some(Block::Table(t)) = plain.blocks.get_mut(1) {
        t.rows[5].cells[0].blocks[0] = paragraph("typed", false);
        t.rows.remove(7);
    }
    assert!(!since(&before, &plain));
}
