//! Issue #987 - a floating object (a picture, a text box, a watermark) is one
//! character of the paragraph it is anchored in, and nothing shows at that
//! place. The arrows, Backspace and Delete step over it: the letter goes and
//! the object stays, at a line's start as anywhere. It goes when it is
//! selected itself, or with its paragraph; a picture IN the line of text is a
//! letter like any other.

use super::picture_command_tests::{apply, undo_depth, with_object, with_picture};
use super::*;
use bridge::HeaderFooterArea;
use engine::{InlineKind, InlineObject};

pub(super) const OBJECT: &str = "\u{FFFC}";

/// "Before", "Head" with `object` in front of it, "After".
pub(super) fn page(object: &InlineObject) -> DocumentTree {
    let text = ["Before".to_string(), "Head".into(), "After".into()];
    let doc = with_picture(
        &DocumentTree::from_paragraphs(text),
        EngineBlockPath::top(1),
    );
    with_object(&doc, 1, |io| {
        *io = InlineObject {
            at: io.at,
            ..object.clone()
        };
    })
}

fn inline_picture() -> InlineObject {
    let doc = with_picture(&DocumentTree::from_text("x"), EngineBlockPath::top(0));
    doc.blocks[0].as_paragraph().expect("text").inline_objects[0].clone()
}

/// The first floating object of the document or of its headers.
fn floating_one(e: &Engine) -> InlineObject {
    let doc = e.undo.current();
    doc.blocks
        .iter()
        .chain(doc.headers.values().flat_map(|h| h.iter()))
        .filter_map(engine::Block::as_paragraph)
        .flat_map(|p| p.inline_objects.iter())
        .find(|o| o.is_floating())
        .expect("a floating object")
        .clone()
}

pub(super) fn floating_objects() -> Vec<(&'static str, InlineObject)> {
    let mut picture = inline_picture();
    picture.anchor = Some(Box::default());
    let made = |cmd: Command| {
        let mut e = tests::test_engine_with_doc(DocumentTree::from_text("x"));
        apply(&mut e, cmd);
        floating_one(&e)
    };
    let text_box = made(Command::InsertTextBox {
        at: Some(bpos_top(0, 0)),
        width_emu: 1_828_800,
        height_emu: 914_400,
    });
    assert!(matches!(text_box.kind, InlineKind::TextBox { .. }));
    let watermark = made(Command::SetWatermark {
        watermark: Some(bridge::BridgeWatermark {
            text: "DRAFT".into(),
            font: None,
            color: bridge::Color {
                r: 0xC0,
                g: 0xC0,
                b: 0xC0,
                a: 255,
            },
            semitransparent: true,
            diagonal: true,
        }),
    });
    assert!(matches!(watermark.kind, InlineKind::Watermark(_)));
    vec![
        ("picture", picture),
        ("text box", text_box),
        ("watermark", watermark),
    ]
}

/// `doc` as the body and as an open header.
pub(super) fn places(doc: &DocumentTree) -> Vec<(&'static str, Engine)> {
    let body = tests::test_engine_with_doc(doc.clone());
    let mut header = tests::test_engine_with_doc(DocumentTree::from_text("body"));
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    };
    apply(&mut header, enter);
    header.story_mutate_changed(|_| Some(doc.clone()), bpos_top(0, 0), true);
    vec![("body", body), ("header", header)]
}

/// Every place with every floating object.
fn each(check: impl Fn(&str, Engine)) {
    for (what, object) in floating_objects() {
        for (place, e) in places(&page(&object)) {
            check(&format!("{what} in the {place}"), e);
        }
    }
}

pub(super) fn put(e: &mut Engine, block: u32, offset: u32) {
    let at = bpos_top(block, offset);
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    apply(e, Command::SetSelection { range, caret: at });
}

pub(super) fn go(e: &mut Engine, direction: MoveDirection, extend: bool) {
    apply(e, Command::MoveCaret { direction, extend });
}

