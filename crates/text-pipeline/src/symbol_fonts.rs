//! Issue #730 — the Unicode equivalents of Word's symbol fonts.
//!
//! Word draws its default bullet as `lvlText` U+F0B7 in the **Symbol** font,
//! a check box as U+F0A8 in **Wingdings**, a `<w:sym w:font="Wingdings"
//! w:char="F0FC"/>` as a tick. Those are private-use code points (or bare
//! 8-bit codes) that mean something only THROUGH the symbol font's own code
//! page; the editor ships no such face (they are proprietary), so the glyph
//! resolved to nothing and every Word-authored bulleted list showed no
//! marker. This module is the ONE table that says which Unicode character a
//! symbol-font code stands for; every consumer that resolves a glyph or
//! reads text (list markers, `<w:sym>`, runs set in the face) asks it, and
//! the stored text never changes (the `.docx` round trip is byte-identical).
//!
//! ## Code forms
//!
//! A symbol font's code page is 0x20..=0xFF. Word stores a code either as
//! the private-use character `U+F000 + code` (what Insert Symbol, bullets
//! and `<w:sym w:char>` write) or as the bare character `U+0020..=U+00FF`
//! in a run whose font is the symbol face (older producers, and
//! `<w:sym w:char="B7">`). Both forms select the same entry; only the low
//! byte matters.
//!
//! ## Faces
//!
//! [`SymbolFont`] is recognised by [`family_key`] (case / quote / separator
//! insensitive: `Symbol`, `WINGDINGS`, `wingdings-2`, `Wingdings 3`).
//!
//! ## Sources
//!
//! - **Symbol**: Adobe's Symbol-encoding table published by Unicode
//!   (`unicode.org/Public/MAPPINGS/VENDORS/ADOBE/symbol.txt`). Its few
//!   corporate-use pieces (the radical / arrow / bracket extenders, the
//!   serif and sans copyright signs) are replaced by the characters Unicode
//!   has since encoded for them (U+239B.. bracket pieces, U+23D0, U+23AF,
//!   U+00A9 / U+00AE / U+2122, U+203E), and the four entries that file maps
//!   to compatibility duplicates read as the canonical letters (space,
//!   Greek Delta and Omega, fraction slash).
//! - **Wingdings, Wingdings 2, Wingdings 3**: the glyph-to-character
//!   correspondence of "Status of encoding of Wingdings and Webdings
//!   Symbols", Unicode L2/12-368 = ISO/IEC JTC1/SC2/WG2 N4384 (2012), the
//!   frozen repertoire of Unicode 7.0. Code points 0x7F and 0xFF (and the
//!   one glyph not encoded for trademark reasons) have no entry.
//! - **Word's bullet set** ([`WINGDINGS_BULLETS`]): the Unicode encoding
//!   of some Wingdings bullets is a recent or astral code point no common
//!   font draws (Wingdings `l` = U+26AB, `§` neighbours = U+1F78E) while an
//!   older, widely available character has the same shape. For the bullets
//!   Word's own bullet gallery offers, that character wins, so the marker
//!   draws from the faces the editor already ships.
//!
//! Webdings is not covered (Word has no bullet in it); an unknown face maps
//! nothing.

use std::borrow::Cow;

use crate::substitution::family_key;

/// A symbol font whose code page this module maps to Unicode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolFont {
    Symbol,
    Wingdings,
    Wingdings2,
    Wingdings3,
}

impl SymbolFont {
    /// The symbol font a family name stands for (`None` for every other
    /// face, a Webdings included). Matched through [`family_key`], so a
    /// document's `"Wingdings 2"` and the engine's slugged id
    /// `wingdings-2` are the same family.
    pub fn of_family(name: &str) -> Option<SymbolFont> {
        /* Layout asks this for EVERY named piece of a document (Word names
        Calibri on nearly every run), so the common "no" answer must not
        allocate: only a name that starts like a symbol face is keyed. */
        let bare = name.trim().trim_matches(['"', '\'']).trim_start();
        let starts = |prefix: &str| {
            bare.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        };
        if !starts("symbol") && !starts("wingdings") {
            return None;
        }
        match family_key(name).as_str() {
            "symbol" => Some(SymbolFont::Symbol),
            "wingdings" => Some(SymbolFont::Wingdings),
            "wingdings-2" | "wingdings2" => Some(SymbolFont::Wingdings2),
            "wingdings-3" | "wingdings3" => Some(SymbolFont::Wingdings3),
            _ => None,
        }
    }

