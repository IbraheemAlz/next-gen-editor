//! Issues #335 / #357 — how run-content elements that carry no text of
//! their own are encoded in [`crate::Paragraph::text`].
//!
//! The `.docx` reader maps each element onto one character (or, for the
//! elements with attributes, a U+FFFC anchor plus an
//! [`crate::InlineObject`]); layout gives it its meaning; the writer turns
//! it back into the element (never the raw character, which Word treats
//! differently).
//!
//! | element                  | text                     | layout                         |
//! |--------------------------|--------------------------|--------------------------------|
//! | `<w:softHyphen/>`        | U+00AD                   | invisible break opportunity; a |
//! |                          |                          | synthetic hyphen when broken   |
//! | `<w:noBreakHyphen/>`     | U+2011                   | a hyphen that never breaks     |
//! | `<w:cr/>`                | U+000D                   | a line break (like `<w:br/>`)  |
//! | `<w:sym/>`               | U+FFFC + `Symbol`        | the symbol's Unicode glyph     |
//! | `<w:ptab/>`              | U+FFFC + `PositionalTab` | an absolute-position tab       |
//! | `<w:dir>` … `</w:dir>`   | LRE / RLE … PDF          | a UAX #9 embedding             |
//! | `<w:bdo>` … `</w:bdo>`   | LRO / RLO … PDF          | a UAX #9 override              |

use crate::font_slots::FontHint;
use crate::{FontClass, SpanStyle};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use text_pipeline::SymbolFont;

/// U+00AD SOFT HYPHEN — `<w:softHyphen/>` (ECMA-376 §17.3.3.29): an
/// optional hyphenation point. Invisible while the line does not break
/// there; a line that breaks right after it ends with a drawn hyphen that
/// is not part of the text.
pub const SOFT_HYPHEN: char = '\u{00AD}';

/// U+2011 NON-BREAKING HYPHEN — `<w:noBreakHyphen/>` (ECMA-376
/// §17.3.3.18): renders as a hyphen and is never a break opportunity
/// (UAX #14 class GL).
pub const NON_BREAKING_HYPHEN: char = '\u{2011}';

/// `true` for [`SOFT_HYPHEN`] / [`NON_BREAKING_HYPHEN`] — the characters
/// the two hyphen elements are read into.
pub fn is_hyphen_character(ch: char) -> bool {
    ch == SOFT_HYPHEN || ch == NON_BREAKING_HYPHEN
}

/// U+000D CARRIAGE RETURN — `<w:cr/>` (ECMA-376 §17.3.3.4): a line break
/// inside the paragraph, laid out exactly like `<w:br/>` (U+2028) but kept
/// apart so a regenerated run writes the element it was read from.
pub const CARRIAGE_RETURN: char = '\u{000D}';

/// UAX #9 explicit formatting characters the `<w:dir>` / `<w:bdo>`
/// wrappers (ECMA-376 §17.3.2.8 / §17.3.2.3) become in the text: the
/// opening character at the wrapper's start, [`POP_DIRECTIONAL`] at its
/// end. Unicode BiDi resolution then applies the embedding / override
/// exactly; the writer turns each balanced pair back into its wrapper.
pub const LRE: char = '\u{202A}';
/// See [`LRE`] — `<w:dir w:val="rtl">`.
pub const RLE: char = '\u{202B}';
/// U+202C POP DIRECTIONAL FORMATTING — closes [`LRE`] / [`RLE`] /
/// [`LRO`] / [`RLO`].
pub const POP_DIRECTIONAL: char = '\u{202C}';
/// See [`LRE`] — `<w:bdo w:val="ltr">`.
pub const LRO: char = '\u{202D}';
/// See [`LRE`] — `<w:bdo w:val="rtl">`.
pub const RLO: char = '\u{202E}';

