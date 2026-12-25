//! Epic #555 — the caret in lines and tables of two directions, as measured in
//! Word for the web and in Google Docs on 2026-12-25 (their rows are named):
//! Left and Right go by the text, inside a word that is read the other way and
//! out of a table cell too.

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

/// Two rows of three cells between two paragraphs.
fn table(rtl_table: bool, rtl_text: bool) -> (Engine, [&'static str; 8]) {
    let words = match rtl_text {
        true => [
            "قبل",
            "واحد",
            "اثنان",
            "ثلاثة",
            "أربعة",
            "خمسة",
            "ستة",
            "بعد",
        ],
        false => [
            "in front", "one", "two", "three", "four", "five", "six", "behind",
        ],
    };
    let (bidi, mark) = match rtl_text {
        true => ("<w:bidi/>", "<w:rtl/>"),
        false => ("", ""),
    };
    let visual = if rtl_table { "<w:bidiVisual/>" } else { "" };
    let paragraph = |text: &str| {
        format!("<w:p><w:pPr>{bidi}</w:pPr><w:r><w:rPr>{mark}</w:rPr><w:t>{text}</w:t></w:r></w:p>")
    };
    let row = |cells: &[&str]| {
        let cell = |text: &&str| {
            let width = "<w:tcPr><w:tcW w:w=\"2400\" w:type=\"dxa\"/></w:tcPr>";
            format!("<w:tc>{width}{}</w:tc>", paragraph(text))
        };
        format!(
            "<w:tr>{}</w:tr>",
            cells.iter().map(cell).collect::<String>()
        )
    };
    let body = format!(
        "{}<w:tbl><w:tblPr>{visual}<w:tblW w:w=\"7200\" w:type=\"dxa\"/></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"2400\"/><w:gridCol w:w=\"2400\"/><w:gridCol w:w=\"2400\"/>\
         </w:tblGrid>{}{}</w:tbl>{}",
        paragraph(words[0]),
        row(&words[1..4]),
        row(&words[4..7]),
        paragraph(words[7]),
    );
    let bytes = format_docx::test_fixtures::docx_with_body(&body);
    let doc = format_docx::read_docx(&bytes).expect("it opens").document;
    (super::nav_cursor_tests::engine_with(doc), words)
}

/// T2a, T2b, T3a, T3b: from the end of a cell to the start of the next one in
/// the text and back to the end of the one before, whichever way the table and
/// its text run; out of the table on both sides too.
#[test]
fn an_arrow_leaves_a_cell_by_the_text() {
    for (rtl_table, rtl_text) in [(true, false), (false, true), (false, false), (true, true)] {
        let (mut e, words) = table(rtl_table, rtl_text);
        let (on, back) = if rtl_text {
            (Left, Right)
        } else {
            (Right, Left)
        };
        let paths = e.with_selection_doc(doc_paragraph_paths);
        let at = |n: usize, offset: usize| {
            let at = EnginePos::new(paths[n].clone(), offset as u32);
            to_bridge_pos(at)
        };
        for n in 0..words.len() - 1 {
            let what = format!("{} of a table, rtl {rtl_table}", words[n]);
            caret_at(&mut e, at(n, words[n].len()));
            press(&mut e, on, false, 1);
            assert_eq!(place(&mut e).at, at(n + 1, 0), "on from {what}");
            press(&mut e, back, false, 1);
            assert_eq!(place(&mut e).at, at(n, words[n].len()), "back to {what}");
        }
        /* The ends of the text: the caret rests. */
        caret_at(&mut e, at(0, 0));
        press(&mut e, back, false, 2);
        assert_eq!(place(&mut e).at, at(0, 0));
        caret_at(&mut e, at(7, words[7].len()));
        press(&mut e, on, false, 2);
        assert_eq!(place(&mut e).at, at(7, words[7].len()));
    }
}
