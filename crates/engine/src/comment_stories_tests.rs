//! Issue #264 — comments outside the body.

use crate::{
    Block, BlockPath, CommentAnchor, CommentAnchorKind, DocumentTree, InlineKind, InlineObject,
    LogicalPos, Paragraph, PathStep, SourceMarker, SourceMarkup, StoryRef, StoryRoot, Table,
    TableCell, TableRow, TextBoxStory,
};

use CommentAnchorKind::{RangeEnd, RangeStart, Reference};

/// A paragraph of `text` with a mark of a comment at each offset.
fn marked(text: &str, marks: &[(CommentAnchorKind, u32, u32)]) -> Block {
    let marker = |&(kind, id, at): &(CommentAnchorKind, u32, u32)| {
        let anchor = CommentAnchor { kind, id };
        SourceMarker {
            comment: Some(anchor),
            ..SourceMarker::verbatim(at, anchor.element(Some("CommentReference")).into_bytes())
        }
    };
    Block::Paragraph(Paragraph {
        text: text.into(),
        source_markup: Some(Box::new(SourceMarkup {
            text_len: text.len() as u32,
            markers: marks.iter().map(marker).collect(),
            ..SourceMarkup::default()
        })),
        ..Paragraph::default()
    })
}

/// A document with one header and the comments `ids`, none of them in the body.
fn with_header(blocks: Vec<Block>, ids: &[u32]) -> DocumentTree {
    let mut doc = DocumentTree::from_text("the body");
    doc.headers.insert("rId7".into(), blocks);
    doc.body_section.header_refs.default = Some("rId7".into());
    for id in ids {
        doc.comment_defs.insert(*id, Default::default());
    }
    doc
}

fn header() -> StoryRef {
    StoryRef::of(StoryRoot::Header("rId7".into()))
}

/// `(id, start offset, end offset)` of what the header holds, in one paragraph.
fn found(doc: &DocumentTree) -> Vec<(u32, u32, u32)> {
    let of = |c: crate::StoryComment| {
        assert_eq!(c.story, header());
        (c.id, c.start.offset, c.end.offset)
    };
    doc.story_comments().into_iter().map(of).collect()
}

#[test]
fn a_comment_of_a_header_is_found_with_the_text_it_is_on() {
    let whole = [(RangeStart, 4, 2), (RangeEnd, 4, 5), (Reference, 4, 5)];
    let doc = with_header(vec![marked("the head", &whole)], &[4]);
    assert_eq!(found(&doc), [(4, 2, 5)]);
    let (story, start, end) = doc.comment_place(4).unwrap();
    assert_eq!((story, start.offset, end.offset), (header(), 2, 5));

    /* By its reference alone it marks a place; so does half a range. */
    let doc = with_header(vec![marked("the head", &[(Reference, 4, 3)])], &[4]);
    assert_eq!(found(&doc), [(4, 3, 3)]);
    let half = [(RangeEnd, 4, 3), (Reference, 4, 3)];
    let doc = with_header(vec![marked("the head", &half)], &[4]);
    assert_eq!(found(&doc), [(4, 3, 3)]);

    /* A mark of a comment the document does not have is none. */
    let doc = with_header(vec![marked("the head", &whole)], &[5]);
    assert_eq!(found(&doc), []);
    assert_eq!(doc.comment_place(4), None);
}

#[test]
fn the_comments_of_the_body_are_not_asked_for_in_the_stories() {
    let whole = [(RangeStart, 1, 0), (RangeEnd, 1, 3), (Reference, 1, 3)];
    let doc = with_header(vec![marked("the head", &whole)], &[]);
    let at = |offset| LogicalPos::new(BlockPath::top(0), offset);
    let (doc, id) = doc.insert_comment(at(0), at(3), "why".into(), "A".into(), String::new());
    assert_eq!(id, 1);
    assert_eq!(doc.story_comments(), [], "number 1 is the body's");
    let (story, start, end) = doc.comment_place(1).unwrap();
    assert!(story.is_body());
    assert_eq!((start, end), (at(0), at(3)));
}

#[test]
fn an_edit_of_the_story_takes_the_comment_along() {
    let whole = [(RangeStart, 4, 4), (RangeEnd, 4, 8), (Reference, 4, 8)];
    let doc = with_header(vec![marked("the head", &whole)], &[4]);
    let at = |offset| LogicalPos::new(BlockPath::top(0), offset);
    let edit = |f: &dyn Fn(&DocumentTree) -> DocumentTree| {
        let tree = f(&doc.story_tree(&header()).unwrap());
        doc.with_story_edit(&header(), &tree).unwrap()
    };
    let typed = edit(&|t| t.insert_text(at(0), "see "));
    assert_eq!(found(&typed), [(4, 8, 12)]);
    /* Without its text it stays as a place, as in the body. */
    let cut = edit(&|t| t.delete_range(at(3), at(8)));
    assert_eq!(found(&cut), [(4, 3, 3)]);
    let split = edit(&|t| t.split_paragraph(at(6)));
    let c = &split.story_comments()[0];
    assert_eq!(
        (c.start.path.clone(), c.start.offset),
        (BlockPath::top(0), 4)
    );
    assert_eq!((c.end.path.clone(), c.end.offset), (BlockPath::top(1), 2));
}

