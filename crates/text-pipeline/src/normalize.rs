//! Issue #845 — Unicode decomposition for comparing text.
//!
//! Two spellings of the same letter must compare equal: `é` typed as one
//! character and as `e` + combining acute, `أ` and `ا` + hamza above, a
//! presentation form copied out of a PDF and the plain letter. The engine's
//! find reads its text through these two decompositions; nothing here ever
//! changes stored text. The tables are swash's, already linked for shaping.

use swash::text::Codepoint as _;

/// The full canonical decomposition (NFD) of `c`; `c` itself when it has
/// none. Marks come in canonical order for ONE character; a caller
/// decomposing a string orders the marks of neighbouring characters with
/// [`combining_class`].
pub fn canonical_decomposition(c: char) -> impl Iterator<Item = char> {
    c.decompose()
}

/// The full compatibility decomposition (NFKD) of `c`: a ligature's
/// letters, a presentation form's plain letter.
pub fn compatibility_decomposition(c: char) -> impl Iterator<Item = char> {
    c.decompose_compatible()
}

/// The canonical combining class of `c`: `0` for a base character, the
/// order of a mark after its base otherwise.
pub fn combining_class(c: char) -> u8 {
    c.combining_class()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nfd(c: char) -> String {
        canonical_decomposition(c).collect()
    }

    fn nfkd(c: char) -> String {
        compatibility_decomposition(c).collect()
    }

    /// A decomposition is FULL (`ḉ` = c + cedilla + acute, not ç + acute)
    /// and a character without one is itself.
    #[test]
    fn a_canonical_decomposition_goes_all_the_way_down() {
        assert_eq!(nfd('a'), "a");
        assert_eq!(nfd('é'), "e\u{301}");
        assert_eq!(nfd('\u{1E09}'), "c\u{327}\u{301}");
        assert_eq!(nfd('\u{1D5}'), "U\u{308}\u{304}");
        assert_eq!(nfd('أ'), "ا\u{654}");
        assert_eq!(nfd('إ'), "ا\u{655}");
        assert_eq!(nfd('آ'), "ا\u{653}");
        assert_eq!(nfd('ئ'), "ي\u{654}");
        assert_eq!(nfd('한'), "\u{1112}\u{1161}\u{11AB}");
        assert_eq!(nfd('ﻻ'), "ﻻ", "a presentation form is not canonical");
    }

    #[test]
    fn a_compatibility_decomposition_spells_ligatures_and_presentation_forms() {
        assert_eq!(nfkd('ﬃ'), "ffi");
        assert_eq!(nfkd('\u{FE8D}'), "ا");
        assert_eq!(nfkd('\u{FEFB}'), "لا");
        assert_eq!(nfkd('\u{FEF5}'), "لا\u{653}");
        assert_eq!(nfkd('\u{FDF2}'), "الله");
    }

    #[test]
    fn marks_have_an_order_and_letters_have_none() {
        assert_eq!(combining_class('ب'), 0);
        assert_eq!(combining_class('\u{64E}'), 30, "fatha");
        assert_eq!(combining_class('\u{651}'), 33, "shadda");
        assert_eq!(combining_class('\u{301}'), 230, "acute");
        assert_eq!(combining_class('\u{327}'), 202, "cedilla");
    }

    /// The tables answer for every scalar value there is, planes past the
    /// last assigned one included.
    #[test]
    fn every_character_has_an_answer() {
        for c in '\0'..=char::MAX {
            assert!(canonical_decomposition(c).next().is_some(), "{c:?}");
            assert!(compatibility_decomposition(c).next().is_some(), "{c:?}");
            let _ = combining_class(c);
        }
    }
}