    fn table(self) -> &'static [u32; 224] {
        match self {
            SymbolFont::Symbol => &SYMBOL,
            SymbolFont::Wingdings => &WINGDINGS,
            SymbolFont::Wingdings2 => &WINGDINGS_2,
            SymbolFont::Wingdings3 => &WINGDINGS_3,
        }
    }

    /// The Unicode character the font's code `code` (0x20..=0xFF) stands
    /// for; `None` for a code outside the page or one with no equivalent.
    pub fn char_for_code(self, code: u8) -> Option<char> {
        let i = usize::from(code.checked_sub(0x20)?);
        if self == SymbolFont::Wingdings
            && let Some((_, ch)) = WINGDINGS_BULLETS.iter().find(|(c, _)| *c == code)
        {
            return Some(*ch);
        }
        match self.table()[i] {
            0 => None,
            u => char::from_u32(u),
        }
    }

    /// The Unicode character a TEXT character `ch` stands for in this
    /// font: `ch` is the code as `U+F020..=U+F0FF` or as the bare
    /// `U+0020..=U+00FF`. `None` when `ch` is neither form, has no
    /// equivalent, or already IS its equivalent (a space, a digit) — the
    /// answer is "the text changes", so an unchanged character is `None`.
    /// U+00A0 and U+00AD stay what they are in text (a no-break space and a
    /// soft hyphen are not Symbol's Euro sign and up-arrow); a
    /// `<w:sym w:char="A0">` names the code explicitly and goes through
    /// [`Self::char_for_symbol_code`].
    pub fn map_char(self, ch: char) -> Option<char> {
        let u = u32::from(ch);
        let code = match u {
            0xF020..=0xF0FF => u - 0xF000,
            0xA0 | 0xAD => return None,
            0x20..=0xFF => u,
            _ => return None,
        };
        self.char_for_code(code as u8).filter(|m| *m != ch)
    }

    /// The Unicode character a `<w:sym w:char>` code stands for: the
    /// private-use form `F0xx` or the bare byte (`<= 0xFF`), low byte
    /// selecting the entry. `None` outside both forms or when the font
    /// has no equivalent.
    pub fn char_for_symbol_code(self, code: u32) -> Option<char> {
        if !((0xF000..=0xF0FF).contains(&code) || code <= 0xFF) {
            return None;
        }
        self.char_for_code((code & 0xFF) as u8)
    }

    /// `text` as a reader sees it when it is set in this font: every
    /// character [`Self::map_char`] maps is replaced, the rest stays.
    /// Borrowed when nothing changes (the common case).
    pub fn map_text(self, text: &str) -> Cow<'_, str> {
        if !text.chars().any(|c| self.map_char(c).is_some()) {
            return Cow::Borrowed(text);
        }
        Cow::Owned(
            text.chars()
                .map(|c| self.map_char(c).unwrap_or(c))
                .collect(),
        )
    }
}

/// [`SymbolFont::map_text`] for a family NAME: `text` unchanged when the
/// family is not a symbol font.
pub fn map_symbol_text<'a>(family: &str, text: &'a str) -> Cow<'a, str> {
    match SymbolFont::of_family(family) {
        Some(font) => font.map_text(text),
        None => Cow::Borrowed(text),
    }
}

/// The Wingdings bullets Word's bullet gallery offers, as the widely
/// available character that has their shape instead of the (newer / astral)
/// one Unicode encoded them as. Consulted before the Wingdings table, so
/// the table itself stays the Unicode correspondence verbatim. `(code,
/// character)`; each row's comment names what the table says.
pub const WINGDINGS_BULLETS: [(u8, char); 10] = [
    (0x6C, '\u{25CF}'), // `l`: ● black circle (table: U+26AB medium black circle)
    (0x6E, '\u{25A0}'), // `n`: ■ black square (table: U+25FC black medium square)
    (0x6F, '\u{25A1}'), // `o`: □ white square (table: U+1F78F medium white square)
    (0xA8, '\u{25FB}'), // `¨`: ◻ white medium square (table: U+1F78E light white square)
    (0xD8, '\u{27A2}'), // `Ø`: ➢ arrowhead (table: U+2B9A equilateral arrowhead)
    (0xE8, '\u{2794}'), // `è`: ➔ arrow (table: U+1F87A wide-headed heavy barb arrow)
    (0xFB, '\u{2718}'), // `û`: ✘ heavy ballot X (table: U+1F5F6 ballot bold script X)
    (0xFC, '\u{2714}'), // `ü`: ✔ heavy check mark (table: U+2713 check mark)
    (0xFD, '\u{2612}'), // `ý`: ☒ ballot box with X (table: U+1F5F7)
    (0xFE, '\u{2611}'), // `þ`: ☑ ballot box with check (table: U+1F5F9)
];

/* ------------------------------------------------------------ tables --- */

