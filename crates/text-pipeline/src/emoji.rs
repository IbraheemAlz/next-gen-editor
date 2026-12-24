//! Issue #861 — which grapheme clusters are meant as colour emoji.
//!
//! Unicode gives most emoji characters one of two default looks (UTS #51):
//! `😀` is an emoji on its own, `❤` and `✔` are text symbols that become an
//! emoji only before U+FE0F. U+FE0E asks for the text look. A sequence (skin
//! tone, ZWJ family, flag, keycap) is one cluster and one emoji.

use icu_properties::CodePointSetData;
use icu_properties::props::{Emoji, EmojiPresentation};

const TEXT_STYLE: char = '\u{FE0E}';
const EMOJI_STYLE: char = '\u{FE0F}';
const KEYCAP: char = '\u{20E3}';

/// `true` when `cluster` (one grapheme cluster) is meant as a colour emoji.
pub fn emoji_presentation(cluster: &str) -> bool {
    let mut chars = cluster.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let second = chars.next();
    if second == Some(TEXT_STYLE) {
        return false;
    }
    let presents = CodePointSetData::new::<EmojiPresentation>();
    if cluster.chars().any(|c| presents.contains(c)) {
        return true;
    }
    /* A digit has the Emoji property only for its keycap. */
    second == Some(EMOJI_STYLE)
        && CodePointSetData::new::<Emoji>().contains(first)
        && (!first.is_ascii() || cluster.contains(KEYCAP))
}

/// A cheap test that rules [`emoji_presentation`] out for every cluster of
/// `text`: Latin and Arabic text never passes it. (UTF-8 lead bytes: every
/// default emoji is in U+2000..U+4000 or beyond U+FFFF; everything else needs
/// U+FE0F.)
pub fn may_hold_emoji(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.iter().enumerate().any(|(i, b)| match b {
        0xE2 => bytes.get(i + 1).is_some_and(|&n| n >= 0x8C),
        0xE3 | 0xF0 => true,
        0xEF => bytes[i..].starts_with(b"\xEF\xB8\x8F"),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_and_their_sequences_are_colour() {
        for cluster in [
            "\u{1F600}",
            "\u{231A}",                                    // watch
            "\u{2705}",                                    // white heavy check mark
            "\u{2764}\u{FE0F}",                            // red heart
            "\u{2764}\u{200D}\u{1F525}",                   // heart on fire, VS16 left out
            "\u{A9}\u{FE0F}",                              // copyright, emoji style
            "1\u{FE0F}\u{20E3}",                           // keycap
            "\u{1F44D}\u{1F3FD}",                          // thumbs up, medium skin
            "\u{261D}\u{1F3FB}",                           // index pointing up + skin
            "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}", // family
            "\u{1F1F8}\u{1F1E6}",                          // flag
            "\u{1F3F4}\u{E0067}\u{E0062}\u{E007F}",        // subdivision flag
        ] {
            assert!(emoji_presentation(cluster), "{cluster:?}");
            assert!(may_hold_emoji(cluster), "{cluster:?}");
        }
    }

    #[test]
    fn text_symbols_and_text_are_not() {
        for cluster in [
            "",
            "a",
            "1",
            "1\u{FE0F}",
            "1\u{20E3}",
            "#",
            "\u{A9}",
            "\u{2714}",
            "\u{2764}",
            "\u{2600}",
            "\u{1F600}\u{FE0E}",
            "\u{231A}\u{FE0E}",
            "\u{628}\u{64E}",
            "\u{4E2D}",
        ] {
            assert!(!emoji_presentation(cluster), "{cluster:?}");
        }
        for text in [
            "Plain, “quoted” – text… •",
            "نص عربيّ ٢٠٢٦",
            "\u{200D}\u{200F}",
        ] {
            assert!(!may_hold_emoji(text), "{text:?}");
        }
    }
}