/// Issue #357 — which wrapper a bidi control character opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BidiWrapper {
    /// `<w:dir w:val="…">` — an embedding (LRE / RLE).
    Dir { rtl: bool },
    /// `<w:bdo w:val="…">` — an override (LRO / RLO).
    Bdo { rtl: bool },
}

impl BidiWrapper {
    /// The opening character of this wrapper.
    pub fn opener(self) -> char {
        match self {
            BidiWrapper::Dir { rtl: false } => LRE,
            BidiWrapper::Dir { rtl: true } => RLE,
            BidiWrapper::Bdo { rtl: false } => LRO,
            BidiWrapper::Bdo { rtl: true } => RLO,
        }
    }

    /// The wrapper an opening character stands for (`None` for anything
    /// else, [`POP_DIRECTIONAL`] included).
    pub fn of_opener(ch: char) -> Option<BidiWrapper> {
        match ch {
            LRE => Some(BidiWrapper::Dir { rtl: false }),
            RLE => Some(BidiWrapper::Dir { rtl: true }),
            LRO => Some(BidiWrapper::Bdo { rtl: false }),
            RLO => Some(BidiWrapper::Bdo { rtl: true }),
            _ => None,
        }
    }
}

/// `true` for the embedding / override controls the `<w:dir>` /
/// `<w:bdo>` wrappers are encoded with (openers and the pop).
pub fn is_bidi_wrapper_control(ch: char) -> bool {
    ch == POP_DIRECTIONAL || BidiWrapper::of_opener(ch).is_some()
}

/// Issue #357 — `w:alignment` of a `<w:ptab>` (ECMA-376 §17.18.71
/// `ST_PTabAlignment`): where the text after the tab is aligned.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PTabAlignment {
    /// The following text starts at the leading edge.
    #[default]
    Left,
    /// The following text is centred between the edges.
    Center,
    /// The following text ends at the trailing edge.
    Right,
}

/// Issue #357 — `w:relativeTo` of a `<w:ptab>` (§17.18.73
/// `ST_PTabRelativeTo`): which edges the alignment is measured between.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PTabRelativeTo {
    /// The page margins (the column box).
    #[default]
    Margin,
    /// The paragraph's indents.
    Indent,
}

/// Issue #357 — `w:leader` of a `<w:ptab>` (§17.18.72 `ST_PTabLeader`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PTabLeader {
    #[default]
    None,
    Dot,
    Hyphen,
    Underscore,
    MiddleDot,
}

impl PTabAlignment {
    pub fn parse(v: &str) -> Self {
        match v.trim() {
            "center" => PTabAlignment::Center,
            "right" => PTabAlignment::Right,
            _ => PTabAlignment::Left,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            PTabAlignment::Left => "left",
            PTabAlignment::Center => "center",
            PTabAlignment::Right => "right",
        }
    }
}

impl PTabRelativeTo {
    pub fn parse(v: &str) -> Self {
        match v.trim() {
            "indent" => PTabRelativeTo::Indent,
            _ => PTabRelativeTo::Margin,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            PTabRelativeTo::Margin => "margin",
            PTabRelativeTo::Indent => "indent",
        }
    }
}

impl PTabLeader {
    pub fn parse(v: &str) -> Self {
        match v.trim() {
            "dot" => PTabLeader::Dot,
            "hyphen" => PTabLeader::Hyphen,
            "underscore" => PTabLeader::Underscore,
            "middleDot" => PTabLeader::MiddleDot,
            _ => PTabLeader::None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            PTabLeader::None => "none",
            PTabLeader::Dot => "dot",
            PTabLeader::Hyphen => "hyphen",
            PTabLeader::Underscore => "underscore",
            PTabLeader::MiddleDot => "middleDot",
        }
    }
}

/// U+25A1 WHITE SQUARE — what a `<w:sym>` whose font and code have no
/// known Unicode equivalent draws: a visible stand-in instead of the
/// invisible missing glyph of a symbol face the editor does not ship.
pub const UNKNOWN_SYMBOL: char = '\u{25A1}';

