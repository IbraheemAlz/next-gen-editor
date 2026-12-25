//! Issue #1271 — where the letters of an Arabic word may be drawn out, and in
//! which order Word does it.
//!
//! Read from Word's own PDF (`tools/layout-compare`, `make_probes.py`,
//! `justify-arabic` and `justify-strokes`: 110 lines, most of them in Times New
//! Roman and Sakkal Majalla, under the three values of `w:jc`; the joints of
//! every word measured against the same word in a line nobody stretched). A
//! joint takes a stroke in its turn, all joints of a turn alike, and no turn
//! begins before the one in front of it is full (`layout`'s `kashida` holds the
//! measures):
//!
//! 1. where somebody typed a stroke;
//! 2. there again, and behind a seen or a sad, which are drawn out by their
//!    tails;
//! 3. in front of an alef or a dal, and of a heh, lam, kaf or beh a word ends
//!    with, together with the spaces;
//! 4. every other joint.
//!
//! What a joint gets for the letter in front of it comes on top of what it gets
//! for the one behind it. No joint in front of a seen or a sad that has a tail
//! to draw out ever opens, nor the one of a lam-alef.
//!
//! This is the pure-Unicode half: letters are told apart by `Joining_Type` and
//! `Joining_Group`, so every letter of the Arabic blocks has its turn.

use crate::script::{Script, script_of};
use icu_properties::CodePointMapData;
use icu_properties::props::{JoiningGroup, JoiningType};

/// U+0640, the stroke itself.
pub const TATWEEL: char = '\u{0640}';
/// Joins what stands around it, and is no letter to draw out.
const ZERO_WIDTH_JOINER: char = '\u{200D}';

/// When a joint is drawn out for the letter behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// With the spaces.
    Second,
    Third,
    Never,
}

/// The joint between two letters that join.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Joint {
    /// Somebody typed a stroke there: it grows ahead of all others.
    pub typed: bool,
    /// It is drawn out in the first turn: it stands behind a seen or a sad, or
    /// behind a typed stroke.
    pub first: bool,
    pub turn: Turn,
}

/// Coarse cursive-joining role of a character. Lets a caller walk a glyph run
/// while skipping combining marks and breaking the cursive chain on spaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinRole {
    /// A joining letter — `Joining_Type` Dual, Right, Left, or Join_Causing.
    Letter,
    /// A combining mark — `Joining_Type` Transparent; invisible to joining.
    /// A zero width joiner is as invisible: the letters around it are what a
    /// stroke stands between.
    Transparent,
    /// Breaks the cursive chain — space, punctuation, non-cursive script.
    NonJoining,
}

/// Classify a character's cursive-joining role from its `Joining_Type`.
pub fn join_role(c: char) -> JoinRole {
    match CodePointMapData::<JoiningType>::new().get(c) {
        _ if c == ZERO_WIDTH_JOINER => JoinRole::Transparent,
        JoiningType::Transparent => JoinRole::Transparent,
        JoiningType::NonJoining => JoinRole::NonJoining,
        _ => JoinRole::Letter,
    }
}

/// The letters `before` and `after`, one behind the other in reading order,
/// join: `before` has a form that goes on, `after` one that comes from it.
pub fn joins(before: char, after: char) -> bool {
    let of = |c| CodePointMapData::<JoiningType>::new().get(c);
    let goes_on = matches!(
        of(before),
        JoiningType::DualJoining | JoiningType::LeftJoining | JoiningType::JoinCausing
    );
    let comes_on = matches!(
        of(after),
        JoiningType::DualJoining | JoiningType::RightJoining | JoiningType::JoinCausing
    );
    goes_on && comes_on
}

/// U+0710 SYRIAC LETTER ALAPH: its shape goes by the letter in front of it, one
/// that does not join to it too, and the shaper does not mark that.
pub(crate) const ALAPH: char = '\u{0710}';

