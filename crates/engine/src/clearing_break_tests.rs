//! Issue #1077 — the "Text Wrapping" break in the model: one line break of
//! the text, and what it clears goes where it goes.

use super::*;
use crate::BlockPath;

fn doc(text: &str) -> DocumentTree {
    DocumentTree::from_text(text)
}

fn at(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

fn first(tree: &DocumentTree) -> &Paragraph {
    tree.paragraph_at_path(&BlockPath::top(0)).expect("text")
}

/// `one`, the break at byte 3, `two`.
fn broken() -> DocumentTree {
    doc("one\u{2028}two").with_text_wrapping_break(&at(3))
}

#[test]
fn a_line_break_becomes_one_that_clears() {
    assert_eq!(first(&broken()).clearing_breaks(), [(3, BreakClear::All)]);
    assert_eq!(first(&broken()).text, "one\u{2028}two");
    for nowhere in [0, 1, 4, 6, 9, 400] {
        let same = doc("one\u{2028}two").with_text_wrapping_break(&at(nowhere));
        assert!(first(&same).source_markup.is_none(), "{nowhere}");
    }
}

/// What a file says: the three sides, and what is no clearing break.
#[test]
fn the_element_says_what_it_clears() {
    let said = |xml: &str| BreakClear::said_by(xml.as_bytes());
    let clear = |v: &str| said(&format!(r#"<w:br w:type="textWrapping" w:clear="{v}"/>"#));
    assert_eq!(clear("all"), Some(BreakClear::All));
    assert_eq!(clear("left"), Some(BreakClear::Leading));
    assert_eq!(clear("right"), Some(BreakClear::Trailing));
    for other in ["none", "", "ALL", "both"] {
        assert_eq!(clear(other), None, "{other:?}");
    }
    assert_eq!(said(r#"<w:br w:clear="all"/>"#), Some(BreakClear::All));
    assert_eq!(said("<w:br/>"), None);
    assert_eq!(BreakClear::said_by(b"<w:br w:clear=\"\xff\"/>"), None);
}

#[test]
fn it_moves_and_goes_with_its_character() {
    let clears = |tree: &DocumentTree| first(tree).clearing_breaks();
    let moved = broken().insert_text(at(0), "and ");
    assert_eq!(clears(&moved), [(7, BreakClear::All)]);
    /* Shift+Enter in front of it, and behind it, makes an ordinary one. */
    for (beside, then) in [(3, 6), (6, 3)] {
        let two = broken().insert_text(at(beside), "\u{2028}");
        assert_eq!(clears(&two), [(then, BreakClear::All)], "{beside}");
    }
    let gone = broken().delete_range(at(3), at(6));
    assert_eq!(first(&gone).text, "onetwo");
    assert!(clears(&gone).is_empty());
    let again = gone.insert_text(at(3), "\u{2028}");
    assert!(clears(&again).is_empty(), "a new one is ordinary");
}

/// Enter in front of it takes it to the second paragraph.
#[test]
fn it_goes_to_the_paragraph_its_character_goes_to() {
    let split = broken().split_paragraph(at(1));
    let second = split.paragraph_at_path(&BlockPath::top(1)).expect("ne two");
    assert_eq!(second.text, "ne\u{2028}two");
    assert_eq!(second.clearing_breaks(), [(2, BreakClear::All)]);
    assert!(first(&split).clearing_breaks().is_empty());
}