/// The Symbol font (Adobe Symbol encoding), indexed by `code - 0x20`; `0` = no Unicode equivalent.
static SYMBOL: [u32; 224] = [
    0x0020, 0x0021, 0x2200, 0x0023, 0x2203, 0x0025, 0x0026, 0x220B, // 0x20
    0x0028, 0x0029, 0x2217, 0x002B, 0x002C, 0x2212, 0x002E, 0x002F, // 0x28
    0x0030, 0x0031, 0x0032, 0x0033, 0x0034, 0x0035, 0x0036, 0x0037, // 0x30
    0x0038, 0x0039, 0x003A, 0x003B, 0x003C, 0x003D, 0x003E, 0x003F, // 0x38
    0x2245, 0x0391, 0x0392, 0x03A7, 0x0394, 0x0395, 0x03A6, 0x0393, // 0x40
    0x0397, 0x0399, 0x03D1, 0x039A, 0x039B, 0x039C, 0x039D, 0x039F, // 0x48
    0x03A0, 0x0398, 0x03A1, 0x03A3, 0x03A4, 0x03A5, 0x03C2, 0x03A9, // 0x50
    0x039E, 0x03A8, 0x0396, 0x005B, 0x2234, 0x005D, 0x22A5, 0x005F, // 0x58
    0x203E, 0x03B1, 0x03B2, 0x03C7, 0x03B4, 0x03B5, 0x03C6, 0x03B3, // 0x60
    0x03B7, 0x03B9, 0x03D5, 0x03BA, 0x03BB, 0x03BC, 0x03BD, 0x03BF, // 0x68
    0x03C0, 0x03B8, 0x03C1, 0x03C3, 0x03C4, 0x03C5, 0x03D6, 0x03C9, // 0x70
    0x03BE, 0x03C8, 0x03B6, 0x007B, 0x007C, 0x007D, 0x223C, 0x0000, // 0x78
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, // 0x80
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, // 0x88
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, // 0x90
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, // 0x98
    0x20AC, 0x03D2, 0x2032, 0x2264, 0x2044, 0x221E, 0x0192, 0x2663, // 0xA0
    0x2666, 0x2665, 0x2660, 0x2194, 0x2190, 0x2191, 0x2192, 0x2193, // 0xA8
    0x00B0, 0x00B1, 0x2033, 0x2265, 0x00D7, 0x221D, 0x2202, 0x2022, // 0xB0
    0x00F7, 0x2260, 0x2261, 0x2248, 0x2026, 0x23D0, 0x23AF, 0x21B5, // 0xB8
    0x2135, 0x2111, 0x211C, 0x2118, 0x2297, 0x2295, 0x2205, 0x2229, // 0xC0
    0x222A, 0x2283, 0x2287, 0x2284, 0x2282, 0x2286, 0x2208, 0x2209, // 0xC8
    0x2220, 0x2207, 0x00AE, 0x00A9, 0x2122, 0x220F, 0x221A, 0x22C5, // 0xD0
    0x00AC, 0x2227, 0x2228, 0x21D4, 0x21D0, 0x21D1, 0x21D2, 0x21D3, // 0xD8
    0x25CA, 0x2329, 0x00AE, 0x00A9, 0x2122, 0x2211, 0x239B, 0x239C, // 0xE0
    0x239D, 0x23A1, 0x23A2, 0x23A3, 0x23A7, 0x23A8, 0x23A9, 0x23AA, // 0xE8
    0x0000, 0x232A, 0x222B, 0x2320, 0x23AE, 0x2321, 0x239E, 0x239F, // 0xF0
    0x23A0, 0x23A4, 0x23A5, 0x23A6, 0x23AB, 0x23AC, 0x23AD, 0x0000, // 0xF8
];

