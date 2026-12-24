//! Issue #776 — how far back ONE Backspace deletes.
//!
//! A caret steps whole UAX #29 grapheme clusters (`Paragraph::prev_offset` /
//! `next_offset`), and so does a forward Delete. A Backspace is finer: with
//! the caret right after a letter and its combining marks it deletes only
//! the LAST mark — one code point — so a wrong haraka is fixed without
//! retyping its letter. Word for the web and Google Docs agree (oracle row
//! J4, 2026-12-23: `كَتَبَ` + Backspace is `كَتَب`, a second one `كَتَ`). It
//! holds for every combining mark (Unicode general category `Mn` / `Me`):
//! Arabic harakat — after shadda + fatha the first press removes the
//! fatha, the next the shadda — Hebrew points, decomposed Latin accents,
//! Thai tone marks.
//!
//! Issue #811 — so does an invisible JOINING character: a `U+200C` ZWNJ
//! (Persian Shift+Space, `می‌خواهم`) or a `U+200D` ZWJ right before the
//! caret goes alone and leaves its letter. Both are keys the user pressed,
//! with a visible effect on the letters around them (Word for the web,
//! 2026-12-24: `می` + ZWNJ + Backspace is `می`, `به` + ZWJ + Backspace is
//! `به`). Only the ZWJ between two emoji is part of one symbol.
//!
//! What a reader sees as ONE symbol is never taken apart, and goes whole
//! as before:
//!
//! - an emoji with whatever modifies it (a ZWJ sequence, a skin tone, a
//!   variation selector, a flag, a keycap `1️⃣`): its base is a pictograph,
//!   or its last mark is the enclosing keycap;
//! - a character with an INVISIBLE mark (`Default_Ignorable_Code_Point`: a
//!   variation selector on an ideograph or a Mongolian letter, the
//!   combining grapheme joiner; never a ZWNJ / ZWJ, above) — removing only
//!   that would look like a key press that did nothing; it goes together
//!   with what it follows;
//! - Hangul jamo, a conjunct, CR LF: no combining mark at the end;
//! - an inline object's `U+FFFC` sentinel.
//!
//! Two letters (a lam-alef, however the face draws it) are two clusters
//! already: Backspace removes the alef.

use crate::text_input::OBJECT_SENTINEL;
use icu_properties::props::{DefaultIgnorableCodePoint, ExtendedPictographic, GeneralCategory};
use icu_properties::{CodePointMapData, CodePointSetData};

/// `U+20E3` COMBINING ENCLOSING KEYCAP: the visible half of a keycap emoji,
/// one symbol with the digit under it.
const KEYCAP: char = '\u{20E3}';

const ZWNJ: char = '\u{200C}';
const ZWJ: char = '\u{200D}';

/// A combining mark: nonspacing (`Mn`) or enclosing (`Me`).
fn is_combining_mark(c: char) -> bool {
    matches!(
        CodePointMapData::<GeneralCategory>::new().get(c),
        GeneralCategory::NonspacingMark | GeneralCategory::EnclosingMark
    )
}

/// The byte of the grapheme cluster `cluster` a Backspace right behind it
/// deletes from: the start of its trailing joiner or of its last combining
/// mark (module docs), else `0` — the whole cluster. `next` is the
/// character behind the caret: a ZWJ in front of an emoji joins it to the
/// one before (a caret stop never lies there, an explicit offset may).
pub(crate) fn backspace_start(cluster: &str, next: Option<char>) -> usize {
    let emoji = CodePointSetData::new::<ExtendedPictographic>();
    let invisible = CodePointSetData::new::<DefaultIgnorableCodePoint>();
    let Some(base) = cluster.chars().next() else {
        return 0;
    };
    let last = cluster
        .char_indices()
        .rev()
        .find(|&(_, c)| matches!(c, ZWNJ | ZWJ) || !invisible.contains(c));
    match last {
        Some((_, ZWJ)) if emoji.contains(base) && next.is_some_and(|n| emoji.contains(n)) => 0,
        Some((at, ZWNJ | ZWJ)) => at,
        _ if base == OBJECT_SENTINEL || emoji.contains(base) => 0,
        Some((at, c)) if c != KEYCAP && is_combining_mark(c) => at,
        _ => 0,
    }
}
