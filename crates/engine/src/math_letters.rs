//! Issue #858 — the mathematical alphabets: which Unicode character a plain
//! letter becomes in italic, bold, script, fraktur, … (the Mathematical
//! Alphanumeric Symbols block, U+1D400–U+1D7FF, whose gaps are the older
//! Letterlike Symbols). A math font draws each of them as a letter designed
//! for formulas; the linear text uses the alphabets that carry a meaning.

use crate::math::MathAlphabet;

/// The block's unassigned positions, and the character that was there first.
const GAPS: [(u32, char); 24] = [
    (0x1D455, 'ℎ'),
    (0x1D49D, 'ℬ'),
    (0x1D4A0, 'ℰ'),
    (0x1D4A1, 'ℱ'),
    (0x1D4A3, 'ℋ'),
    (0x1D4A4, 'ℐ'),
    (0x1D4A7, 'ℒ'),
    (0x1D4A8, 'ℳ'),
    (0x1D4AD, 'ℛ'),
    (0x1D4BA, 'ℯ'),
    (0x1D4BC, 'ℊ'),
    (0x1D4C4, 'ℴ'),
    (0x1D506, 'ℭ'),
    (0x1D50B, 'ℌ'),
    (0x1D50C, 'ℑ'),
    (0x1D515, 'ℜ'),
    (0x1D51D, 'ℨ'),
    (0x1D53A, 'ℂ'),
    (0x1D53F, 'ℍ'),
    (0x1D545, 'ℕ'),
    (0x1D547, 'ℙ'),
    (0x1D548, 'ℚ'),
    (0x1D549, 'ℝ'),
    (0x1D551, 'ℤ'),
];

/// `A`–`Z`, `a`–`z` in block order.
fn latin_index(c: char) -> Option<u32> {
    match c {
        'A'..='Z' => Some(c as u32 - 'A' as u32),
        'a'..='z' => Some(c as u32 - 'a' as u32 + 26),
        _ => None,
    }
}

/// The Greek letters, `∇`, `∂` and the letter variants in block order.
fn greek_index(c: char) -> Option<u32> {
    const LAST: [char; 7] = ['∂', 'ϵ', 'ϑ', 'ϰ', 'ϕ', 'ϱ', 'ϖ'];
    match c {
        'Α'..='Ρ' => Some(c as u32 - 'Α' as u32),
        'ϴ' => Some(17),
        'Σ'..='Ω' => Some(c as u32 - 'Σ' as u32 + 18),
        '∇' => Some(25),
        'α'..='ω' => Some(c as u32 - 'α' as u32 + 26),
        _ => LAST.iter().position(|&l| l == c).map(|i| i as u32 + 51),
    }
}

/// `c` in the given style, or `c` itself where Unicode has no such letter
/// (digits are never italic, Greek has no script, …).
pub fn styled_letter(alphabet: MathAlphabet, bold: bool, italic: bool, c: char) -> char {
    use MathAlphabet::*;
    let code = if let Some(i) = latin_index(c) {
        let start = match (alphabet, bold, italic) {
            (Roman, false, false) => return c,
            (Roman, true, false) => 0x1D400,
            (Roman, false, true) => 0x1D434,
            (Roman, true, true) => 0x1D468,
            (Script, false, _) => 0x1D49C,
            (Script, true, _) => 0x1D4D0,
            (Fraktur, false, _) => 0x1D504,
            (DoubleStruck, ..) => 0x1D538,
            (Fraktur, true, _) => 0x1D56C,
            (SansSerif, false, false) => 0x1D5A0,
            (SansSerif, true, false) => 0x1D5D4,
            (SansSerif, false, true) => 0x1D608,
            (SansSerif, true, true) => 0x1D63C,
            (Monospace, ..) => 0x1D670,
        };
        start + i
    } else if let Some(i) = greek_index(c) {
        /* The gradient is an operator: upright, like `+`. */
        let start = match (alphabet, bold, italic && c != '∇') {
            (Roman, true, false) => 0x1D6A8,
            (Roman, false, true) => 0x1D6E2,
            (Roman, true, true) => 0x1D71C,
            (SansSerif, true, false) => 0x1D756,
            (SansSerif, true, true) => 0x1D790,
            _ => return c,
        };
        start + i
    } else if let Some(i) = c.to_digit(10) {
        let start = match (alphabet, bold) {
            (Roman, true) => 0x1D7CE,
            (DoubleStruck, _) => 0x1D7D8,
            (SansSerif, false) => 0x1D7E2,
            (SansSerif, true) => 0x1D7EC,
            (Monospace, _) => 0x1D7F6,
            _ => return c,
        };
        start + i
    } else {
        match (c, alphabet, bold, italic) {
            ('ı', Roman, false, true) => 0x1D6A4,
            ('ȷ', Roman, false, true) => 0x1D6A5,
            _ => return c,
        }
    };
    GAPS.iter()
        .find(|&&(gap, _)| gap == code)
        .map(|&(_, older)| older)
        .or_else(|| char::from_u32(code))
        .unwrap_or(c)
}