/// The Wingdings font (Unicode L2/12-368 correspondence), indexed by `code - 0x20`; `0` = none.
static WINGDINGS: [u32; 224] = [
    0x0000, 0x1F589, 0x2702, 0x2701, 0x1F453, 0x1F56D, 0x1F56E, 0x1F56F, // 0x20
    0x1F57F, 0x2706, 0x1F582, 0x1F583, 0x1F4EA, 0x1F4EB, 0x1F4EC, 0x1F4ED, // 0x28
    0x1F5C0, 0x1F5C1, 0x1F5CE, 0x1F5CF, 0x1F5D0, 0x1F5C4, 0x23F3, 0x1F5AE, // 0x30
    0x1F5B0, 0x1F5B2, 0x1F5B3, 0x1F5B4, 0x1F5AB, 0x1F5AC, 0x2707, 0x270D, // 0x38
    0x1F58E, 0x270C, 0x1F58F, 0x1F44D, 0x1F44E, 0x261C, 0x261E, 0x261D, // 0x40
    0x1F597, 0x1F590, 0x263A, 0x1F610, 0x2639, 0x1F4A3, 0x1F571, 0x1F3F3, // 0x48
    0x1F3F1, 0x2708, 0x263C, 0x1F322, 0x2744, 0x1F546, 0x271E, 0x1F548, // 0x50
    0x2720, 0x2721, 0x262A, 0x262F, 0x1F549, 0x2638, 0x2648, 0x2649, // 0x58
    0x264A, 0x264B, 0x264C, 0x264D, 0x264E, 0x264F, 0x2650, 0x2651, // 0x60
    0x2652, 0x2653, 0x1F670, 0x1F675, 0x26AB, 0x1F53E, 0x25FC, 0x1F78F, // 0x68
    0x1F790, 0x2751, 0x2752, 0x1F79F, 0x29EB, 0x25C6, 0x2756, 0x1F799, // 0x70
    0x2327, 0x2BB9, 0x2318, 0x1F3F5, 0x1F3F6, 0x1F676, 0x1F677, 0x0000, // 0x78
    0x1F10B, 0x2780, 0x2781, 0x2782, 0x2783, 0x2784, 0x2785, 0x2786, // 0x80
    0x2787, 0x2788, 0x2789, 0x1F10C, 0x278A, 0x278B, 0x278C, 0x278D, // 0x88
    0x278E, 0x278F, 0x2790, 0x2791, 0x2792, 0x2793, 0x1F662, 0x1F660, // 0x90
    0x1F661, 0x1F663, 0x1F65E, 0x1F65C, 0x1F65D, 0x1F65F, 0x2219, 0x2022, // 0x98
    0x2B1D, 0x2B58, 0x1F786, 0x1F788, 0x1F78A, 0x1F78B, 0x1F53F, 0x25AA, // 0xA0
    0x1F78E, 0x1F7C1, 0x1F7C5, 0x2605, 0x1F7CB, 0x1F7CF, 0x1F7D3, 0x1F7D1, // 0xA8
    0x2BD0, 0x2316, 0x2BCE, 0x2BCF, 0x2BD1, 0x272A, 0x2730, 0x1F550, // 0xB0
    0x1F551, 0x1F552, 0x1F553, 0x1F554, 0x1F555, 0x1F556, 0x1F557, 0x1F558, // 0xB8
    0x1F559, 0x1F55A, 0x1F55B, 0x2BB0, 0x2BB1, 0x2BB2, 0x2BB3, 0x2BB4, // 0xC0
    0x2BB5, 0x2BB6, 0x2BB7, 0x1F66A, 0x1F66B, 0x1F655, 0x1F654, 0x1F657, // 0xC8
    0x1F656, 0x1F650, 0x1F651, 0x1F652, 0x1F653, 0x232B, 0x2326, 0x2B98, // 0xD0
    0x2B9A, 0x2B99, 0x2B9B, 0x2B88, 0x2B8A, 0x2B89, 0x2B8B, 0x1F868, // 0xD8
    0x1F86A, 0x1F869, 0x1F86B, 0x1F86C, 0x1F86D, 0x1F86F, 0x1F86E, 0x1F878, // 0xE0
    0x1F87A, 0x1F879, 0x1F87B, 0x1F87C, 0x1F87D, 0x1F87F, 0x1F87E, 0x21E6, // 0xE8
    0x21E8, 0x21E7, 0x21E9, 0x2B04, 0x21F3, 0x2B01, 0x2B00, 0x2B03, // 0xF0
    0x2B02, 0x1F8AC, 0x1F8AD, 0x1F5F6, 0x2713, 0x1F5F7, 0x1F5F9, 0x0000, // 0xF8
];

