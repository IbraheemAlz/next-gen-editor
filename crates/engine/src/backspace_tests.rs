//! Issue #776 — where one Backspace deletes back to
//! (`Paragraph::backspace_offset`, the `backspace` module's rule): the
//! last combining mark alone, everything a reader sees as one symbol
//! whole. The caret steps (`prev_offset` / `next_offset`) keep whole
//! grapheme clusters throughout.

use crate::Paragraph;

fn para(text: &str) -> Paragraph {
    Paragraph {
        text: text.to_string(),
        ..Default::default()
    }
}

/// The text left after each Backspace from the end of `text`, until it is
/// empty.
fn presses(text: &str) -> Vec<String> {
    let mut left = text.to_string();
    let mut out = Vec::new();
    while !left.is_empty() {
        let end = left.len() as u32;
        let from = para(&left).backspace_offset(end);
        assert!(from < end, "{left:?}: a Backspace always deletes something");
        left.truncate(from as usize);
        out.push(left.clone());
    }
    out
}

/// The oracle row J4: `كَتَبَ` loses the fatha, then the bare letter.
#[test]
fn a_haraka_goes_before_its_letter() {
    assert_eq!(
        presses("كَتَبَ"),
        ["كَتَب", "كَتَ", "كَت", "كَ", "ك", ""].map(String::from)
    );
}

#[test]
fn a_vowel_over_a_shadda_goes_first() {
    let (beh, shadda, fatha) = ("\u{628}", "\u{651}", "\u{64E}");
    assert_eq!(
        presses(&format!("{beh}{shadda}{fatha}")),
        [format!("{beh}{shadda}"), beh.to_string(), String::new()]
    );
}

#[test]
fn marks_of_every_script_go_one_at_a_time() {
    /* Hebrew: shin + shin dot + qamats. */
    assert_eq!(
        presses("\u{5E9}\u{5C1}\u{5B8}"),
        ["\u{5E9}\u{5C1}", "\u{5E9}", ""].map(String::from)
    );
    /* Latin, decomposed: e + circumflex + acute. A precomposed letter is
    one code point and goes whole. */
    assert_eq!(
        presses("e\u{302}\u{301}"),
        ["e\u{302}", "e", ""].map(String::from)
    );
    assert_eq!(presses("a\u{E9}"), ["a", ""].map(String::from));
    /* Thai: ko kai + sara i + mai ek. */
    assert_eq!(
        presses("\u{E01}\u{E34}\u{E48}"),
        ["\u{E01}\u{E34}", "\u{E01}", ""].map(String::from)
    );
    /* Enclosing marks (`Me`) too: a letter in a circle. */
    assert_eq!(presses("a\u{20DD}"), ["a", ""].map(String::from));
    /* A mark with no letter under it is just a mark. */
    assert_eq!(presses("\u{64B}\u{64E}"), ["\u{64B}", ""].map(String::from));
}

/// The caret steps and a forward Delete still take the cluster whole.
#[test]
fn the_caret_steps_stay_whole_clusters() {
    let p = para("a\u{64A}\u{64B}b");
    assert_eq!(p.prev_offset(5), 1);
    assert_eq!(p.next_offset(1), 5);
    assert_eq!(p.backspace_offset(5), 3, "the fathatan alone");
    assert_eq!(p.backspace_offset(3), 1, "then the bare letter");
}

/// What a reader sees as one symbol goes in one press.
#[test]
fn one_symbol_is_never_taken_apart() {
    for symbol in [
        /* A family (ZWJ sequence). */
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
        /* A heart with VS16, alone and inside a ZWJ sequence. */
        "\u{2764}\u{FE0F}",
        "\u{2764}\u{FE0F}\u{200D}\u{1F525}",
        /* A skin tone; a flag; a tag sequence (Scotland). */
        "\u{1F44D}\u{1F3FD}",
        "\u{1F1F8}\u{1F1E6}",
        "\u{1F3F4}\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}",
        /* A keycap, with and without VS16. */
        "1\u{FE0F}\u{20E3}",
        "1\u{20E3}",
        /* An ideograph / a Mongolian letter with a variation selector. */
        "\u{845B}\u{E0100}",
        "\u{1820}\u{180B}",
        /* A Hangul syllable in jamo; a line end. */
        "\u{1112}\u{1161}\u{11AB}",
        "\r\n",
        /* An inline object, and one a mark was typed behind. */
        "\u{FFFC}",
        "\u{FFFC}\u{64E}",
    ] {
        assert_eq!(presses(symbol), [""].map(String::from), "{symbol:?}");
        let after_text = format!("x{symbol}");
        assert_eq!(
            presses(&after_text)[0],
            "x",
            "{after_text:?}: and never more than the symbol"
        );
    }
}