/// A letter that stands for something by itself in a formula: `ab` is `a`
/// times `b`, while Arabic, Hebrew or Cyrillic letters next to each other
/// are a word.
pub fn is_symbol_letter(c: char) -> bool {
    latin_index(c).is_some() || greek_index(c).is_some() || matches!(c, 'ı' | 'ȷ')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ends of every range (Unicode chart U+1D400), and its gaps.
    #[test]
    fn every_alphabet_starts_and_ends_where_the_chart_says() {
        use MathAlphabet::*;
        let ends = |alphabet, bold, italic, first, last| {
            [first, last].map(|c| styled_letter(alphabet, bold, italic, c) as u32)
        };
        let latin = |alphabet, bold, italic| ends(alphabet, bold, italic, 'A', 'z');
        assert_eq!(latin(Roman, false, false), ['A' as u32, 'z' as u32]);
        assert_eq!(latin(Roman, true, false), [0x1D400, 0x1D433]);
        assert_eq!(latin(Roman, false, true), [0x1D434, 0x1D467]);
        assert_eq!(latin(Roman, true, true), [0x1D468, 0x1D49B]);
        assert_eq!(latin(Script, false, true), [0x1D49C, 0x1D4CF]);
        assert_eq!(latin(Script, true, true), [0x1D4D0, 0x1D503]);
        assert_eq!(latin(Fraktur, false, true), [0x1D504, 0x1D537]);
        assert_eq!(latin(DoubleStruck, true, true), [0x1D538, 0x1D56B]);
        assert_eq!(latin(Fraktur, true, false), [0x1D56C, 0x1D59F]);
        assert_eq!(latin(SansSerif, false, false), [0x1D5A0, 0x1D5D3]);
        assert_eq!(latin(SansSerif, true, false), [0x1D5D4, 0x1D607]);
        assert_eq!(latin(SansSerif, false, true), [0x1D608, 0x1D63B]);
        assert_eq!(latin(SansSerif, true, true), [0x1D63C, 0x1D66F]);
        assert_eq!(latin(Monospace, false, true), [0x1D670, 0x1D6A3]);

        let greek = |alphabet, bold, italic| ends(alphabet, bold, italic, 'Α', 'ϖ');
        assert_eq!(greek(Roman, true, false), [0x1D6A8, 0x1D6E1]);
        assert_eq!(greek(Roman, false, true), [0x1D6E2, 0x1D71B]);
        assert_eq!(greek(Roman, true, true), [0x1D71C, 0x1D755]);
        assert_eq!(greek(SansSerif, true, false), [0x1D756, 0x1D78F]);
        assert_eq!(greek(SansSerif, true, true), [0x1D790, 0x1D7C9]);

        let digits = |alphabet, bold| ends(alphabet, bold, true, '0', '9');
        assert_eq!(digits(Roman, false), ['0' as u32, '9' as u32]);
        assert_eq!(digits(Roman, true), [0x1D7CE, 0x1D7D7]);
        assert_eq!(digits(DoubleStruck, false), [0x1D7D8, 0x1D7E1]);
        assert_eq!(digits(SansSerif, false), [0x1D7E2, 0x1D7EB]);
        assert_eq!(digits(SansSerif, true), [0x1D7EC, 0x1D7F5]);
        assert_eq!(digits(Monospace, false), [0x1D7F6, 0x1D7FF]);

        for (alphabet, plain, styled) in [
            (Roman, 'h', 'ℎ'),
            (Script, 'L', 'ℒ'),
            (Fraktur, 'Z', 'ℨ'),
            (DoubleStruck, 'R', 'ℝ'),
        ] {
            assert_eq!(styled_letter(alphabet, false, true, plain), styled);
        }
        assert_eq!(styled_letter(Roman, false, true, 'π') as u32, 0x1D70B);
        assert_eq!(styled_letter(Roman, false, true, '∂') as u32, 0x1D715);
        assert_eq!(styled_letter(Roman, false, true, '∇'), '∇');
        assert_eq!(styled_letter(Roman, true, true, '∇') as u32, 0x1D6C1);
        assert_eq!(styled_letter(Roman, true, true, 'ب'), 'ب');
    }

    /// Every letter of every alphabet is an assigned character of its own.
    #[test]
    fn no_two_letters_are_drawn_alike() {
        use MathAlphabet::*;
        let mut seen = std::collections::HashSet::new();
        for (alphabet, bold, italic) in [
            (Roman, true, false),
            (Roman, false, true),
            (Roman, true, true),
            (Script, false, false),
            (Script, true, false),
            (Fraktur, false, false),
            (Fraktur, true, false),
            (DoubleStruck, false, false),
            (SansSerif, false, false),
            (SansSerif, true, false),
            (SansSerif, false, true),
            (SansSerif, true, true),
            (Monospace, false, false),
        ] {
            for c in ('A'..='Z').chain('a'..='z') {
                let styled = styled_letter(alphabet, bold, italic, c);
                assert_ne!(styled, c);
                assert!(seen.insert(styled), "{styled}");
            }
        }
        assert_eq!(seen.len(), 13 * 52);
    }
}
