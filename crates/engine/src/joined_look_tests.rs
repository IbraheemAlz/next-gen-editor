//! Issue #1110 — the look of the one paragraph several lines will be.

use crate::*;

const BY: &str = "A";
const WHEN: &str = "2026-12-24T09:00:00Z";
const STAMP: ReviewStamp<'static> = ReviewStamp {
    author: BY,
    date: WHEN,
};

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// Lines that are told apart by their alignment.
fn lines(of: &[(&str, Alignment)]) -> DocumentTree {
    let mut doc = DocumentTree::from_paragraphs(of.iter().map(|(text, _)| (*text).to_owned()));
    for (k, (_, align)) in of.iter().enumerate() {
        doc = doc.set_alignment(at(k as u32, 0), at(k as u32, 0), *align);
    }
    doc
}

fn struck(doc: &DocumentTree, from: LogicalPos, to: LogicalPos) -> DocumentTree {
    let gone = doc.try_tracked_delete_range(from, to, BY, WHEN);
    gone.expect("a range between two paragraphs").doc
}

fn typed(doc: &DocumentTree, pos: LogicalPos, text: &str) -> DocumentTree {
    doc.ready_for_insertion(&pos, STAMP)
        .tracked_insert_text(pos, text, BY.into(), WHEN.into())
}

fn seen(doc: &DocumentTree) -> Vec<(String, Option<Alignment>)> {
    let shown = |b: &Block| {
        let p = b.as_paragraph().expect("lines only");
        (p.text.clone(), p.props.alignment)
    };
    doc.blocks.iter().map(shown).collect()
}

fn accepted(doc: &DocumentTree) -> Vec<(String, Option<Alignment>)> {
    seen(&doc.resolve_all_revisions(true))
}

use Alignment::{Center, End, Justify};

#[test]
fn text_over_whole_lines_is_set_like_the_last_one() {
    let doc = lines(&[("Title", Center), ("some text", End), ("the end", Justify)]);
    let new = typed(&struck(&doc, at(0, 0), at(2, 7)), at(0, 0), "New");
    assert_eq!(accepted(&new), [("New".to_owned(), Some(Justify))]);
    assert_eq!(seen(&new.resolve_all_revisions(false)), seen(&doc));
    assert!(!new.resolve_all_revisions(false).has_revisions());
    /* The next letter finds its line set. */
    let more = typed(&new, at(0, 3), "er");
    assert_eq!(accepted(&more), [("Newer".to_owned(), Some(Justify))]);
    /* Text that stays in front keeps its line. */
    let doc = struck(&doc, at(0, 2), at(1, 5));
    assert_eq!(
        accepted(&typed(&doc, at(0, 2), "x"))[0],
        ("Tixtext".to_owned(), Some(Center))
    );
}

/// Lines pasted into a joined paragraph look like it. How the line it begins
/// with was set before is nothing about the one the last of them ends in.
#[test]
fn pasted_lines_take_no_record_of_another_line_along() {
    let doc = lines(&[("Title", Center), ("some text", End)]);
    let justified = |d: &DocumentTree, s, e| d.try_set_alignment(s, e, Justify);
    let set = doc.paragraph_command(at(0, 0), at(0, 0), Some(STAMP), justified);
    let joined = struck(&set.expect("justified"), at(0, 5), at(1, 0));
    let bare = struck(&joined, at(1, 0), at(1, 9));
    let (pasted, _) = bare.paste_lines(at(1, 0), "one\ntwo", None, Some(STAMP));
    let two = |text: &str, align| (text.to_owned(), Some(align));
    let page = [two("Titleone", Justify), two("two", Justify)];
    assert_eq!(accepted(&pasted), page);
    let last = pasted.nth_paragraph(2).expect("two");
    let was = last.props_change().expect("on the record");
    assert_eq!(was.props.alignment, Some(End));
    /* The Enter between the lines goes again: nothing hides it now. */
    let one = struck(&pasted, at(1, 0), at(2, 0));
    assert_eq!(seen(&one.resolve_all_revisions(false)), seen(&doc));
}

#[test]
fn a_line_typed_over_and_joined_afterwards_keeps_its_look() {
    let doc = lines(&[("Title", Center), ("text", End)]);
    let new = typed(&struck(&doc, at(0, 0), at(0, 5)), at(0, 0), "New");
    let joined = struck(&new, at(0, 8), at(1, 0));
    assert_eq!(accepted(&joined), [("Newtext".to_owned(), Some(Center))]);
    /* What was the end of the title is all that is left of it: it is one
    paragraph with the title since the mark went, and stays set like it. */
    let left = struck(&joined, at(0, 0), at(1, 1));
    assert_eq!(accepted(&left), [("ext".to_owned(), Some(Center))]);
    assert_eq!(seen(&left.resolve_all_revisions(false)), seen(&doc));
}

#[test]
fn both_halves_of_an_enter_look_like_the_paragraph_it_parts() {
    let doc = lines(&[("Annual report", Center), ("Some text here", End)]);
    let gone = struck(&doc, at(0, 6), at(1, 5));
    let parted = gone.tracked_split_paragraph(at(0, 6), BY, WHEN);
    assert_eq!(
        accepted(&parted),
        [
            ("Annual".to_owned(), Some(Center)),
            ("text here".to_owned(), Some(Center))
        ]
    );
    assert_eq!(seen(&parted.resolve_all_revisions(false)), seen(&doc));
    /* A plain one records nothing but itself. */
    let plain = doc.tracked_split_paragraph(at(0, 6), BY, WHEN);
    assert_eq!(plain.revision_entries().len(), 1);
}

#[test]
fn nothing_struck_nothing_joined() {
    let doc = lines(&[("one", Center), ("two", End)]);
    assert!(doc.paragraph_when_accepted(&at(0, 1)).is_none());
    assert_eq!(seen(&doc.ready_for_insertion(&at(0, 0), STAMP)), seen(&doc));
    let gone = struck(&doc, at(0, 1), at(1, 1));
    let (whole, place) = gone.paragraph_when_accepted(&at(1, 2)).expect("struck");
    assert_eq!((whole.text.as_str(), place), ("owo", 2));
}

#[test]
fn typed_text_goes_on_what_stays_beside_it() {
    let bold = SpanStyle {
        bold: Some(true),
        ..Default::default()
    };
    let doc = lines(&[("Bold and plain", Center), ("", End), ("the end", End)]);
    let doc = doc.apply_style(at(0, 0), at(0, 5), bold);
    let looks = |doc: &DocumentTree, at| {
        let look = doc.typing_style_when_accepted(&at)?;
        Some(look.bold == Some(true))
    };
    assert_eq!(looks(&doc, at(0, 5)), None, "as it looks here");
    /* The empty line is the end of the bold one. */
    let joined = struck(&doc, at(0, 4), at(1, 0));
    assert_eq!(looks(&joined, at(0, 4)), None);
    assert_eq!(looks(&joined, at(1, 0)), Some(true));
    /* In front of what is left of a line there is nothing bold any more. */
    let left = struck(&doc, at(0, 0), at(0, 5));
    assert_eq!(looks(&left, at(0, 5)), Some(false));
    /* Behind a struck mark the line in front goes on. */
    let next = struck(&joined, at(1, 0), at(2, 0));
    assert_eq!(looks(&next, at(2, 0)), Some(true));
}
