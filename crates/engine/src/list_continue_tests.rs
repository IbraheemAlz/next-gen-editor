//! Issue #1461 — "Continue numbering" behind a list that counts in other
//! signs: a list in `١.` `٢.` `٣.`, a paragraph, and a new list in `1.`

use crate::numbering::{ListSynthesisKind, NumFmt};
use crate::{
    ARABIC_DIGITS, BlockPath, DocumentTree, ListFormat, ListMarker, ListReach, LogicalPos,
};

fn top(at: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(at), 0)
}

fn numbered(doc: &DocumentTree, from: u32, to: u32) -> DocumentTree {
    doc.toggle_list_on_range(top(from), top(to), ListSynthesisKind::Number)
}

/// The list of paragraph `at` counts in `format`.
fn counting_in(doc: &DocumentTree, at: u32, format: NumFmt) -> DocumentTree {
    let marker = ListFormat::Marker(ListMarker::Number {
        format,
        before: String::new(),
        after: ".".into(),
    });
    doc.try_set_list_format(&[BlockPath::top(at)], &marker, ListReach::List)
        .expect("another format")
}

fn markers(doc: &DocumentTree) -> Vec<&str> {
    let blocks = doc.blocks.iter();
    let of = |b| crate::Block::as_paragraph(b).and_then(|p| p.resolved_marker.as_deref());
    blocks.map(|b| of(b).unwrap_or("")).collect()
}

fn arabic() -> NumFmt {
    NumFmt::Custom(ARABIC_DIGITS.into())
}

#[test]
fn a_new_list_goes_on_with_the_arabic_digits_before_it() {
    let texts = ["one", "two", "three", "a paragraph", "four", "five"];
    let doc = DocumentTree::from_paragraphs(texts.map(str::to_owned));
    let doc = counting_in(&numbered(&doc, 0, 2), 0, arabic());
    let doc = numbered(&doc, 4, 5);
    assert_eq!(markers(&doc), ["١.", "٢.", "٣.", "", "1.", "2."]);
    let on = doc.continue_numbering_at(&BlockPath::top(4));
    let on = on.expect("the list before it");
    assert_eq!(markers(&on), ["١.", "٢.", "٣.", "", "٤.", "٥."]);
    assert!(on.continue_numbering_at(&BlockPath::top(4)).is_none());
}

/// A list of the same signs further up comes first; bullets are no numbers.
#[test]
fn a_list_of_the_same_signs_comes_first() {
    let texts = ["1", "-", "a", "-", "bullet", "-", "2"];
    let doc = DocumentTree::from_paragraphs(texts.map(str::to_owned));
    let doc = counting_in(&numbered(&doc, 2, 2), 2, arabic());
    let doc = numbered(&numbered(&doc, 0, 0), 6, 6);
    let doc = doc.toggle_list_on_range(top(4), top(4), ListSynthesisKind::Bullet);
    let on = doc.continue_numbering_at(&BlockPath::top(6)).expect("it");
    assert_eq!(markers(&on)[6], "2.");
    assert_eq!(markers(&on)[2], "١.");
    assert!(on.continue_numbering_at(&BlockPath::top(4)).is_none());
}