/// The Wingdings 2 font (Unicode L2/12-368 correspondence), indexed by `code - 0x20`; `0` = none.
static WINGDINGS_2: [u32; 224] = [
    0x0000, 0x1F58A, 0x1F58B, 0x1F58C, 0x1F58D, 0x2704, 0x2700, 0x1F57E, // 0x20
    0x1F57D, 0x1F5C5, 0x1F5C6, 0x1F5C7, 0x1F5C8, 0x1F5C9, 0x1F5CA, 0x1F5CB, // 0x28
    0x1F5CC, 0x1F5CD, 0x1F4CB, 0x1F5D1, 0x1F5D4, 0x1F5B5, 0x1F5B6, 0x1F5B7, // 0x30
    0x1F5B8, 0x1F5AD, 0x1F5AF, 0x1F5B1, 0x1F592, 0x1F593, 0x1F598, 0x1F599, // 0x38
    0x1F59A, 0x1F59B, 0x1F448, 0x1F449, 0x1F59C, 0x1F59D, 0x1F59E, 0x1F59F, // 0x40
    0x1F5A0, 0x1F5A1, 0x1F446, 0x1F447, 0x1F5A2, 0x1F5A3, 0x1F591, 0x1F5F4, // 0x48
    0x1F5F8, 0x1F5F5, 0x2611, 0x2BBD, 0x2612, 0x2BBE, 0x2BBF, 0x1F6C7, // 0x50
    0x29B8, 0x1F671, 0x1F674, 0x1F672, 0x1F673, 0x203D, 0x1F679, 0x1F67A, // 0x58
    0x1F67B, 0x1F666, 0x1F664, 0x1F665, 0x1F667, 0x1F65A, 0x1F658, 0x1F659, // 0x60
    0x1F65B, 0x24EA, 0x2460, 0x2461, 0x2462, 0x2463, 0x2464, 0x2465, // 0x68
    0x2466, 0x2467, 0x2468, 0x2469, 0x24FF, 0x2776, 0x2777, 0x2778, // 0x70
    0x2779, 0x277A, 0x277B, 0x277C, 0x277D, 0x277E, 0x277F, 0x0000, // 0x78
    0x2609, 0x1F315, 0x263D, 0x263E, 0x2E3F, 0x271D, 0x1F547, 0x1F55C, // 0x80
    0x1F55D, 0x1F55E, 0x1F55F, 0x1F560, 0x1F561, 0x1F562, 0x1F563, 0x1F564, // 0x88
    0x1F565, 0x1F566, 0x1F567, 0x1F668, 0x1F669, 0x22C5, 0x1F784, 0x2981, // 0x90
    0x25CF, 0x25CB, 0x1F785, 0x1F787, 0x1F789, 0x2299, 0x29BF, 0x1F78C, // 0x98
    0x1F78D, 0x25FE, 0x25A0, 0x25A1, 0x1F791, 0x1F792, 0x1F793, 0x1F794, // 0xA0
    0x25A3, 0x1F795, 0x1F796, 0x1F797, 0x1F798, 0x2B29, 0x2B25, 0x25C7, // 0xA8
    0x1F79A, 0x25C8, 0x1F79B, 0x1F79C, 0x1F79D, 0x1F79E, 0x2B2A, 0x2B27, // 0xB0
    0x25CA, 0x1F7A0, 0x25D6, 0x25D7, 0x2BCA, 0x2BCB, 0x2BC0, 0x2BC1, // 0xB8
    0x2B1F, 0x2BC2, 0x2B23, 0x2B22, 0x2BC3, 0x2BC4, 0x1F7A1, 0x1F7A2, // 0xC0
    0x1F7A3, 0x1F7A4, 0x1F7A5, 0x1F7A6, 0x1F7A7, 0x1F7A8, 0x1F7A9, 0x1F7AA, // 0xC8
    0x1F7AB, 0x1F7AC, 0x1F7AD, 0x1F7AE, 0x1F7AF, 0x1F7B0, 0x1F7B1, 0x1F7B2, // 0xD0
    0x1F7B3, 0x1F7B4, 0x1F7B5, 0x1F7B6, 0x1F7B7, 0x1F7B8, 0x1F7B9, 0x1F7BA, // 0xD8
    0x1F7BB, 0x1F7BC, 0x1F7BD, 0x1F7BE, 0x1F7BF, 0x1F7C0, 0x1F7C2, 0x1F7C4, // 0xE0
    0x1F7C6, 0x1F7C9, 0x1F7CA, 0x2736, 0x1F7CC, 0x1F7CE, 0x1F7D0, 0x1F7D2, // 0xE8
    0x2739, 0x1F7C3, 0x1F7C7, 0x272F, 0x1F7CD, 0x1F7D4, 0x2BCC, 0x2BCD, // 0xF0
    0x203B, 0x2042, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, // 0xF8
];

