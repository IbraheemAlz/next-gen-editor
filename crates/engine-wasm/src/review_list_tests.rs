//! Issue #1320 — a list item whose text is deleted with review mode on: the
//! text stays, struck, and Enter and Backspace do what they do in the item
//! without review mode, recorded. Everything rejected, the item is as it was.

use super::review_look_tests::{check_with, select};
use super::review_record_tests::{done, open, p, track};
use super::*;
use crate::story_tab_tests::apply;
use format_docx::test_fixtures::docx_with_styles;

const STYLES: &str = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
                      <w:name w:val=\"Normal\"/></w:style>";

fn enter(e: &mut Engine) {
    done(apply(e, Command::SplitParagraph { at: None }));
}

fn delete(e: &mut Engine, forward: bool) {
    let by_word = false;
    done(apply(e, Command::DeleteAtCaret { forward, by_word }));
}

fn typed(e: &mut Engine, text: &str) {
    let text = text.to_owned();
    done(apply(e, Command::InsertText { at: None, text }));
}

fn in_a_cell(e: &Engine) -> bool {
    e.undo.current().blocks[0].as_paragraph().is_none()
}

/// The caret in front of what is seen in line `block`.
fn line_start(e: &mut Engine, block: u32) {
    select(e, in_a_cell(e), (block, 0), (block, 0));
}

/// `one`, `two` and `three` between two plain lines are items of a list, `two`
/// at the level `level`.
fn list(level: u8) -> impl Fn(&mut Engine) {
    move |e: &mut Engine| {
        let cell = in_a_cell(e);
        select(e, cell, (1, 0), (3, 5));
        let kind = bridge::ListKind::Number;
        done(apply(e, Command::ToggleList { range: None, kind }));
        select(e, cell, (2, 0), (2, 0));
        for _ in 0..level {
            let (range, delta) = (None, 1);
            done(apply(e, Command::ChangeListLevel { range, delta }));
        }
    }
}

type Place = (u32, u32);

/// `keys` behind the deletion of what stands between `from` and `to`.
#[track_caller]
fn check(level: u8, (from, to): (Place, Place), keys: &dyn Fn(&mut Engine)) {
    let lines = ["plain", "one", "two", "three", "end"].map(p);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    for forward in [true, false] {
        check_with(STYLES, &lines, &list(level), (from, to), &|e| {
            delete(e, forward);
            keys(e);
        });
    }
}

#[test]
fn enter_in_an_item_whose_text_is_struck_ends_the_list() {
    let two = ((2, 0), (2, 3));
    for level in [0, 1, 2] {
        check(level, two, &enter);
        check(level, two, &|e| {
            enter(e);
            typed(e, "new ");
            typed(e, "words");
            enter(e);
            typed(e, "more");
        });
        /* Out of the list level by level, then one more line. */
        check(level, two, &|e| (0..=level + 1).for_each(|_| enter(e)));
    }
    /* The first item and the last one. */
    check(0, ((1, 0), (1, 3)), &enter);
    check(0, ((3, 0), (3, 5)), &enter);
    /* An item that keeps a letter is parted as ever. */
    check(0, ((2, 1), (2, 3)), &enter);
}

/// Several items that will be one line once the changes are accepted.
#[test]
fn enter_in_items_struck_together_ends_the_list() {
    for level in [0, 1] {
        for places in [((1, 0), (2, 3)), ((2, 0), (3, 5)), ((1, 0), (3, 5))] {
            check(level, places, &enter);
            check(level, places, &|e| {
                enter(e);
                typed(e, "x");
            });
        }
        /* The line in front, and a letter of the next one stays. */
        check(level, ((0, 5), (2, 3)), &enter);
        check(level, ((1, 0), (2, 2)), &enter);
        check(level, ((1, 1), (2, 3)), &enter);
    }
}

#[test]
fn backspace_at_the_start_of_a_struck_item_takes_its_number() {
    for level in [0, 1] {
        for presses in 1..=2 {
            check(level, ((2, 0), (2, 3)), &|e| {
                line_start(e, 2);
                (0..presses).for_each(|_| delete(e, false));
            });
            /* The item in front with its mark: what is left is the next one,
            from its own start on and from that of the struck line above. */
            for line in [None, Some(1)] {
                check(level, ((1, 0), (2, 0)), &|e| {
                    line.into_iter().for_each(|line| line_start(e, line));
                    (0..presses).for_each(|_| delete(e, false));
                });
            }
        }
    }
}

/// Behind the struck end of a line that keeps its text no paragraph begins.
#[test]
fn backspace_goes_on_over_a_struck_line_end() {
    let lines = ["plain", "one", "two"].map(p).concat();
    let mut e = open(&docx_with_styles(&lines, STYLES));
    select(&mut e, false, (1, 0), (2, 3));
    let kind = bridge::ListKind::Number;
    done(apply(&mut e, Command::ToggleList { range: None, kind }));
    track(&mut e, true);
    select(&mut e, false, (1, 2), (2, 0));
    delete(&mut e, true);
    let steps = e.undo.depth();
    line_start(&mut e, 2);
    delete(&mut e, false);
    assert_eq!(e.undo.depth(), steps, "nothing to undo");
    let two = e.undo.stored().nth_paragraph(2).expect("the item");
    assert!(two.list_item.is_some() && two.props_change().is_none());
    let caret = e.selection.clone().expect("a caret").caret;
    assert_eq!(caret, bpos_top(1, 3), "over the end of the line above");
}
