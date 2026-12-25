//! Epic #555 — the caret in lines of two directions, as measured in Word for the
//! web and in Google Docs on 2026-12-25 (their rows are named): Left and Right
//! go by the text, inside a word that is read the other way too.

use super::nav_cursor_tests::apply;
use super::pointed_side_tests::engine_of;
use super::visual_walk_tests::place;
use super::*;
use MoveDirection::{Left, LineEnd, LineHome, Right};

fn press(e: &mut Engine, direction: MoveDirection, extend: bool, times: usize) {
    for _ in 0..times {
        apply(e, Command::MoveCaret { direction, extend });
    }
}

fn caret_at(e: &mut Engine, at: BridgeLogicalPos) {
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    apply(e, Command::SetSelection { range, caret: at });
}

/// The text of the caret's paragraph in front of the caret.
fn in_front(e: &mut Engine, text: &str) -> String {
    text[..place(e).at.offset as usize].to_string()
}

fn selected<'t>(e: &Engine, text: &'t str) -> &'t str {
    let sel = e.selection.clone().expect("a selection");
    let (start, end) = ordered(sel.anchor, sel.caret);
    &text[start.offset as usize..end.offset as usize]
}

/// R1, R2, E2: the key that points the way the paragraph is read leads on,
/// also where the caret then moves against it.
#[test]
fn an_arrow_goes_by_the_text_inside_a_word_of_the_other_direction() {
    for (text, rtl, from, key, times, leads_to) in [
        ("hello مرحبا world", false, LineHome, Right, 8, "hello مر"),
        ("hello مرحبا", false, LineEnd, Left, 2, "hello مرح"),
        ("ab مرحبا cd", false, LineHome, Right, 5, "ab مر"),
        ("ab مرحبا cd", false, LineEnd, Left, 5, "ab مرح"),
        ("مرحبا hello عالم", true, LineHome, Left, 8, "مرحبا he"),
        ("مرحبا hello عالم", true, LineEnd, Right, 7, "مرحبا hel"),
        ("سعر 2026 ريال", true, LineHome, Left, 6, "سعر 20"),
    ] {
        let mut e = engine_of(text, rtl);
        press(&mut e, from, false, 1);
        press(&mut e, key, false, times - 1);
        let before = place(&mut e);
        press(&mut e, key, false, 1);
        assert_eq!(in_front(&mut e, text), leads_to, "{text}: {key:?}");
        let moved = place(&mut e).x - before.x;
        let against = if key == Right {
            moved < 0.0
        } else {
            moved > 0.0
        };
        assert!(against, "{text}: {key:?} moved the caret by {moved}");
    }
}

/// S1: the end of a selection goes the same way.
#[test]
fn shift_takes_the_letters_in_the_order_of_the_text() {
    for (text, rtl, from, key, taken) in [
        ("hello مرحبا world", false, 6, Right, ["م", "مر", "مرح"]),
        ("hello مرحبا", false, 16, Left, ["ا", "با", "حبا"]),
        ("مرحبا hello عالم", true, 11, Left, ["h", "he", "hel"]),
        ("مرحبا hello عالم", true, 16, Right, ["o", "lo", "llo"]),
    ] {
        let mut e = engine_of(text, rtl);
        caret_at(&mut e, bpos_top(0, from));
        for letters in taken {
            press(&mut e, key, true, 1);
            assert_eq!(selected(&e, text), letters, "{text}: Shift+{key:?}");
        }
        let back = if key == Right { Left } else { Right };
        press(&mut e, back, true, 1);
        assert_eq!(selected(&e, text), taken[1], "{text}: Shift+{back:?}");
    }
}
