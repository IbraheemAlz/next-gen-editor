//! Issue #787 — Undo / Redo while a text box is open keep editing THAT box.
//!
//! A step leads to its own place (issue #1354: one of the body leaves the box,
//! `undo_place_tests.rs`), so the open box has to be found again only where a
//! step has none: a command given before anybody had clicked, or a session from
//! before the places were kept ([`forget_places`]). A review decision and a
//! field update go the same way.
//!
//! The open story is addressed by its anchor, a raw body position, and the
//! undo stack is shared with the body: an Undo that reaches a body edit made
//! before the box was entered moves the anchor. The old address then named
//! the next paragraph's box, and the next keystroke landed there, or it
//! named none, and the story closed under the user. The guard now follows
//! the box through the step (`engine::text_box_after_history_step`).
//!
//! Every test drives real `Command`s through `Engine::apply`, a click into
//! the laid-out box among them. The real-UI twin is
//! `ts/e2e/text-box-undo.spec.ts`.

use super::story_tab_tests::{apply, engine_with};
use super::*;

fn para(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

fn at(block: u32, offset: u32) -> EnginePos {
    EnginePos::new(EngineBlockPath::top(block), offset)
}

pub(super) fn with_box(doc: &DocumentTree, pos: EnginePos, says: &str) -> DocumentTree {
    let (doc, host, byte) = doc.insert_text_box_at(pos, 914_400, 685_800);
    doc.with_updated_text_box(&host, byte, vec![para(says)])
}

/// A paragraph taller than the box in front of it, so the next one's box
/// does not cover that.
pub(super) fn long_host() -> String {
    "first host ".repeat(60)
}

/// `alpha`, `beta`, and two paragraphs with a box at their start.
fn two_boxes() -> Engine {
    let texts = ["alpha", "beta", &long_host(), "second host"];
    let doc = DocumentTree::from_blocks(texts.map(para));
    let doc = with_box(&doc, at(2, 0), "one");
    engine_with(with_box(&doc, at(3, 0), "two"))
}

/// What every text box says, in document order.
fn boxes(e: &Engine) -> Vec<String> {
    let doc = e.undo.current();
    let says = |(host, byte): (EngineBlockPath, u32)| {
        let story = doc.text_box_at(&host, byte).expect("listed");
        let texts = story.body.iter().filter_map(engine::Block::as_paragraph);
        texts.map(|p| p.text.as_str()).collect::<String>()
    };
    doc.text_box_addresses().into_iter().map(says).collect()
}

/// A point inside box `nth`, and its page.
pub(super) fn point_in_box(e: &Engine, nth: usize) -> (u32, BridgePoint) {
    let (host, byte) = e.undo.current().text_box_addresses()[nth].clone();
    let page = e.text_box_page(&host, byte).expect("the box is laid out");
    let snap = e.layout_snapshot.borrow();
    let snap = snap.as_ref().expect("a layout");
    let paths = &snap.page_paths[page as usize];
    let is_it =
        |f: &&layout::FloatBox| f.at == byte && float_host_path(paths, f).as_ref() == Some(&host);
    let f = snap.pages[page as usize].floats.iter().find(is_it);
    let f = f.expect("the box");
    let centre = BridgePoint {
        x: f.origin.x + f.size.width / 2.0,
        y: f.origin.y + f.size.height / 2.0,
    };
    (page, centre)
}

/// Click into box `nth`, then Home.
fn click_box(e: &mut Engine, nth: usize) {
    let (page, at) = point_in_box(e, nth);
    let entered = apply(e, Command::PlaceCaretAtPoint { page, at });
    assert!(story(&entered).is_some(), "{entered:?}");
    put_caret(e, 0, 0);
}

fn put_caret(e: &mut Engine, block: u32, offset: u32) {
    e.selection = Some(SelectionState {
        anchor: bpos_top(block, offset),
        caret: bpos_top(block, offset),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
}

/// The open text box as `SelectionChanged` reports it: rid and page.
fn story(evt: &Event) -> Option<(String, u32)> {
    let Event::SelectionChanged { editing_story, .. } = evt else {
        panic!("expected SelectionChanged, got {evt:?}");
    };
    editing_story.as_ref().map(|s| {
        assert_eq!(s.area, bridge::HeaderFooterArea::TextBox);
        (s.rid.clone(), s.page)
    })
}

fn at_box(rid: &str, page: u32) -> Option<(String, u32)> {
    Some((rid.into(), page))
}

/// The steps so far have no place of their own.
fn forget_places(e: &mut Engine) {
    e.undo_carets.clear();
}

fn type_text(e: &mut Engine, text: &str) {
    let text = text.into();
    let typed = apply(e, Command::InsertText { at: None, text });
    assert!(!matches!(typed, Event::Error { .. }), "{typed:?}");
}

/// The issue's reproduction: `beta` is merged into `alpha`, the first box is
/// entered and typed in; the second Undo brings the paragraph back in front
/// of the box's own.
#[test]
fn undo_of_a_merge_in_front_keeps_the_box_open() {
    let mut e = two_boxes();
    put_caret(&mut e, 1, 0);
    let backspace = Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    };
    apply(&mut e, backspace);
    assert_eq!(e.undo.current().block_count(), 3);
    click_box(&mut e, 0);
    type_text(&mut e, "X");
    assert_eq!(boxes(&e), ["Xone", "two"]);

    let typing_undone = apply(&mut e, Command::Undo);
    assert_eq!(story(&typing_undone), at_box("1@0", 0));
    forget_places(&mut e);
    let merge_undone = apply(&mut e, Command::Undo);
    assert_eq!(e.undo.current().block_count(), 4);
    assert_eq!(story(&merge_undone), at_box("2@0", 0));
    type_text(&mut e, "Y");
    assert_eq!(boxes(&e), ["Yone", "two"]);

    /* Forth again: the merge's Redo moves the box back. */
    apply(&mut e, Command::Undo);
    apply(&mut e, Command::Redo);
    assert_eq!(boxes(&e), ["Yone", "two"]);
    let mut e = two_boxes();
    put_caret(&mut e, 0, 5);
    let delete = Command::DeleteAtCaret {
        forward: true,
        by_word: false,
    };
    apply(&mut e, delete);
    apply(&mut e, Command::Undo);
    click_box(&mut e, 0);
    forget_places(&mut e);
    let merged_again = apply(&mut e, Command::Redo);
    assert_eq!(story(&merged_again), at_box("1@0", 0));
    type_text(&mut e, "Z");
    assert_eq!(boxes(&e), ["Zone", "two"]);
}

/// The other way round: the paragraph an Undo takes away in front used to
/// leave the address on the NEXT paragraph's box.
#[test]
fn undo_of_a_split_in_front_does_not_open_the_next_box() {
    let mut e = two_boxes();
    put_caret(&mut e, 0, 2);
    apply(&mut e, Command::SplitParagraph { at: None });
    click_box(&mut e, 0);
    forget_places(&mut e);
    let undone = apply(&mut e, Command::Undo);
    assert_eq!(e.undo.current().block_count(), 4);
    assert_eq!(story(&undone), at_box("2@0", 0));
    type_text(&mut e, "X");
    assert_eq!(boxes(&e), ["Xone", "two"]);
}

/// Text typed in front of the anchor, in its own paragraph.
#[test]
fn undo_of_typing_in_front_of_the_anchor_keeps_the_box_open() {
    let mut e = two_boxes();
    put_caret(&mut e, 2, 0);
    type_text(&mut e, "abc");
    click_box(&mut e, 0);
    forget_places(&mut e);
    let undone = apply(&mut e, Command::Undo);
    assert_eq!(story(&undone), at_box("2@0", 0));
    type_text(&mut e, "X");
    let host = e.undo.current().paragraph_text(2).expect("the host");
    assert_eq!(host, format!("\u{FFFC}{}", long_host()));
    assert_eq!(boxes(&e), ["Xone", "two"]);
}

/// The step that brought the open box: the caret goes back to the body, not
/// into the box of the paragraph behind it.
#[test]
fn undo_of_the_open_box_itself_returns_to_the_body() {
    let mut e = two_boxes();
    let insert = Command::InsertTextBox {
        at: Some(bpos_top(2, 0)),
        width_emu: 914_400,
        height_emu: 685_800,
    };
    assert_eq!(story(&apply(&mut e, insert)), at_box("2@0", 0));
    let undone = apply(&mut e, Command::Undo);
    assert_eq!(story(&undone), None);
    type_text(&mut e, "X");
    assert_eq!(boxes(&e), ["one", "two"]);
    /* A box that came in front of the open one goes without it. */
    let insert = Command::InsertTextBox {
        at: Some(bpos_top(2, 0)),
        width_emu: 914_400,
        height_emu: 685_800,
    };
    apply(&mut e, insert);
    apply(&mut e, Command::ExitHeaderFooter);
    click_box(&mut e, 1);
    forget_places(&mut e);
    let undone = apply(&mut e, Command::Undo);
    assert!(story(&undone).is_some(), "{undone:?}");
    type_text(&mut e, "Y");
    assert_eq!(boxes(&e), ["Yone", "two"]);
}

/// The page the story reports is the one the box is on after the step.
#[test]
fn the_story_reports_the_page_the_box_went_to() {
    let mut e = two_boxes();
    apply(
        &mut e,
        Command::InsertPageBreak {
            at: Some(bpos_top(1, 4)),
        },
    );
    let (page, _) = point_in_box(&e, 0);
    assert_eq!(page, 1);
    click_box(&mut e, 0);
    forget_places(&mut e);
    let undone = apply(&mut e, Command::Undo);
    assert_eq!(story(&undone).map(|(_, page)| page), Some(0));
    type_text(&mut e, "X");
    assert_eq!(boxes(&e), ["Xone", "two"]);
}

/// A box nested in the open one's story moves with an edit of that story.
#[test]
fn undo_in_the_outer_story_keeps_the_nested_box_open() {
    let mut e = two_boxes();
    let outer = (EngineBlockPath::top(2), 0);
    let nest = |story: &DocumentTree| with_box(story, at(0, 0), "nested");
    let hops = std::slice::from_ref(&outer);
    let doc = e.undo.current().with_text_box_story_edit(hops, nest);
    e.undo = UndoStack::new(doc.expect("the outer box"), 100);
    let nested_text = |e: &Engine| {
        let story = e.undo.current().text_box_story_tree(hops).expect("outer");
        let (host, byte) = story.text_box_addresses()[0].clone();
        let nested = story.text_box_at(&host, byte).expect("nested");
        nested.body[0].as_paragraph().expect("p").text.clone()
    };
    let story = e.box_story((outer.0.clone(), 0, None), 0);
    e.enter_box(story);
    put_caret(&mut e, 0, 0);
    type_text(&mut e, "ab");
    let nested = (EngineBlockPath::top(0), 2);
    let story = e.box_story((outer.0.clone(), 0, Some(nested)), 0);
    e.enter_box(story);
    forget_places(&mut e);
    apply(&mut e, Command::Undo);
    type_text(&mut e, "X");
    assert_eq!(nested_text(&e), "Xnested");
}