/// Issue #811 (Word for the web, 2026-12-24) — a ZWNJ or a ZWJ is a key
/// the user pressed: it goes alone, its letter stays.
#[test]
fn a_joiner_goes_alone_and_leaves_its_letter() {
    let (zwnj, zwj) = ("\u{200C}", "\u{200D}");
    assert_eq!(
        presses(&format!("\u{645}\u{6CC}{zwnj}")),
        ["\u{645}\u{6CC}", "\u{645}", ""].map(String::from),
        "Persian Shift+Space"
    );
    assert_eq!(
        presses(&format!("\u{628}\u{647}{zwj}")),
        ["\u{628}\u{647}", "\u{628}", ""].map(String::from)
    );
    /* beh + fatha + ZWJ (a forced joining form): one press each. */
    assert_eq!(
        presses(&format!("\u{628}\u{64E}{zwj}")),
        ["\u{628}\u{64E}", "\u{628}", ""].map(String::from)
    );
    /* A haraka typed behind the ZWNJ goes first. */
    assert_eq!(
        presses(&format!("\u{628}{zwnj}\u{64E}")),
        [&format!("\u{628}{zwnj}"), "\u{628}", ""].map(String::from)
    );
    /* Two of them, a Devanagari half form, and one with no letter. */
    assert_eq!(
        presses(&format!("\u{645}{zwnj}{zwnj}")),
        [&format!("\u{645}{zwnj}"), "\u{645}", ""].map(String::from)
    );
    assert_eq!(
        presses(&format!("\u{915}\u{94D}{zwj}"))[0],
        "\u{915}\u{94D}"
    );
    assert_eq!(presses(zwnj), [""].map(String::from));
    /* An invisible mark behind it is still no press of its own. */
    assert_eq!(presses(&format!("\u{645}{zwnj}\u{FE0F}"))[0], "\u{645}");
}

/// Issue #811 — behind an emoji or a picture a joiner that joins nothing
/// goes alone too; between two emoji it is part of the one symbol.
#[test]
fn a_joiner_behind_a_symbol_goes_alone_unless_it_joins_two_emoji() {
    let man = "\u{1F468}";
    for symbol in [man, "\u{2764}\u{FE0F}", "1\u{20E3}", "\u{FFFC}"] {
        for joiner in ["\u{200C}", "\u{200D}"] {
            assert_eq!(
                presses(&format!("{symbol}{joiner}")),
                [symbol, ""].map(String::from),
                "{symbol:?} + {joiner:?}"
            );
        }
    }
    /* The ZWJ before a letter, or before an emoji but behind a letter,
    joins no emoji sequence. */
    let before = |text: &str, at: u32| para(text).backspace_offset(at);
    assert_eq!(before(&format!("{man}\u{200D}x"), 7), 4);
    assert_eq!(before(&format!("\u{647}\u{200D}{man}"), 5), 2);
    /* Between two emoji the sequence is never taken apart, also for an
    explicit offset inside it (no caret stop lies there). */
    assert_eq!(before(&format!("{man}\u{200D}{man}"), 7), 0);
}

/// An invisible mark never costs a key press of its own: it goes with the
/// character it follows — a visible mark, or the letter.
#[test]
fn an_invisible_mark_goes_with_what_it_follows() {
    /* A letter + a combining grapheme joiner, alone and behind a haraka. */
    assert_eq!(presses("a\u{34F}"), [""].map(String::from));
    assert_eq!(
        presses("\u{628}\u{64E}\u{34F}"),
        ["\u{628}", ""].map(String::from)
    );
    /* A letter with a variation selector, then a haraka on it. */
    assert_eq!(
        presses("\u{1820}\u{180B}\u{301}"),
        ["\u{1820}\u{180B}", ""].map(String::from)
    );
}

/// A lam-alef is two letters whatever the face draws.
#[test]
fn a_lam_alef_loses_its_alef() {
    assert_eq!(presses("\u{644}\u{627}"), ["\u{644}", ""].map(String::from));
    /* Vocalised: the fatha on the alef's lam stays with the lam. */
    assert_eq!(
        presses("\u{644}\u{64E}\u{627}"),
        ["\u{644}\u{64E}", "\u{644}", ""].map(String::from)
    );
}

/// Any offset, inside a cluster or past the end, yields a char boundary at
/// or before it.
#[test]
fn every_offset_is_safe() {
    for text in ["كَتَبَّ", "e\u{301}\u{1F1F8}\u{1F1E6}1\u{FE0F}\u{20E3}", ""] {
        let p = para(text);
        for o in 0..=(text.len() as u32 + 2) {
            let at = p.backspace_offset(o);
            assert!(
                at <= o && text.is_char_boundary(at as usize),
                "{text:?} {o}"
            );
        }
    }
}
