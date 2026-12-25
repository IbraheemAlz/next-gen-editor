//! Issue #1311 — a line may end behind every space, also where the mark or the
//! word behind it is not to begin a line by UAX #14.

use super::break_opportunities;

/// `text` with a `|` wherever a line may end, but for its two ends.
fn cut(text: &str) -> String {
    let places = break_opportunities(text);
    assert!(places.is_sorted_by(|a, b| a < b), "{places:?}");
    assert_eq!(places.first(), Some(&0));
    assert_eq!(places.last(), Some(&text.len()));
    let mut out = String::new();
    for (i, pair) in places.windows(2).enumerate() {
        if i > 0 {
            out.push('|');
        }
        out.push_str(&text[pair[0]..pair[1]]);
    }
    out
}

#[test]
fn a_line_may_end_between_a_word_and_a_mark_behind_a_space() {
    for mark in [
        ".", ",", ":", ";", "!", "?", "\u{2026}", ")", "]", "}", "/", "%", "\u{bb}", "\u{201d}",
        "\u{2019}", "\"", "'", "\u{60c}", "\u{61b}", "\u{61f}", "\u{66a}", "\u{2013}", "-",
    ] {
        assert_eq!(cut(&format!("a word {mark}")), format!("a |word |{mark}"));
        let arabic = "\u{639}\u{627}\u{644}\u{645}";
        assert_eq!(
            cut(&format!("{arabic} {mark}")),
            format!("{arabic} |{mark}")
        );
    }
    /* Several of them stay together, and so does what stands at a word. */
    assert_eq!(cut("word \u{61b}."), "word |\u{61b}.");
    assert_eq!(cut("word!"), "word!");
}

#[test]
fn a_line_may_end_behind_an_opening_mark_and_a_space() {
    for mark in ["(", "[", "\u{ab}", "\u{201c}", "\u{2018}", "\"", "\u{bf}"] {
        assert_eq!(cut(&format!("a {mark} word")), format!("a |{mark} |word"));
        assert_eq!(cut(&format!("a {mark}word")), format!("a |{mark}word"));
    }
    assert_eq!(cut("\u{ab} mot \u{bb} puis"), "\u{ab} |mot |\u{bb} |puis");
}

#[test]
fn several_spaces_are_one_place() {
    assert_eq!(cut("a   !"), "a   |!");
    assert_eq!(cut("  !"), "  |!");
    assert_eq!(cut("a !  "), "a |!  ");
    assert_eq!(cut("   "), "   ");
    assert_eq!(cut(""), "");
}

/// Who wants the two together says so.
#[test]
fn a_no_break_space_and_a_word_joiner_hold_the_mark() {
    for glue in ["\u{a0}", "\u{202f}", " \u{2060}", " \u{feff}"] {
        let text = format!("word{glue}!");
        assert_eq!(cut(&text), text);
    }
}

/// The space in front of a line break goes with it: no line begins with a
/// break alone.
#[test]
fn a_space_in_front_of_a_line_break_is_no_place() {
    for hard in [
        "\n", "\u{b}", "\u{c}", "\r", "\u{85}", "\u{2028}", "\u{2029}",
    ] {
        assert_eq!(cut(&format!("a {hard}b")), format!("a {hard}|b"));
    }
    assert_eq!(cut("a \u{200b}b"), "a \u{200b}|b");
}