#[test]
fn a_reply_there_gets_marks_of_its_own_behind_those_of_its_comment() {
    let whole = [(RangeStart, 4, 2), (RangeEnd, 4, 5), (Reference, 4, 5)];
    let doc = with_header(vec![marked("the head", &whole)], &[4]);
    let (doc, id) = doc
        .reply_to_comment(4, "because".into(), "B".into(), String::new())
        .unwrap();
    assert_eq!(found(&doc), [(4, 2, 5), (id, 2, 5)]);
    assert!(doc.comment_ranges.is_empty(), "the body has no part in it");
    assert!(doc.hf_dirty.headers.contains("rId7"));
    let Block::Paragraph(p) = &doc.headers["rId7"][0] else {
        panic!("a paragraph");
    };
    assert!(p.dirty, "it is written anew");
    let marks: Vec<String> = p
        .source_markup
        .as_ref()
        .unwrap()
        .markers
        .iter()
        .map(|m| String::from_utf8(m.xml.clone()).unwrap())
        .collect();
    let of = |kind, id| CommentAnchor { kind, id }.element(Some("CommentReference"));
    let want = [
        of(RangeStart, 4),
        of(RangeStart, id),
        of(RangeEnd, 4),
        of(RangeEnd, id),
        of(Reference, 4),
        of(Reference, id),
    ];
    assert_eq!(marks, want);

    /* Half a range is not repeated: the reply stands at the reference. */
    let half = [(RangeEnd, 4, 3), (Reference, 4, 3)];
    let doc = with_header(vec![marked("the head", &half)], &[4]);
    let (doc, id) = doc
        .reply_to_comment(4, "because".into(), "B".into(), String::new())
        .unwrap();
    let Block::Paragraph(p) = &doc.headers["rId7"][0] else {
        panic!("a paragraph");
    };
    let of_reply = p
        .source_markup
        .as_ref()
        .unwrap()
        .markers
        .iter()
        .filter_map(|m| m.comment.filter(|c| c.id == id))
        .map(|c| c.kind);
    assert_eq!(of_reply.collect::<Vec<_>>(), [Reference]);

    /* A comment that is marked nowhere takes its answer all the same. */
    let doc = with_header(vec![marked("the head", &[])], &[4]);
    let (doc, id) = doc
        .reply_to_comment(4, "because".into(), "B".into(), String::new())
        .unwrap();
    assert!(doc.has_comment(id));
    assert_eq!(doc.story_comments(), []);
}

#[test]
fn cells_and_text_boxes_of_a_story_are_searched_too() {
    let one = |id| [(RangeStart, id, 0), (RangeEnd, id, 2), (Reference, id, 2)];
    let cell = TableCell {
        blocks: vec![marked("in a cell", &one(2))],
        ..TableCell::default()
    };
    let table = Block::Table(Table {
        grid: vec![2000],
        rows: vec![TableRow {
            cells: vec![cell],
            ..TableRow::default()
        }]
        .into(),
        ..Table::default()
    });
    let boxed = Block::Paragraph(Paragraph {
        text: "\u{FFFC}".into(),
        inline_objects: vec![InlineObject {
            at: 0,
            kind: InlineKind::TextBox {
                width_emu: 914_400,
                height_emu: 914_400,
                story: Box::new(TextBoxStory {
                    body: vec![marked("in a box", &one(3))],
                    ..TextBoxStory::default()
                }),
            },
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        }],
        ..Paragraph::default()
    });
    let doc = with_header(vec![table, boxed], &[2, 3]);
    let all = doc.story_comments();
    assert_eq!(all.iter().map(|c| c.id).collect::<Vec<_>>(), [2, 3]);
    let cell = BlockPath::top(0)
        .push(PathStep::Cell { row: 0, col: 0 })
        .push(PathStep::Block(0));
    assert_eq!(all[0].start.path, cell);
    assert_eq!(all[1].story.boxes, [(BlockPath::top(1), 0)]);
    for of in [2, 3] {
        let (doc, id) = doc
            .reply_to_comment(of, "because".into(), "B".into(), String::new())
            .unwrap();
        let (story, start, end) = doc.comment_place(id).unwrap();
        let parent = doc.comment_place(of).unwrap();
        assert_eq!((story, start, end), parent);
    }
}