pub(super) fn press(e: &mut Engine, forward: bool, by_word: bool) {
    apply(e, Command::DeleteAtCaret { forward, by_word });
}

/// The paragraphs of the story being edited, an object as `*`.
pub(super) fn text(e: &Engine) -> Vec<String> {
    e.with_selection_doc(|d| {
        d.blocks
            .iter()
            .filter_map(engine::Block::as_paragraph)
            .map(|p| {
                let places = p.text.matches(OBJECT).count();
                assert_eq!(places, p.inline_objects.len(), "{p:?}");
                p.text.replace(OBJECT, "*")
            })
            .collect()
    })
}

/// The selection, as offsets of the paragraph both ends are in.
fn selected(e: &Engine) -> (u32, u32) {
    let s = e.selection.clone().expect("a selection");
    assert_eq!(s.anchor.path, s.caret.path);
    (s.anchor.offset, s.caret.offset)
}

pub(super) fn content(e: &Engine) -> Vec<u8> {
    engine::snapshot::encode(e.undo.current()).expect("plain data encodes")
}

/// Do `keys`, look at the text, and take it back with one Undo.
#[track_caller]
pub(super) fn one_step(e: &mut Engine, what: &str, want: &[&str], keys: impl FnOnce(&mut Engine)) {
    let doc = content(e);
    keys(e);
    assert_eq!(text(e), want, "{what}");
    apply(e, Command::Undo);
    assert_eq!(content(e), doc, "{what}: undone in one step");
}

#[test]
fn delete_at_the_lines_start_takes_the_letter() {
    each(|what, mut e| {
        /* Home, and a click that lands behind the object's character. */
        for offset in [0, 3] {
            one_step(&mut e, what, &["Before", "*ead", "After"], |e| {
                put(e, 1, offset);
                press(e, true, false);
            });
            one_step(&mut e, what, &["Before", "*", "After"], |e| {
                put(e, 1, offset);
                press(e, true, true);
            });
        }
    });
}

#[test]
fn backspace_at_the_lines_start_joins_the_paragraphs() {
    each(|what, mut e| {
        /* The way there: from behind the H one step back. */
        put(&mut e, 1, 4);
        go(&mut e, MoveDirection::Left, false);
        let left = selected(&e);
        put(&mut e, 1, 4);
        go(&mut e, MoveDirection::LineHome, false);
        assert_eq!(selected(&e), left, "{what}: Home and Left are one place");
        for offset in [0, 3] {
            one_step(&mut e, what, &["Before*Head", "After"], |e| {
                put(e, 1, offset);
                press(e, false, false);
            });
        }
        /* From the paragraph before it the same. */
        one_step(&mut e, what, &["Before*Head", "After"], |e| {
            put(e, 0, 6);
            press(e, true, false);
        });
        /* Behind the letter the letter goes, or its word. */
        for by_word in [false, true] {
            one_step(&mut e, what, &["Before", "*ead", "After"], |e| {
                put(e, 1, 4);
                press(e, false, by_word);
            });
        }
    });
}

/// At the very start of a story there is nothing in front to take.
#[test]
fn nothing_goes_at_the_start_of_the_story() {
    for (what, object) in floating_objects() {
        let mut first = page(&object);
        first.blocks.remove(0);
        for (place, mut e) in places(&first) {
            let (doc, depth) = (content(&e), undo_depth(&e));
            for (offset, by_word) in [(0, false), (3, false), (3, true)] {
                put(&mut e, 0, offset);
                press(&mut e, false, by_word);
            }
            assert_eq!(content(&e), doc, "{what} in the {place}");
            assert_eq!(undo_depth(&e), depth, "{what} in the {place}");
        }
    }
}