/// The Wingdings 3 font (Unicode L2/12-368 correspondence), indexed by `code - 0x20`; `0` = none.
static WINGDINGS_3: [u32; 224] = [
    0x0000, 0x2B60, 0x2B62, 0x2B61, 0x2B63, 0x2B66, 0x2B67, 0x2B69, // 0x20
    0x2B68, 0x2B70, 0x2B72, 0x2B71, 0x2B73, 0x2B76, 0x2B78, 0x2B7B, // 0x28
    0x2B7D, 0x2B64, 0x2B65, 0x2B6A, 0x2B6C, 0x2B6B, 0x2B6D, 0x2B4D, // 0x30
    0x2BA0, 0x2BA1, 0x2BA2, 0x2BA3, 0x2BA4, 0x2BA5, 0x2BA6, 0x2BA7, // 0x38
    0x2B90, 0x2B91, 0x2B92, 0x2B93, 0x2B80, 0x2B83, 0x2B7E, 0x2B7F, // 0x40
    0x2B84, 0x2B86, 0x2B85, 0x2B87, 0x2B8F, 0x2B8D, 0x2B8E, 0x2B8C, // 0x48
    0x2B6E, 0x2B6F, 0x238B, 0x2324, 0x2303, 0x2325, 0x2423, 0x237D, // 0x50
    0x21EA, 0x2BB8, 0x1F8A0, 0x1F8A1, 0x1F8A2, 0x1F8A3, 0x1F8A4, 0x1F8A5, // 0x58
    0x1F8A6, 0x1F8A7, 0x1F8A8, 0x1F8A9, 0x1F8AA, 0x1F8AB, 0x1F850, 0x1F852, // 0x60
    0x1F851, 0x1F853, 0x1F854, 0x1F855, 0x1F857, 0x1F856, 0x1F858, 0x1F859, // 0x68
    0x25B2, 0x25BC, 0x25B3, 0x25BD, 0x25C0, 0x25B6, 0x25C1, 0x25B7, // 0x70
    0x25E3, 0x25E2, 0x25E4, 0x25E5, 0x1F780, 0x1F782, 0x1F781, 0x0000, // 0x78
    0x1F783, 0x2BC5, 0x2BC6, 0x2BC7, 0x2BC8, 0x2B9C, 0x2B9E, 0x2B9D, // 0x80
    0x2B9F, 0x1F810, 0x1F812, 0x1F811, 0x1F813, 0x1F814, 0x1F816, 0x1F815, // 0x88
    0x1F817, 0x1F818, 0x1F81A, 0x1F819, 0x1F81B, 0x1F81C, 0x1F81E, 0x1F81D, // 0x90
    0x1F81F, 0x1F800, 0x1F802, 0x1F801, 0x1F803, 0x1F804, 0x1F806, 0x1F805, // 0x98
    0x1F807, 0x1F808, 0x1F80A, 0x1F809, 0x1F80B, 0x1F820, 0x1F822, 0x1F824, // 0xA0
    0x1F826, 0x1F828, 0x1F82A, 0x1F82C, 0x1F89C, 0x1F89D, 0x1F89E, 0x1F89F, // 0xA8
    0x1F82E, 0x1F830, 0x1F832, 0x1F834, 0x1F836, 0x1F838, 0x1F83A, 0x1F839, // 0xB0
    0x1F83B, 0x1F898, 0x1F89A, 0x1F899, 0x1F89B, 0x1F83C, 0x1F83E, 0x1F83D, // 0xB8
    0x1F83F, 0x1F840, 0x1F842, 0x1F841, 0x1F843, 0x1F844, 0x1F846, 0x1F845, // 0xC0
    0x1F847, 0x2BA8, 0x2BA9, 0x2BAA, 0x2BAB, 0x2BAC, 0x2BAD, 0x2BAE, // 0xC8
    0x2BAF, 0x1F860, 0x1F862, 0x1F861, 0x1F863, 0x1F864, 0x1F865, 0x1F867, // 0xD0
    0x1F866, 0x1F870, 0x1F872, 0x1F871, 0x1F873, 0x1F874, 0x1F875, 0x1F877, // 0xD8
    0x1F876, 0x1F880, 0x1F882, 0x1F881, 0x1F883, 0x1F884, 0x1F885, 0x1F887, // 0xE0
    0x1F886, 0x1F890, 0x1F892, 0x1F891, 0x1F893, 0x1F894, 0x1F896, 0x1F895, // 0xE8
    0x1F897, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, // 0xF0
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, // 0xF8
];

#[cfg(test)]
mod tests {
    use super::*;

    fn font(name: &str) -> SymbolFont {
        SymbolFont::of_family(name).unwrap_or_else(|| panic!("{name} is a symbol font"))
    }

    /* Issue #730 — Word's default bullet: `lvlText` U+F0B7 in the Symbol
    font. Both code forms. */
    #[test]
    fn symbols_default_bullet_is_the_bullet_character() {
        let symbol = font("Symbol");
        assert_eq!(symbol.map_char('\u{F0B7}'), Some('\u{2022}'));
        assert_eq!(symbol.map_char('\u{00B7}'), Some('\u{2022}'));
        assert_eq!(map_symbol_text("Symbol", "\u{F0B7}"), "\u{2022}");
        assert_eq!(symbol.char_for_symbol_code(0xF0B7), Some('\u{2022}'));
        assert_eq!(symbol.char_for_symbol_code(0xB7), Some('\u{2022}'));
    }

