//! Issue #861 — which characters a reader would MISS if no glyph drew them.
//!
//! A face answers a character it does not map with glyph 0 (`.notdef`),
//! which no painter draws. For most characters that is a hole in the text;
//! for some it is right: a control (the FORM FEED of a page break), white
//! space, the U+FFFC anchor of an inline object (the object paints itself)
//! and Unicode's Default_Ignorable_Code_Points (zero-width joiners,
//! variation selectors, bidi controls, the soft hyphen, a BOM) draw nothing
//! in any face. [`needs_glyph`] is the ONE place that tells them apart: the
//! glyph fallback of the line composer (`layout::glyph_fallback`) gives
//! every other character a glyph, and the PDF export warns about exactly
//! the ones it could not show.

use icu_properties::CodePointSetData;
use icu_properties::props::DefaultIgnorableCodePoint;

/// `true` when `c` is meant to be SEEN: a face that does not map it leaves
/// a hole in the text (module docs).
pub fn needs_glyph(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_graphic();
    }
    !(c.is_control()
        || c.is_whitespace()
        /* Interlinear annotation marks and the object anchor: format
        characters that are not Default_Ignorable. */
        || matches!(c, '\u{FFF9}'..='\u{FFFC}')
        || CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_needs_a_glyph() {
        for c in [
            'a',
            '0',
            '#',
            '\u{0628}',  // beh
            '\u{064E}',  // fatha
            '\u{06DD}',  // end of ayah: a format character that paints
            '\u{0E01}',  // Thai
            '\u{4E2D}',  // Han
            '\u{2714}',  // check mark
            '\u{1F600}', // emoji
            '\u{20E3}',  // enclosing keycap
            '\u{F0B7}',  // private use
            '\u{25A1}',
        ] {
            assert!(needs_glyph(c), "U+{:04X}", c as u32);
        }
    }

    #[test]
    fn invisible_characters_never_ask_for_one() {
        for c in [
            ' ',
            '\t',
            '\u{000C}', // form feed (page break)
            '\r',
            '\u{0085}',
            '\u{00A0}',
            '\u{00AD}', // soft hyphen
            '\u{034F}', // combining grapheme joiner
            '\u{061C}', // Arabic letter mark
            '\u{2003}',
            '\u{200B}',
            '\u{200C}', // ZWNJ
            '\u{200D}', // ZWJ
            '\u{200E}',
            '\u{200F}',
            '\u{2028}',
            '\u{2029}',
            '\u{202A}',
            '\u{202E}',
            '\u{2060}',
            '\u{2066}',
            '\u{2069}',
            '\u{3000}',
            '\u{FE0E}', // text presentation
            '\u{FE0F}', // emoji presentation
            '\u{FEFF}',
            '\u{FFFC}',
            '\u{E0067}', // tag letter of a subdivision flag
            '\u{E007F}',
        ] {
            assert!(!needs_glyph(c), "U+{:04X}", c as u32);
        }
    }
}
