//! Issue #1446 — with review mode on, a key over text that is struck already
//! moves the caret and does nothing else: there is no step to undo, the
//! document has not changed and nothing of it is written anew.

use super::caret_in_result::tests as dates;
use super::replay_journal_tests::{counts, recover_from, state_parts};
use super::review_look_tests::{in_a_cell, select};
use super::review_record_tests::{done, open, p, track};
use super::tracked_story_tests::enter_story;
use super::*;
use crate::story_tab_tests::{apply, engine_with};
use bridge::HeaderFooterArea as Area;
use format_docx::test_fixtures::docx_with_styles;

type Place = (u32, u32);
/// What is selected, the key (forward, by word), where the caret comes to.
type Case = ((Place, Place), (bool, bool), Place);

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
        let cases: [Case; 12] = [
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

/// A range that is named, not selected (a cut whose selection moved on, a
/// host's replacement with nothing): the same.
#[test]
fn a_struck_range_that_is_named_is_struck_once() {
    let lines = ["one two three", "four five", "end"].map(p);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    for cell in [false, true] {
        let body = match cell {
            true => in_a_cell(&lines),
            false => lines.concat(),
        };
        let mut e = open(&docx_with_styles(&body, ""));
        track(&mut e, true);
        for (from, to) in [((0, 4), (0, 8)), ((0, 13), (1, 4))] {
            select(&mut e, cell, from, to);
            let sel = e.selection.clone().expect("the range");
            let (start, end) = (sel.anchor, sel.caret);
            let range = BridgeLogicalRange {
                start: start.clone(),
                end: end.clone(),
            };
            let delete = Command::DeleteRange {
                range: range.clone(),
            };
            let text = String::new();
            let replace = Command::ReplaceRange { range, text };
            select(&mut e, cell, (2, 3), (2, 3));
            done(apply(&mut e, delete.clone()));
            for (cmd, lands) in [(delete, end), (replace, start)] {
                let what = format!("cell {cell}, {cmd:?}");
                select(&mut e, cell, (2, 3), (2, 3));
                only_moves(&mut e, &what, &|e| done(apply(e, cmd.clone())));
                assert_eq!(caret(&e), lands, "{what}");
            }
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

/// The table tools over rows that are struck already: nothing is deleted, and
/// nothing is said to be.
#[test]
fn a_struck_row_is_struck_once() {
    for header in [false, true] {
        let mut e = engine_with(DocumentTree::from_text("body text"));
        select(&mut e, false, (0, 9), (0, 9));
        if header {
            enter_story(&mut e, Area::Header);
        }
        let outside = caret(&e);
        done(apply(
            &mut e,
            Command::InsertTableAtCaret { rows: 2, cols: 2 },
        ));
        let first = caret(&e);
        let text = "cell".to_owned();
        done(apply(&mut e, Command::InsertText { at: None, text }));
        let last = caret(&e);
        track(&mut e, true);
        let mut table = first.path.clone();
        table.steps.truncate(outside.path.steps.len());
        let (table_path, path) = (table.clone(), table);
        let axis = bridge::TableAxis::Rows;
        for cmd in [
            Command::DeleteRow { table_path, row: 0 },
            Command::DeleteTableSelection { axis },
            Command::DeleteTable { path },
        ] {
            let go = |e: &mut Engine, caret: &BridgeLogicalPos| {
                let (start, end) = (caret.clone(), caret.clone());
                let range = BridgeLogicalRange { start, end };
                let caret = caret.clone();
                done(apply(e, Command::SetSelection { range, caret }));
            };
            go(&mut e, &last);
            done(apply(&mut e, cmd.clone()));
            e.pending_announcements.clear();
            let selection = matches!(cmd, Command::DeleteTableSelection { .. });
            for (at, lands) in [(&last, &first), (&outside, &outside)] {
                if selection && at == &outside {
                    continue;
                }
                let what = format!("{cmd:?}, header {header}, from {at:?}");
                go(&mut e, at);
                only_moves(&mut e, &what, &|e| done(apply(e, cmd.clone())));
                assert_eq!(&caret(&e), lands, "{what}");
                assert!(e.pending_announcements.is_empty(), "{what}");
            }
        }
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

/// `keys` one after the other. Each comes with the snapshot in front of it and
/// its row in the journal.
fn journalled(e: &mut Engine, keys: Vec<Command>) -> (Vec<Vec<u8>>, Vec<Command>) {
    let row = |cmd: Command| {
        let base = e.snapshot_bytes().expect("a snapshot");
        done(apply(e, cmd.clone()));
        (base, e.journal_entry_for(&cmd, true))
    };
    keys.into_iter().map(row).unzip()
}

/// After a crash the journal is played again, without a page to ask and from
/// wherever the last snapshot was taken: the same text, caret and steps.
#[test]
fn a_recovery_goes_over_struck_text_like_the_keys() {
    for (forward, from) in [(false, 6), (true, 0)] {
        let mut e = engine_with(DocumentTree::from_text("abcdef"));
        track(&mut e, true);
        select(&mut e, false, (0, 2), (0, 4));
        press(&mut e, true, false);
        select(&mut e, false, (0, from), (0, from));
        let key = |forward| Command::DeleteAtCaret {
            forward,
            by_word: false,
        };
        let text = "x".to_owned();
        let mut keys = vec![key(forward); 6];
        keys.extend([Command::Undo, Command::Redo, key(!forward)]);
        keys.extend([Command::InsertText { at: None, text }, key(!forward)]);
        keys.extend([Command::Undo, key(forward)]);
        let (bases, journal) = journalled(&mut e, keys);
        for (row, base) in bases.iter().enumerate() {
            let what = format!("on {forward}, from row {row}");
            let (cold, evt) = recover_from(base, &journal[row..]);
            let rows = (journal.len() - row) as u32;
            assert_eq!(counts(&evt), (rows, 0, 0, 0), "{what}: {evt:?}");
            assert!(state_parts(&cold) == state_parts(&e), "{what}");
        }
    }
}

/// The snapshot of a long document holds its last step alone. A key held down
/// that goes on behind it, over struck letters to others, is in that step all
/// the same: the Undo that took back all of it is counted (#1427).
#[test]
fn a_held_key_that_a_snapshot_cuts_in_two_is_one_step() {
    let lines = vec!["abcdef".to_owned(); 1_300];
    let mut e = engine_with(DocumentTree::from_paragraphs(lines));
    track(&mut e, true);
    select(&mut e, false, (0, 1), (0, 3));
    press(&mut e, true, false);
    select(&mut e, false, (0, 0), (0, 0));
    let text_and_caret = |e: &Engine| state_parts(e)[..2].to_vec();
    let was = text_and_caret(&e);
    let key = Command::DeleteAtCaret {
        forward: true,
        by_word: false,
    };
    /* `a`, over `b` and `c`, `d`. */
    let mut keys = vec![key; 4];
    keys.push(Command::Undo);
    let (bases, journal) = journalled(&mut e, keys);
    assert!(text_and_caret(&e) == was, "one step");
    for (row, base) in bases.iter().enumerate() {
        let (cold, evt) = recover_from(base, &journal[row..]);
        let whole = row == 0;
        let keys = (4 - row) as u32;
        let counted = if whole { (5, 0, 0, 0) } else { (keys, 0, 1, 0) };
        assert_eq!(counts(&evt), counted, "from row {row}: {evt:?}");
        assert_eq!(text_and_caret(&cold) == was, whole, "from row {row}");
    }
}

/// How deep the pages of [`long`] are laid out before the key.
const LAID_OUT: f32 = 2_000.0;

fn long() -> Engine {
    let lines = (1..=2000).map(|i| format!("Line {i}"));
    let mut e = engine_with(DocumentTree::from_paragraphs(lines));
    track(&mut e, true);
    e
}

fn lay_out_the_first_pages(e: &mut Engine) {
    e.lazy_layout.min_target_y = LAID_OUT;
    e.invalidate_layout_snapshot();
}

/// Over a long passage the caret comes to a page that was not laid out yet:
/// the answer says where it stands there.
#[test]
fn the_caret_is_shown_on_the_page_it_went_to() {
    let mut e = long();
    let (start, end) = (bpos_top(0, 0), bpos_top(1999, 9));
    /* The caret is at its start: nothing behind it is laid out. */
    let backwards = |e: &mut Engine| {
        lay_out_the_first_pages(e);
        let (start, end) = (start.clone(), end.clone());
        let caret = start.clone();
        let range = BridgeLogicalRange { start, end };
        done(apply(e, Command::SetSelection { range, caret }));
        e.lazy_layout.min_target_y
    };
    let place = |evt: Event| match evt {
        Event::SelectionChanged { caret, .. } => caret,
        other => panic!("{other:?}"),
    };
    let key = Command::DeleteAtCaret {
        forward: true,
        by_word: false,
    };
    for what in ["struck", "struck already"] {
        assert_eq!(backwards(&mut e), LAID_OUT);
        let shown = place(apply(&mut e, key.clone()));
        assert_eq!(caret(&e), end, "{what}");
        let range = BridgeLogicalRange {
            start: end.clone(),
            end: end.clone(),
        };
        let caret = end.clone();
        let there = place(apply(&mut e, Command::SetSelection { range, caret }));
        assert!(there.y > 20_000.0, "{what}: {there:?}");
        assert_eq!(shown, there, "{what}");
    }
}

/// Where the page does not show the struck lines, a key behind them lays out
/// as far as its own line stands on that page.
#[test]
fn a_key_lays_out_what_the_page_shows() {
    use bridge::MarkupView as View;
    for view in [View::NoMarkup, View::SimpleMarkup] {
        let mut e = long();
        select(&mut e, false, (0, 0), (1500, 0));
        press(&mut e, false, false);
        done(apply(&mut e, Command::SetMarkupView { view }));
        select(&mut e, false, (1510, 9), (1510, 9));
        lay_out_the_first_pages(&mut e);
        let steps = e.undo.depth();
        press(&mut e, false, false);
        assert_eq!(e.undo.depth(), steps + 1, "{view:?}");
        assert_eq!(caret(&e), bpos_top(1510, 8), "{view:?}");
        assert_eq!(e.lazy_layout.min_target_y, LAID_OUT, "{view:?}");
    }
}

/// Issue #1132 — over the struck letters of a date the key stays in it: the
/// next one goes on there, and what is typed is the correction.
#[test]
fn over_the_struck_letters_of_a_date_the_caret_stays_in_it() {
    let cases = [
        (10, "<<", "23", "Riyadh, [2324/12/2026] is it."),
        (17, ">", "7", "Riyadh, [24/12/20267] is it."),
        (17, ">", "<<9", "Riyadh, [24/12/20926] is it."),
    ];
    for (at, over, then, shows) in cases {
        let mut e = dates::opened(&dates::dated());
        track(&mut e, true);
        select(&mut e, false, (0, at), (0, at));
        dates::keys(&mut e, over);
        select(&mut e, false, (0, at), (0, at));
        only_moves(&mut e, over, &|e| dates::keys(e, over));
        dates::keys(&mut e, then);
        let date = e.undo.current().nth_paragraph(0).expect("it");
        assert_eq!(dates::marked(date), shows, "{over} {then}");
    }
}