/// Issue #357 — the character code of a `<w:sym w:char>` (hex; Word
/// writes the symbol-font private-use form `F0xx`, older producers the
/// bare byte `xx`). `None` when unparsable.
pub fn symbol_code(char_attr: &str) -> Option<u32> {
    u32::from_str_radix(char_attr.trim(), 16).ok()
}

/// Issue #357 — the Unicode character a `<w:sym w:font w:char>` draws:
/// the symbol font's Unicode equivalent of the code (issue #730 — ONE
/// table, `text_pipeline::symbol_fonts`: Symbol, Wingdings, Wingdings 2 and
/// 3, both the `F0xx` private-use form and the bare byte), the code itself
/// when it is an ordinary (non-private-use) character, else
/// [`UNKNOWN_SYMBOL`]. A symbol font's code page lives in U+F000..U+F0FF;
/// only the low byte selects the glyph.
pub fn symbol_char(font: &str, char_attr: &str) -> char {
    let Some(code) = symbol_code(char_attr) else {
        return UNKNOWN_SYMBOL;
    };
    SymbolFont::of_family(font)
        .and_then(|f| f.char_for_symbol_code(code))
        .or_else(|| {
            /* A real character (not the symbol-font private-use page):
            draw it as itself. */
            (!(0xE000..=0xF8FF).contains(&code))
                .then(|| char::from_u32(code))
                .flatten()
                .filter(|c| !c.is_control())
        })
        .unwrap_or(UNKNOWN_SYMBOL)
}

