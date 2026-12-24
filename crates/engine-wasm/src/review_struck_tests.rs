//! Issue #1446 — with review mode on, a key over text that is struck already
//! moves the caret and does nothing else: there is no step to undo, the
//! document has not changed and nothing of it is written anew.

use super::review_look_tests::{in_a_cell, select};
use super::review_record_tests::{done, open, p, track};
use super::tracked_story_tests::enter_story;
use super::*;
use crate::story_tab_tests::{apply, engine_with};
use bridge::HeaderFooterArea as Area;
use format_docx::test_fixtures::docx_with_styles;

type Place = (u32, u32);

fn press(e: &mut Engine, forward: bool, by_word: bool) {
    done(apply(e, Command::DeleteAtCaret { forward, by_word }));
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    let sel = e.selection.clone().expect("a selection");
    assert_eq!(sel.anchor, sel.caret, "a caret");
    sel.caret
}

/// `keys` change nothing but the selection.
#[track_caller]
fn only_moves(e: &mut Engine, what: &str, keys: &dyn Fn(&mut Engine)) {
    let was = e.undo.current().clone();
    let steps = |e: &Engine| (e.undo.depth(), e.undo.can_redo(), e.mutation_seq);
    let before = steps(e);
    keys(e);
    assert_eq!(steps(e), before, "{what}");
    assert!(e.undo.current().blocks.ptr_eq(&was.blocks), "{what}");
}

#[test]
fn a_key_over_struck_text_moves_the_caret_alone() {
    let lines = ["one two three", "four five", "end"].map(p);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    for cell in [false, true] {
        let body = match cell {
            true => in_a_cell(&lines),
            false => lines.concat(),
        };
        let mut e = open(&docx_with_styles(&body, ""));
        track(&mut e, true);
        /* `two `, and the end of the first line with `four`. */
        for (from, to) in [((0, 4), (0, 8)), ((0, 13), (1, 4))] {
            select(&mut e, cell, from, to);
            press(&mut e, true, false);
        }
        /* What was undone can still be done again behind the key. */
        select(&mut e, cell, (2, 0), (2, 3));
        press(&mut e, true, false);
        done(apply(&mut e, Command::Undo));
        assert!(e.undo.can_redo());

        let (back, on) = (false, true);
        let (letter, word) = (false, true);
        let cases: [((Place, Place), (bool, bool), Place); 12] = [
            (((0, 8), (0, 8)), (back, letter), (0, 7)),
            (((0, 8), (0, 8)), (back, word), (0, 4)),
            (((0, 4), (0, 4)), (on, letter), (0, 5)),
            (((0, 4), (0, 4)), (on, word), (0, 8)),
            (((1, 0), (1, 0)), (back, letter), (0, 13)),
            (((0, 13), (0, 13)), (on, letter), (1, 0)),
            (((1, 4), (1, 4)), (back, letter), (1, 3)),
            (((0, 4), (0, 8)), (back, letter), (0, 8)),
            (((0, 5), (0, 7)), (on, letter), (0, 7)),
            (((0, 13), (1, 0)), (back, letter), (1, 0)),
            (((0, 13), (1, 4)), (back, letter), (1, 4)),
            (((0, 13), (1, 4)), (on, letter), (1, 4)),
        ];
        for ((from, to), (forward, by_word), lands) in cases {
            let what = format!("cell {cell}, {from:?}..{to:?}, on {forward}, word {by_word}");
            select(&mut e, cell, from, to);
            only_moves(&mut e, &what, &|e| press(e, forward, by_word));
            let at = caret(&e);
            select(&mut e, cell, lands, lands);
            assert_eq!(at, caret(&e), "{what}");
        }
    }
}

#[test]
fn it_is_so_in_every_story() {
    for area in [
        Area::Header,
        Area::Footer,
        Area::Footnote,
        Area::Endnote,
        Area::TextBox,
    ] {
        let mut e = engine_with(DocumentTree::from_text("body text"));
        enter_story(&mut e, area);
        let text = "some words".to_owned();
        done(apply(&mut e, Command::InsertText { at: None, text }));
        track(&mut e, true);
        let end = caret(&e);
        (0..5).for_each(|_| press(&mut e, false, false));
        let start = caret(&e);
        assert_eq!(start.offset + 5, end.offset, "{area:?}");
        let what = format!("{area:?}");
        only_moves(&mut e, &what, &|e| {
            (0..5).for_each(|_| press(e, true, false));
            assert_eq!(caret(e), end, "{what}");
            press(e, false, true);
            assert_eq!(caret(e), start, "{what}");
        });
    }
}

/// Rows and the text of cells that are struck already.
#[test]
fn a_struck_table_is_struck_once() {
    let table = in_a_cell(&[&p("a"), &p("b")]);
    let mut e = open(&docx_with_styles(&(p("above") + &table), ""));
    track(&mut e, true);
    let whole = |e: &mut Engine| {
        let (start, end) = (bpos_top(0, 0), bpos_top(2, 3));
        let caret = end.clone();
        let range = BridgeLogicalRange { start, end };
        done(apply(e, Command::SetSelection { range, caret }));
    };
    whole(&mut e);
    press(&mut e, false, false);
    whole(&mut e);
    for forward in [false, true] {
        only_moves(&mut e, "the table", &|e| {
            whole(e);
            press(e, forward, false);
        });
    }
}

/// A key held down goes over struck text on its way: one step to undo.
#[test]
fn a_key_held_down_over_struck_text_is_one_step() {
    for (forward, from, to) in [(false, 6, 0), (true, 0, 6)] {
        for presses in 1..=6 {
            let mut e = open(&docx_with_styles(&p("abcdef"), ""));
            track(&mut e, true);
            select(&mut e, false, (0, 2), (0, 4));
            press(&mut e, true, false);
            let (steps, was) = (e.undo.depth(), e.undo.current().clone());
            select(&mut e, false, (0, from), (0, from));
            (0..presses).for_each(|_| press(&mut e, forward, false));
            let what = format!("on {forward}, {presses} presses");
            assert_eq!(e.undo.depth(), steps + 1, "{what}");
            let at = if forward { presses } else { 6 - presses };
            assert_eq!(caret(&e), bpos_top(0, at), "{what}");
            if presses == 6 {
                assert_eq!(caret(&e), bpos_top(0, to), "{what}");
            }
            let now = e.undo.current().clone();
            done(apply(&mut e, Command::Undo));
            assert!(e.undo.current().blocks.ptr_eq(&was.blocks), "{what}");
            assert_eq!(caret(&e), bpos_top(0, from), "{what}");
            done(apply(&mut e, Command::Redo));
            assert!(e.undo.current().blocks.ptr_eq(&now.blocks), "{what}");
            assert_eq!(caret(&e), bpos_top(0, at), "{what}");
        }
    }
}

/// The key is no part of the typing in front of it: Redo of that ends where
/// the typing did.
#[test]
fn typing_keeps_its_own_end() {
    let mut e = open(&docx_with_styles(&p("abcdef"), ""));
    track(&mut e, true);
    select(&mut e, false, (0, 2), (0, 4));
    press(&mut e, true, false);
    select(&mut e, false, (0, 2), (0, 2));
    let text = "x".to_owned();
    done(apply(&mut e, Command::InsertText { at: None, text }));
    only_moves(&mut e, "over the c", &|e| press(e, true, false));
    assert_eq!(caret(&e), bpos_top(0, 4));
    done(apply(&mut e, Command::Undo));
    assert_eq!(caret(&e), bpos_top(0, 2));
    done(apply(&mut e, Command::Redo));
    assert_eq!(caret(&e), bpos_top(0, 3));
}