    /* The Symbol font's own code page, not Latin-1: Symbol 0xA7 is the
    club suit (the Latin-1 `§` is what Wingdings' bullet table is NOT). */
    #[test]
    fn symbol_follows_the_adobe_encoding() {
        let symbol = font("symbol");
        for (code, want) in [
            (0xA7, '\u{2663}'),
            (0x61, '\u{03B1}'),
            (0x62, '\u{03B2}'),
            (0x44, '\u{0394}'),
            (0x57, '\u{03A9}'),
            (0x6D, '\u{03BC}'),
            (0xA4, '\u{2044}'),
            (0xA0, '\u{20AC}'),
            (0xAE, '\u{2192}'),
            (0xB1, '\u{00B1}'),
            (0xB4, '\u{00D7}'),
            (0xE5, '\u{2211}'),
            (0xF2, '\u{222B}'),
            (0xD6, '\u{221A}'),
            (0x22, '\u{2200}'),
            (0x5E, '\u{22A5}'),
            (0xE6, '\u{239B}'),
            (0xFE, '\u{23AD}'),
            (0xD3, '\u{00A9}'),
            (0xD4, '\u{2122}'),
        ] {
            assert_eq!(symbol.char_for_code(code), Some(want), "Symbol {code:#04X}");
        }
        /* The whole Greek alphabet sits on the Latin letters. */
        for c in ('a'..='z').chain('A'..='Z') {
            let mapped = symbol.map_char(c).unwrap_or(c);
            assert!(
                ('\u{0370}'..='\u{03FF}').contains(&mapped),
                "Symbol {c:?} -> {mapped:?} is not Greek"
            );
        }
        /* Codes the page leaves empty. */
        for code in [0x7F, 0x80, 0x9F, 0xF0, 0xFF] {
            assert_eq!(symbol.char_for_code(code), None, "Symbol {code:#04X}");
        }
    }

    /* Issue #730's Wingdings examples, F000-offset and bare. */
    #[test]
    fn wingdings_word_bullets() {
        let wingdings = font("Wingdings");
        for (code, want) in [
            (0xA7, '\u{25AA}'), // ▪
            (0xD8, '\u{27A2}'), // ➢
            (0xFC, '\u{2714}'), // ✔
            (0x71, '\u{2751}'), // ❑
            (0x76, '\u{2756}'), // ❖
            (0xA8, '\u{25FB}'), // ◻
            (0xE8, '\u{2794}'), // ➔
            (0x6C, '\u{25CF}'), // ●
            (0x6E, '\u{25A0}'), // ■
            (0x6F, '\u{25A1}'), // □
            (0x75, '\u{25C6}'), // ◆
            (0xFE, '\u{2611}'), // ☑
            (0xFD, '\u{2612}'), // ☒
        ] {
            let pua = char::from_u32(0xF000 + code).unwrap();
            assert_eq!(
                wingdings.map_char(pua),
                Some(want),
                "Wingdings F0{code:02X}"
            );
            assert_eq!(wingdings.char_for_symbol_code(0xF000 + code), Some(want));
            assert_eq!(wingdings.char_for_symbol_code(code), Some(want));
            assert_eq!(wingdings.char_for_code(code as u8), Some(want));
        }
        assert_eq!(map_symbol_text("Wingdings", "\u{F0A7} "), "\u{25AA} ");
        /* A bare `x` in a Wingdings run is the box-with-X glyph, as in Word. */
        assert_eq!(map_symbol_text("Wingdings", "x"), "\u{2327}");
    }

    /* Outside the bullet gallery the Wingdings table is Unicode's own
    correspondence, verbatim (L2/12-368). */
    #[test]
    fn wingdings_outside_the_bullet_set_is_the_unicode_correspondence() {
        let wingdings = font("Wingdings");
        assert_eq!(wingdings.char_for_code(0x21), Some('\u{1F589}'));
        assert_eq!(wingdings.char_for_code(0x22), Some('\u{2702}'));
        assert_eq!(wingdings.char_for_code(0x4A), Some('\u{263A}'));
        assert_eq!(wingdings.char_for_code(0x9F), Some('\u{2022}'));
        assert_eq!(wingdings.char_for_code(0xAB), Some('\u{2605}'));
        assert_eq!(wingdings.char_for_code(0xEF), Some('\u{21E6}'));
        assert_eq!(wingdings.char_for_code(0x20), None);
        assert_eq!(wingdings.char_for_code(0x7F), None);
        assert_eq!(wingdings.char_for_code(0xFF), None);
    }

    /* Each bullet override is a deliberate departure from the table:
    a row equal to the table's own entry is dead, a duplicate code
    shadows itself, and none may itself be a private-use character. */
    #[test]
    fn bullet_rows_depart_from_the_table_and_do_not_repeat() {
        for (i, (code, ch)) in WINGDINGS_BULLETS.iter().enumerate() {
            let table = WINGDINGS[usize::from(*code - 0x20)];
            assert_ne!(
                u32::from(*ch),
                table,
                "Wingdings {code:#04X}: the row equals the table"
            );
            assert!(!('\u{E000}'..='\u{F8FF}').contains(ch));
            assert!(
                WINGDINGS_BULLETS[i + 1..].iter().all(|(c, _)| c != code),
                "Wingdings {code:#04X} listed twice"
            );
        }
    }

