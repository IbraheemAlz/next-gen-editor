//! Issue #1180 — the text of a comment.

use crate::{BlockPath, DocumentTree, LogicalPos, comment_paragraphs};

fn at(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

/// "hello world" with a comment on "hello" and a reply to it.
fn thread() -> (DocumentTree, u32, u32) {
    let doc = DocumentTree::from_text("hello world");
    let (doc, id) = doc.insert_comment(at(0), at(5), "one".into(), "A".into(), "2026".into());
    let (doc, reply) = doc
        .reply_to_comment(id, "two".into(), "B".into(), "2027".into())
        .expect("the comment is there");
    (doc, id, reply)
}

#[test]
fn a_line_of_a_comment_is_a_paragraph_and_a_soft_break_is_none() {
    assert_eq!(comment_paragraphs("a"), ["a"]);
    assert_eq!(comment_paragraphs(""), [""]);
    assert_eq!(comment_paragraphs("a\nb"), ["a", "b"]);
    assert_eq!(comment_paragraphs("a\r\nb\rc\n"), ["a", "b", "c", ""]);
    /* A comment has no pages and no columns. */
    assert_eq!(
        comment_paragraphs("a\u{C}b\u{E}c\u{2029}d"),
        ["a", "b", "c", "d"]
    );
    assert_eq!(comment_paragraphs("a\u{2028}b\tc"), ["a\u{2028}b\tc"]);
}

#[test]
fn new_comments_and_replies_have_a_paragraph_per_line() {
    let doc = DocumentTree::from_text("hello world");
    let (doc, id) = doc.insert_comment(at(0), at(5), "a\nb".into(), "A".into(), String::new());
    let (doc, reply) = doc
        .reply_to_comment(id, "c\r\nd".into(), "B".into(), String::new())
        .unwrap();
    assert_eq!(doc.comment_defs[&id].paragraphs, ["a", "b"]);
    assert_eq!(doc.comment_defs[&reply].paragraphs, ["c", "d"]);
    assert_eq!(doc.comment_defs[&reply].text(), "c\nd");
}

#[test]
fn an_edit_changes_the_text_and_nothing_else() {
    let (doc, id, reply) = thread();
    let doc = doc.set_comment_resolved(id, true);
    let edited = doc.edit_comment(id, "first\nsecond").expect("another text");
    let (was, now) = (&doc.comment_defs[&id], &edited.comment_defs[&id]);
    assert_eq!(now.paragraphs, ["first", "second"]);
    assert_eq!((&now.author, &now.date), (&was.author, &was.date));
    assert_eq!((now.resolved, now.parent_id), (true, None));
    assert_eq!(edited.comment_defs[&reply].paragraphs, ["two"]);
    assert!(now.edited && !edited.comment_defs[&reply].edited);
    let ranges = |d: &DocumentTree| {
        let row = |r: &crate::CommentRange| (r.id, r.start.clone(), r.end.clone());
        d.comment_ranges.iter().map(row).collect::<Vec<_>>()
    };
    assert_eq!(ranges(&edited), ranges(&doc));

    let edited = edited
        .edit_comment(reply, "")
        .expect("an empty text is one");
    assert_eq!(edited.comment_defs[&reply].paragraphs, [""]);
    assert_eq!(edited.comment_defs[&reply].parent_id, Some(id));
}

#[test]
fn an_unknown_comment_and_the_same_text_change_nothing() {
    let (doc, id, _) = thread();
    assert!(doc.edit_comment(99, "x").is_none());
    assert!(doc.edit_comment(id, "one").is_none());
    assert!(doc.delete_comment(id).edit_comment(id, "x").is_none());
}
