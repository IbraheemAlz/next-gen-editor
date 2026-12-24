//! Issue #1311 — a mark behind a space goes to the next line alone, as in
//! Word, and does not take its word along: at the end of a full line and in a
//! column too narrow for the two, in lines of both directions.

use crate::nbsp_tests::{NBSP, lay, line_text, stack, width};
use text_pipeline::{FontStack, ShapingDirection};

fn lines(fonts: &FontStack, text: &str, max: f32, dir: ShapingDirection) -> Vec<String> {
    let para = lay(fonts, text, max, dir);
    let of = |i| line_text(text, &para, i).to_string();
    (0..para.lines.len()).map(of).collect()
}

/// How wide `text` is on a line of its own.
fn alone(fonts: &FontStack, text: &str) -> f32 {
    let para = lay(fonts, text, 10_000.0, ShapingDirection::Ltr);
    para.lines[0].width
}

const ARABIC: &str = "\u{627}\u{644}\u{639}\u{627}\u{644}\u{645}";

#[test]
fn a_mark_behind_a_space_goes_to_the_next_line_alone() {
    let fonts = stack();
    let full = width(&fonts, "aaaa bbbb") + 1.0;
    for mark in [
        "!", "?", ".", ":", ";", ")", "\u{bb}", "\u{201d}", "/", "\u{2026}",
    ] {
        let text = format!("aaaa bbbb {mark} cccc");
        assert_eq!(
            lines(&fonts, &text, full, ShapingDirection::Ltr),
            ["aaaa bbbb ".to_string(), format!("{mark} cccc")],
            "{mark}"
        );
        /* With room for it the mark stays. */
        let roomy = full + width(&fonts, &format!(" {mark}"));
        assert_eq!(
            lines(&fonts, &text, roomy, ShapingDirection::Ltr)[0],
            format!("aaaa bbbb {mark} "),
            "{mark}"
        );
        /* A no-break space holds the two together. */
        let glued = format!("aaaa bbbb{NBSP}{mark} cccc");
        assert_eq!(
            lines(&fonts, &glued, full, ShapingDirection::Ltr)[..2],
            ["aaaa ".to_string(), format!("bbbb{NBSP}{mark} ")],
            "{mark}"
        );
    }
}

#[test]
fn an_opening_mark_in_front_of_a_space_stays() {
    let fonts = stack();
    for mark in ["(", "\u{ab}", "\u{201c}"] {
        let text = format!("aaaa {mark} bbbb");
        let full = alone(&fonts, &format!("aaaa {mark}")) + 1.0;
        assert_eq!(
            lines(&fonts, &text, full, ShapingDirection::Ltr),
            [format!("aaaa {mark} "), "bbbb".to_string()],
        );
    }
}

/// The issue's own case: `؛.` stays whole on the second line, in a column that
/// holds the word alone.
#[test]
fn two_marks_behind_a_space_stay_side_by_side_in_a_narrow_column() {
    let fonts = stack();
    for dir in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
        for marks in ["\u{61b}.", "\u{61f}!", "!", "\u{60c}"] {
            let text = format!("{ARABIC} {marks}");
            let narrow = alone(&fonts, ARABIC) + 0.5;
            assert_eq!(
                lines(&fonts, &text, narrow, dir),
                [format!("{ARABIC} "), marks.to_string()],
            );
        }
    }
}