/// What the arrows select, and what goes with it: letters, not the object at
/// either end of them. A selection that holds the paragraph's mark takes the
/// paragraph, its object too.
#[test]
fn a_selection_of_letters_leaves_the_object() {
    each(|what, mut e| {
        put(&mut e, 1, 0);
        go(&mut e, MoveDirection::Right, true);
        assert_eq!(selected(&e), (3, 4), "{what}: Home, Shift+Right");
        put(&mut e, 1, 4);
        go(&mut e, MoveDirection::Left, true);
        assert_eq!(selected(&e), (4, 3), "{what}: Shift+Left");
        put(&mut e, 1, 0);
        go(&mut e, MoveDirection::LineEnd, true);
        assert_eq!(selected(&e), (3, 7), "{what}: Home, Shift+End");
        one_step(&mut e, what, &["Before", "*", "After"], |e| {
            press(e, true, false);
        });
        one_step(&mut e, what, &["Before", "After"], |e| {
            put(e, 1, 0);
            let extend = Command::ExtendSelection {
                to: bpos_top(2, 0),
                modifier: bridge::SelectionModifier::None,
            };
            apply(e, extend);
            press(e, true, false);
        });
    });
}

/// Selected itself (a click on it, #1024) it goes with one key.
#[test]
fn a_selected_object_goes() {
    each(|what, mut e| {
        one_step(&mut e, what, &["Before", "Head", "After"], |e| {
            let range = BridgeLogicalRange {
                start: bpos_top(1, 0),
                end: bpos_top(1, 3),
            };
            let caret = range.end.clone();
            apply(e, Command::SetSelection { range, caret });
            press(e, false, false);
        });
    });
}

/// Letters on both sides: the steps are those of the word a reader sees.
#[test]
fn inside_a_word_the_object_stays_too() {
    for (what, object) in floating_objects() {
        let mut doc = page(&object);
        let p = doc.blocks[1].as_paragraph_mut().expect("text");
        p.text = format!("He{OBJECT}ad");
        p.inline_objects[0].at = 2;
        for (place, mut e) in places(&doc) {
            let what = format!("{what} in the {place}");
            one_step(&mut e, &what, &["Before", "*", "After"], |e| {
                put(e, 1, 7);
                press(e, false, true);
            });
            for (offset, forward, want) in [
                (2, true, "He*d"),
                (5, true, "He*d"),
                (2, false, "H*ad"),
                (5, false, "H*ad"),
            ] {
                one_step(&mut e, &what, &["Before", want, "After"], |e| {
                    put(e, 1, offset);
                    press(e, forward, false);
                });
            }
        }
    }
}

/// Review mode marks the letter, not the object: accepting takes the letter
/// away, rejecting brings back what was.
#[test]
fn in_review_mode_the_object_is_not_marked() {
    each(|what, mut e| {
        let plain = content(&e);
        apply(&mut e, Command::ToggleTrackChanges { enabled: true });
        put(&mut e, 1, 0);
        press(&mut e, true, false);
        assert_eq!(text(&e), ["Before", "*Head", "After"], "{what}");
        let marked = e.with_selection_doc(|d| {
            let p = d.blocks[1].as_paragraph().expect("text").clone();
            p.revisions
                .iter()
                .map(|r| (r.start, r.end))
                .collect::<Vec<_>>()
        });
        assert_eq!(marked, [(3, 4)], "{what}");
        let accepted = |e: &mut Engine| {
            apply(e, Command::AcceptAllRevisions);
            text(e)
        };
        assert_eq!(accepted(&mut e), ["Before", "*ead", "After"], "{what}");
        apply(&mut e, Command::Undo);
        apply(&mut e, Command::RejectAllRevisions);
        assert_eq!(content(&e), plain, "{what}: rejected");
    });
}

/// A picture in the line of text is a letter: one key takes it.
#[test]
fn a_picture_in_the_line_goes_with_one_key() {
    for (place, mut e) in places(&page(&inline_picture())) {
        for (offset, forward) in [(0, true), (3, false)] {
            one_step(&mut e, place, &["Before", "Head", "After"], |e| {
                put(e, 1, offset);
                press(e, forward, false);
            });
        }
        one_step(&mut e, place, &["Before*Head", "After"], |e| {
            put(e, 1, 0);
            press(e, false, false);
        });
    }
}
