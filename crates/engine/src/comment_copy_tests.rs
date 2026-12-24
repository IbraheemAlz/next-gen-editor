//! Issue #1277 — the names of comments on their way with a copy.

use super::*;
use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::{Block, SourceMarker};

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// `texts` with a comment on `from..to`.
fn commented(texts: &[&str], from: (u32, u32), to: (u32, u32)) -> DocumentTree {
    let doc = DocumentTree::from_paragraphs(texts.iter().map(|t| t.to_string()));
    let (start, end) = (at(from.0, from.1), at(to.0, to.1));
    let (author, date) = ("Sara".to_owned(), "2026-12-01T10:00:00Z".to_owned());
    doc.insert_comment(start, end, "Why?".into(), author, date)
        .0
}

/// What a copy of `from..to` keeps in the page; `None`: no comment.
fn kept(doc: &DocumentTree, from: (u32, u32), to: (u32, u32)) -> Option<String> {
    let targets = doc.range_targets(&at(from.0, from.1), &at(to.0, to.1));
    let blocks = doc.slice_with_comments(&targets)?;
    Some(to_clipboard_html(&blocks, doc).html)
}

/// The names in what is read of `html` for `doc`: block, place, which end.
fn read(doc: &DocumentTree, html: &str, takes: bool) -> Vec<(usize, u32, CommentAnchorKind)> {
    let mut target = HtmlTarget::new(doc).taking_comments(takes);
    let blocks = from_html_blocks_into(html, &mut target);
    let found = blocks.iter().enumerate().flat_map(|(i, b)| {
        let p = b.as_paragraph().expect("a paragraph");
        names(p).map(move |(at, c)| (i, at, c.kind))
    });
    let found: Vec<_> = found.collect();
    assert!(target.finish().commented || found.is_empty());
    found
}

#[test]
fn a_copy_names_the_comments_all_of_whose_text_it_has() {
    let doc = commented(&["one two", "", "three four"], (0, 4), (2, 5));
    let html = kept(&doc, (0, 0), (2, 10)).expect("all of it is copied");
    assert!(!html.contains("Why") && !html.contains("Sara"), "{html}");
    let ends = [
        (0, 4, CommentAnchorKind::RangeStart),
        (2, 5, CommentAnchorKind::RangeEnd),
    ];
    assert_eq!(read(&doc, &html, true), ends);
    assert_eq!(read(&doc, &html, false), []);
    /* Just that text; one letter less at either end. */
    assert!(kept(&doc, (0, 4), (2, 5)).is_some());
    assert_eq!(kept(&doc, (0, 5), (2, 10)), None);
    assert_eq!(kept(&doc, (0, 0), (2, 4)), None);
}

/// An empty line at an end of it has no text a name could stand at.
#[test]
fn a_comment_that_begins_in_an_empty_line_is_named_at_the_first_text() {
    let doc = commented(&["", "text", ""], (0, 0), (2, 0));
    let html = kept(&doc, (0, 0), (2, 0)).expect("all of it is copied");
    let ends = [
        (1, 0, CommentAnchorKind::RangeStart),
        (1, 4, CommentAnchorKind::RangeEnd),
    ];
    assert_eq!(read(&doc, &html, true), ends);
}

/// A comment on a place has no text that could take it along.
#[test]
fn a_comment_on_a_place_stays() {
    let doc = commented(&["one two"], (0, 3), (0, 3));
    assert_eq!(kept(&doc, (0, 0), (0, 7)), None);
}

#[test]
fn a_comment_that_changed_since_is_another_one() {
    let doc = commented(&["one two"], (0, 0), (0, 3));
    let html = kept(&doc, (0, 0), (0, 7)).expect("it is copied");
    for change in [
        |def: &mut CommentDef| def.author.push('h'),
        |def: &mut CommentDef| def.date.clear(),
        |def: &mut CommentDef| def.paragraphs.push("And why?".into()),
    ] {
        let mut other = doc.clone();
        change(other.comment_defs.get_mut(&1).expect("the comment"));
        assert_eq!(read(&other, &html, true), []);
    }
}