/// Issue #730 — `text`, a run of `style`, as a reader sees it: the
/// characters a symbol font stands for replaced by their Unicode
/// equivalent (U+F0B7 in Symbol reads `•`), every other run untouched
/// (borrowed). The stored text never changes — this is what the a11y
/// mirror and the clipboard's plain text carry.
///
/// The symbol font (Symbol, Wingdings, Wingdings 2 / 3) is the one the run's
/// OWN formatting names for each character (issue #415: `ascii` may be a text
/// face beside a symbol one in `hAnsi`), theme bindings left out (a symbol
/// face is never a theme font). A family only the paragraph style or the
/// document defaults name is not seen here — layout, which resolves the whole
/// cascade, maps those runs on its own.
pub fn displayed_run_text<'a>(style: Option<&SpanStyle>, text: &'a str) -> Cow<'a, str> {
    let font = |class| {
        let named = style.filter(|s| s.names_latin_family())?;
        let shown = named.resolve_font(None, class, None)?;
        SymbolFont::of_family(shown.family.display_name())
    };
    let hint = style.map_or(FontHint::None, SpanStyle::font_hint);
    let hinted = matches!(hint, FontHint::EastAsian { .. });
    match (font(FontClass::Latin), font(FontClass::HighAnsi)) {
        (None, None) => Cow::Borrowed(text),
        (Some(ascii), Some(h_ansi)) if ascii == h_ansi && !hinted => ascii.map_text(text),
        (ascii, h_ansi) => {
            let east_asia = match hinted {
                true => font(FontClass::EastAsian),
                false => h_ansi,
            };
            let read = |c| {
                let of_slot = match hint.class_of(c) {
                    FontClass::Latin => ascii,
                    FontClass::EastAsian => east_asia,
                    _ => h_ansi,
                };
                of_slot.and_then(|f| f.map_char(c)).unwrap_or(c)
            };
            Cow::Owned(text.chars().map(read).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_codes_map_to_unicode() {
        assert_eq!(symbol_char("Symbol", "F061"), 'α');
        assert_eq!(symbol_char("Symbol", "61"), 'α');
        assert_eq!(symbol_char("symbol", "F0B7"), '•');
        assert_eq!(symbol_char("Symbol", "F0E5"), '∑');
        /* Issue #730 — Word's bullet set in Wingdings, and the other two
        Wingdings faces. */
        assert_eq!(symbol_char("Wingdings", "F0FC"), '\u{2714}');
        assert_eq!(symbol_char("Wingdings", "F0D8"), '➢');
        assert_eq!(symbol_char("Wingdings", "F0A7"), '▪');
        assert_eq!(symbol_char("Wingdings", "A7"), '▪');
        assert_eq!(symbol_char("Wingdings", "F0F0"), '\u{21E8}');
        assert_eq!(symbol_char("Wingdings 3", "F070"), '▲');
        assert_ne!(symbol_char("Wingdings 2", "F052"), UNKNOWN_SYMBOL);
        /* Unknown code / font: the visible stand-in. */
        assert_eq!(symbol_char("Wingdings", "F0FF"), UNKNOWN_SYMBOL);
        assert_eq!(symbol_char("Webdings", "F061"), UNKNOWN_SYMBOL);
        assert_eq!(symbol_char("Symbol", "zz"), UNKNOWN_SYMBOL);
        /* A real character draws as itself. */
        assert_eq!(symbol_char("Arial", "2192"), '→');
    }

    /* Issue #730 — the text of a run set in a symbol font reads as its
    Unicode equivalent; the stored text is another matter (never touched). */
    #[test]
    fn a_symbol_font_run_displays_its_unicode_equivalent() {
        let in_font = |family: &str| SpanStyle {
            font_family: crate::FontFamily::from_display_name(family),
            ..SpanStyle::default()
        };
        let symbol = in_font("Symbol");
        assert_eq!(displayed_run_text(Some(&symbol), "\u{F0B7}"), "•");
        assert_eq!(
            displayed_run_text(Some(&in_font("Wingdings")), "\u{F0A7}"),
            "▪"
        );
        /* A bare ASCII code in the face is the glyph at that code. */
        assert_eq!(displayed_run_text(Some(&symbol), "ab"), "αβ");
        /* Other faces and unstyled text are untouched, and borrowed. */
        for style in [
            None,
            Some(&in_font("Courier New")),
            Some(&SpanStyle::default()),
        ] {
            assert!(matches!(
                displayed_run_text(style, "\u{F0B7} o"),
                Cow::Borrowed("\u{F0B7} o")
            ));
        }
        /* The unresolved-name slot (`raw_font_family`) counts too. */
        let raw = SpanStyle {
            raw_font_family: Some("Symbol".into()),
            ..SpanStyle::default()
        };
        assert_eq!(displayed_run_text(Some(&raw), "\u{F0B7}"), "•");
    }

    #[test]
    fn ptab_attributes_round_trip() {
        for a in [
            PTabAlignment::Left,
            PTabAlignment::Center,
            PTabAlignment::Right,
        ] {
            assert_eq!(PTabAlignment::parse(a.as_str()), a);
        }
        for r in [PTabRelativeTo::Margin, PTabRelativeTo::Indent] {
            assert_eq!(PTabRelativeTo::parse(r.as_str()), r);
        }
        for l in [
            PTabLeader::None,
            PTabLeader::Dot,
            PTabLeader::Hyphen,
            PTabLeader::Underscore,
            PTabLeader::MiddleDot,
        ] {
            assert_eq!(PTabLeader::parse(l.as_str()), l);
        }
    }

    #[test]
    fn bidi_wrapper_controls() {
        for w in [
            BidiWrapper::Dir { rtl: false },
            BidiWrapper::Dir { rtl: true },
            BidiWrapper::Bdo { rtl: false },
            BidiWrapper::Bdo { rtl: true },
        ] {
            assert_eq!(BidiWrapper::of_opener(w.opener()), Some(w));
            assert!(is_bidi_wrapper_control(w.opener()));
        }
        assert!(is_bidi_wrapper_control(POP_DIRECTIONAL));
        assert!(!is_bidi_wrapper_control('a'));
    }
}