/// Issue #1293 — the first letter of `text` behind the byte `border`, when it
/// joins the last one in front of it: the two are drawn in sight of each other,
/// also out of two shaping buffers ([`crate::ShapeContext`]). Joining looks
/// through the marks between them.
pub fn joined_across(text: &str, border: usize) -> Option<usize> {
    let data = CodePointMapData::<JoiningType>::new();
    let seen = |&(_, c): &(usize, char)| data.get(c) != JoiningType::Transparent;
    let (_, in_front) = text[..border].char_indices().rfind(seen)?;
    let (at, behind) = text[border..].char_indices().find(seen)?;
    (joins(in_front, behind) || behind == ALAPH).then_some(border + at)
}

/// The joint between `before` and `after`; `None` when there is none, or none
/// that may be drawn out. `goes_on`: `after` joins a letter behind it.
///
/// Issue #700 — a lam and the alef behind it are the obligatory ligature
/// (`لا`, `لأ`, `لإ`, `لآ`), whether a face draws one glyph or, like Amiri, two
/// that are designed to meet.
pub fn joint(before: char, after: char, goes_on: bool) -> Option<Joint> {
    let arabic = |c| c == TATWEEL || script_of(c) == Script::Arabic;
    if !joins(before, after) || !arabic(before) || !arabic(after) || after == TATWEEL {
        return None;
    }
    let group = |c| CodePointMapData::<JoiningGroup>::new().get(c);
    let (from, to) = (group(before), group(after));
    if from == JoiningGroup::Lam && to == JoiningGroup::Alef {
        return None;
    }
    let has_tail = |g| matches!(g, JoiningGroup::Seen | JoiningGroup::Sad);
    let turn = match to {
        _ if goes_on && has_tail(to) => Turn::Never,
        JoiningGroup::Alef
        | JoiningGroup::Dal
        | JoiningGroup::TehMarbuta
        | JoiningGroup::TehMarbutaGoal => Turn::Second,
        JoiningGroup::Heh
        | JoiningGroup::HehGoal
        | JoiningGroup::KnottedHeh
        | JoiningGroup::Lam
        | JoiningGroup::Kaf
        | JoiningGroup::SwashKaf
        | JoiningGroup::Gaf
        | JoiningGroup::Beh
            if !goes_on =>
        {
            Turn::Second
        }
        _ => Turn::Third,
    };
    let typed = before == TATWEEL;
    Some(Joint {
        typed,
        first: typed || has_tail(from),
        turn,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(word: &str, i: usize) -> Option<Joint> {
        let letters: Vec<char> = word.chars().collect();
        let goes_on = letters
            .get(i + 2)
            .is_some_and(|&next| joins(letters[i + 1], next));
        joint(letters[i], letters[i + 1], goes_on)
    }

    fn behind(typed: bool, first: bool, turn: Turn) -> Option<Joint> {
        Some(Joint { typed, first, turn })
    }

    fn plain(turn: Turn) -> Option<Joint> {
        behind(false, false, turn)
    }

    fn tail(turn: Turn) -> Option<Joint> {
        behind(false, true, turn)
    }

    #[test]
    fn join_roles() {
        assert_eq!(join_role('ب'), JoinRole::Letter);
        assert_eq!(join_role(' '), JoinRole::NonJoining);
        assert_eq!(join_role('\u{064E}'), JoinRole::Transparent); // fatha
        assert_eq!(join_role(ZERO_WIDTH_JOINER), JoinRole::Transparent);
    }

    /// The words and the turns are those of Word's PDF.
    #[test]
    fn every_joint_has_the_turn_word_gives_it() {
        for (word, i, want) in [
            ("سبب", 0, tail(Turn::Third)),
            ("خمسة", 2, tail(Turn::Second)),
            ("ينشأ", 2, tail(Turn::Second)),
            ("نصى", 1, tail(Turn::Third)),
            ("ضرر", 0, tail(Turn::Third)),
            ("ينشأ", 1, plain(Turn::Never)),
            ("نقص", 1, plain(Turn::Third)),
            ("ثانيها", 0, plain(Turn::Second)),
            ("عقد", 1, plain(Turn::Second)),
            ("تنفيذ", 3, plain(Turn::Second)),
            ("مدة", 0, plain(Turn::Second)),
            ("لغة", 1, plain(Turn::Second)),
            ("منه", 1, plain(Turn::Second)),
            ("جهة", 0, plain(Turn::Third)),
            ("حل", 0, plain(Turn::Second)),
            ("لك", 0, plain(Turn::Second)),
            ("يتب", 1, plain(Turn::Second)),
            ("بيت", 1, plain(Turn::Second)),
            ("يتم", 0, plain(Turn::Third)),
            ("من", 0, plain(Turn::Third)),
            ("عقد", 0, plain(Turn::Third)),
            ("نجلي", 2, plain(Turn::Third)),
            /* `justify-strokes`: the last letters of the family, and those that
            wait although they end a word. */
            ("بگ", 0, plain(Turn::Second)),
            ("بک", 0, plain(Turn::Second)),
            ("حبيب", 2, plain(Turn::Second)),
            ("نبيذ", 2, plain(Turn::Second)),
            ("بأ", 0, plain(Turn::Second)),
            ("محيط", 2, plain(Turn::Third)),
            ("عميق", 2, plain(Turn::Third)),
            ("لطيف", 2, plain(Turn::Third)),
            ("كبير", 2, plain(Turn::Third)),
            ("ثمين", 2, plain(Turn::Third)),
            ("كريم", 2, plain(Turn::Third)),
            ("فتى", 1, plain(Turn::Third)),
        ] {
            assert_eq!(at(word, i), want, "{word}, joint {i}");
        }
    }

    /// Issue #704 — every letter of a family has its turn, not one of them.
    #[test]
    fn a_letter_goes_with_its_family() {
        for seen in "سشصضڛڜڝڞۺۻݜ".chars() {
            assert!(joint(seen, 'ب', false).unwrap().first, "{seen}");
        }
        for other in "طظثبلعفقكمنهي".chars() {
            assert!(!joint(other, 'ب', false).unwrap().first, "{other}");
        }
        for alef in "اأإآٱ".chars() {
            assert_eq!(
                joint('ب', alef, false).unwrap().turn,
                Turn::Second,
                "{alef}"
            );
        }
    }

    #[test]
    fn nothing_opens_behind_a_letter_that_does_not_go_on() {
        for c in "ادذرزو".chars() {
            assert_eq!(joint(c, 'ب', false), None, "{c}");
        }
        assert_eq!(joint('a', 'b', false), None);
        assert_eq!(joint('ب', ' ', false), None);
    }

    /// Issue #700 — never between the lam and the alef of a lam-alef,
    /// whatever alef follows; a lam before any other letter still opens.
    #[test]
    fn no_joint_inside_lam_alef() {
        for alef in ['\u{0627}', '\u{0623}', '\u{0625}', '\u{0622}', '\u{0671}'] {
            assert_eq!(joint('ل', alef, false), None, "U+{:04X}", alef as u32);
        }
        /* An extended lam (U+06B5, lam with small v) is a lam too. */
        assert_eq!(joint('\u{06B5}', 'ا', false), None);
        assert!(joint('ل', 'م', true).is_some());
        assert!(joint('ب', 'ا', false).is_some());
    }

    /// A typed stroke is one place, not one in front of it and one behind.
    #[test]
    fn a_typed_stroke_is_drawn_out_once() {
        assert_eq!(joint('ب', TATWEEL, true), None);
        assert_eq!(joint(TATWEEL, 'ب', false), behind(true, true, Turn::Second));
        assert_eq!(joint(TATWEEL, TATWEEL, true), None);
    }

    /// Only Arabic letters have strokes: Mongolian letters join as well.
    #[test]
    fn other_scripts_keep_their_letters() {
        assert!(joins('\u{1820}', '\u{1821}'));
        assert_eq!(joint('\u{1820}', '\u{1821}', false), None);
    }
}