    #[test]
    fn wingdings_two_and_three_are_their_own_pages() {
        let (w1, w2, w3) = (font("Wingdings"), font("Wingdings 2"), font("Wingdings 3"));
        /* The same code means a different character in each face. */
        let at = |f: SymbolFont, c: u8| f.char_for_code(c);
        assert_ne!(at(w1, 0x50), at(w2, 0x50));
        assert_ne!(at(w2, 0x50), at(w3, 0x50));
        assert_eq!(at(w3, 0x70), Some('\u{25B2}')); // ▲
        assert_eq!(at(w3, 0x71), Some('\u{25BC}')); // ▼
        assert_eq!(w2.map_char('\u{F052}'), at(w2, 0x52));
        assert!(w2.map_char('\u{F052}').is_some());
        assert!(w3.map_char('\u{F070}').is_some());
    }

    #[test]
    fn families_are_recognised_through_the_family_key() {
        for (name, want) in [
            ("Symbol", Some(SymbolFont::Symbol)),
            ("symbol", Some(SymbolFont::Symbol)),
            (" 'SYMBOL' ", Some(SymbolFont::Symbol)),
            ("Wingdings", Some(SymbolFont::Wingdings)),
            ("WINGDINGS", Some(SymbolFont::Wingdings)),
            ("Wingdings 2", Some(SymbolFont::Wingdings2)),
            ("wingdings-2", Some(SymbolFont::Wingdings2)),
            ("Wingdings2", Some(SymbolFont::Wingdings2)),
            ("Wingdings 3", Some(SymbolFont::Wingdings3)),
            ("wingdings-3", Some(SymbolFont::Wingdings3)),
            /* Not mapped: Webdings has no Word bullet, and an ordinary
            face keeps its text (a `o` in Courier New stays `o`). */
            ("Webdings", None),
            ("Courier New", None),
            ("Symbol Std", None),
            ("", None),
        ] {
            assert_eq!(SymbolFont::of_family(name), want, "{name:?}");
        }
        assert_eq!(map_symbol_text("Courier New", "o"), "o");
        assert!(matches!(
            map_symbol_text("Courier New", "\u{F0B7}"),
            Cow::Borrowed(_)
        ));
    }

    /* Text: both code forms map, a character that is already its own
    equivalent and a character outside the code page do not, and the
    no-break space / soft hyphen keep meaning what they mean in text. */
    #[test]
    fn text_mapping_only_touches_symbol_codes() {
        let symbol = font("Symbol");
        assert_eq!(symbol.map_text("a b"), "\u{03B1} \u{03B2}");
        assert_eq!(symbol.map_text("12 + 3"), "12 + 3");
        assert!(matches!(symbol.map_text("12 + 3"), Cow::Borrowed(_)));
        assert_eq!(symbol.map_char('\u{00A0}'), None, "no-break space");
        assert_eq!(symbol.map_char('\u{00AD}'), None, "soft hyphen");
        assert_eq!(symbol.map_char('\u{2022}'), None, "already unicode");
        assert_eq!(symbol.map_char('\u{4E2D}'), None, "outside the page");
        /* The explicit `<w:sym>` code form DOES read them. */
        assert_eq!(symbol.char_for_symbol_code(0xA0), Some('\u{20AC}'));
        assert_eq!(symbol.char_for_symbol_code(0xF0AD), Some('\u{2191}'));
        assert_eq!(symbol.char_for_symbol_code(0x2022), None);
        assert_eq!(symbol.char_for_symbol_code(0xF100), None);
    }

    /* Every entry of every table is a real, non-private-use character
    (a PUA answer would send the glyph resolver around in a circle), and
    each font covers most of its page. */
    #[test]
    fn tables_hold_real_characters() {
        for (name, table, at_least) in [
            ("Symbol", &SYMBOL, 185),
            ("Wingdings", &WINGDINGS, 215),
            ("Wingdings 2", &WINGDINGS_2, 210),
            ("Wingdings 3", &WINGDINGS_3, 200),
        ] {
            let mut filled = 0;
            for (i, &u) in table.iter().enumerate() {
                if u == 0 {
                    continue;
                }
                filled += 1;
                let ch = char::from_u32(u).unwrap_or_else(|| {
                    panic!("{name} {:#04X}: {u:#X} is not a character", i + 0x20)
                });
                assert!(
                    !('\u{E000}'..='\u{F8FF}').contains(&ch) && !ch.is_control(),
                    "{name} {:#04X}: {u:#X}",
                    i + 0x20
                );
            }
            assert!(filled >= at_least, "{name}: {filled} entries");
        }
    }
}