/// The marks a file has between two paragraphs go with the comment as well.
#[test]
fn no_mark_is_left_where_the_comment_was() {
    let mut doc = commented(&["", "text", "more"], (0, 0), (0, 0));
    let mark = |xml: &str| BodyFragment::Verbatim {
        xml: xml.as_bytes().to_vec(),
    };
    let Some(Block::Paragraph(first)) = doc.blocks.get_mut(0) else {
        panic!("a paragraph");
    };
    let around = first.body_xml.get_or_insert_default();
    around.before = vec![
        mark(r#"<w:commentRangeStart w:id="1"/>"#),
        mark(r#"<w:commentRangeStart w:id="12"/>"#),
        mark(r#"<w:bookmarkStart w:id="1" w:name="here"/>"#),
    ];
    around.after = vec![mark(r#"<w:commentRangeEnd w:id="1"/>"#)];
    first.add_marker(SourceMarker {
        comment: Some(CommentAnchor {
            kind: CommentAnchorKind::Reference,
            id: 1,
        }),
        ..SourceMarker::verbatim(0, b"<w:r><w:commentReference w:id=\"1\"/></w:r>".to_vec())
    });
    let (start, end) = (at(1, 0), at(1, 4));
    doc.move_thread(&[1], &CommentRange { id: 1, start, end });
    doc.drop_marks_of(&HashSet::from([1]));
    let p = doc.blocks[0].as_paragraph().expect("a paragraph");
    let mut markers = p.source_markup.iter().flat_map(|m| &m.markers);
    assert_eq!(markers.next(), None);
    let left = p.body_xml.as_ref().expect("the other marks");
    assert_eq!((left.before.len(), left.after.len()), (2, 0));
    let range = &doc.comment_ranges[0];
    assert_eq!((&range.start, &range.end), (&at(1, 0), &at(1, 4)));
}

/// A thousand answers in a ring, as a damaged file can have them.
#[test]
fn answers_that_go_in_a_circle_end() {
    let mut doc = commented(&["one two"], (0, 0), (0, 3));
    for id in 2..200 {
        let def = CommentDef {
            parent_id: Some(if id == 199 { 2 } else { id + 1 }),
            ..CommentDef::default()
        };
        doc.comment_defs.insert(id, def);
    }
    let threads = Threads::of(&doc);
    assert_eq!(threads.from(1), [1]);
    assert_eq!(threads.from(2).len(), 198);
}

/// Issue #1401 — a mark can stand in front of a table, of a row, of a cell and
/// of a line in it. It goes from there, and whatever has it in its own bytes
/// is written anew; what has none stays as it was read.
#[test]
fn a_mark_goes_from_every_place_it_can_stand_at() {
    let mark = |id: u32| BodyFragment::Verbatim {
        xml: format!("<w:commentRangeEnd w:id=\"{id}\"/>").into_bytes(),
    };
    let table = |place: usize, id: u32| {
        let at = |n: usize| {
            let (before, after) = (vec![mark(id)], vec![mark(9), mark(id)]);
            let around = BodyPassthrough {
                before,
                after,
                ..Default::default()
            };
            (n == place).then(|| Box::new(around))
        };
        let line = Paragraph {
            text: "text".into(),
            source_xml: Some(b"<w:p/>".to_vec()),
            body_xml: at(0),
            ..Paragraph::default()
        };
        let cell = TableCell {
            blocks: vec![Block::Paragraph(line)],
            source_markup: Some(Box::new(crate::CellSourceMarkup {
                body_xml: at(1),
                ..Default::default()
            })),
            ..TableCell::default()
        };
        let row = TableRow {
            cells: vec![cell],
            source_markup: Some(Box::new(crate::RowSourceMarkup {
                body_xml: at(2),
                ..Default::default()
            })),
            ..TableRow::default()
        };
        Block::Table(crate::Table {
            grid: vec![2000],
            rows: vec![row].into(),
            body_xml: at(3),
            source_xml: Some(b"<w:tbl/>".to_vec()),
            ..crate::Table::default()
        })
    };
    let count = |block: &Block, id: u32| {
        let there = format!("{block:?}");
        there.matches(&format!("{:?}", mark(id))).count()
    };
    /* Whether the table and the line in it are written anew. */
    let anew = |block: &Block| {
        let Block::Table(t) = block else {
            panic!("a table");
        };
        let line = t.rows[0].cells[0].blocks[0].as_paragraph().expect("a line");
        assert_eq!(
            (t.dirty, line.dirty),
            (t.source_xml.is_none(), line.source_xml.is_none())
        );
        (t.dirty, line.dirty)
    };
    for place in 0..4 {
        let mut doc = DocumentTree::from_blocks([table(place, 1), table(place, 2)]);
        doc.drop_marks_of(&HashSet::from([1]));
        let (moved, other) = (&doc.blocks[0], &doc.blocks[1]);
        assert_eq!((count(moved, 1), count(moved, 9)), (0, 1), "{place}");
        assert_eq!(anew(moved), (place < 3, false), "{place}");
        assert_eq!((count(other, 2), count(other, 9)), (2, 1), "{place}");
        assert_eq!(anew(other), (false, false), "{place}");

        let mut blocks = [table(place, 1)];
        name_no_comments(&mut blocks);
        assert_eq!((count(&blocks[0], 1), count(&blocks[0], 9)), (0, 0));
        assert_eq!(anew(&blocks[0]), (place < 3, false), "{place}");
    }
}
