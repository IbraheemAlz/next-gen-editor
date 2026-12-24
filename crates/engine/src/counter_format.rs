//! Issue #825 — how a counter is spelled, in ONE place: [`spell`], for list
//! markers ([`crate::numbering::NumFmt::spell`], the `.docx` reader's and
//! every list edit's) and for page numbers and note marks
//! ([`PageNumFormat::render`]).
//!
//! The spellings are Word's: what its own page rendering of a probe
//! document shows (2026-12-24: `z`, `aa`, `bb`; 4000 = `MMMM`; no numeral
//! for a Roman 0; `First.`, `One.`, `- 1 -`, `①`, `†`), and Microsoft's
//! notes on the standard for what a page cannot show (MS-OI29500
//! §17.18.59: the largest number each format writes).
//!
//! A format the editor has no glyphs or no verified spelling for (the CJK,
//! Hindi, Thai and Korean ones) counts in digits: a readable number beats a
//! row of stand-in boxes. Its token is kept, so a save writes it back.

use serde::{Deserialize, Serialize};

/// The largest counter spelled as repeated letters or Roman numerals
/// (Word's own largest "start at" value); past it, digits. Issue #422 — the
/// repeat count grows with the counter, whose start is an untrusted
/// attribute: `2147483647` asked for an 82 MB marker on EVERY paragraph of
/// the list. Issue #732 — page and note numbers too.
pub const MAX_LETTER_COUNTER: i32 = 32_767;

const LATIN: &[char] = &[
    'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'l', 'm', 'n', 'o', 'p', 'q', 'r', 's',
    't', 'u', 'v', 'w', 'x', 'y', 'z',
];

/// The Arabic letters in alphabetical order (`arabicAlpha`).
const ARABIC_ALPHABET: &[char] = &[
    'أ', 'ب', 'ت', 'ث', 'ج', 'ح', 'خ', 'د', 'ذ', 'ر', 'ز', 'س', 'ش', 'ص', 'ض', 'ط', 'ظ', 'ع', 'غ',
    'ف', 'ق', 'ك', 'ل', 'م', 'ن', 'ه', 'و', 'ي',
];

/// The Arabic letters in the order of their number values (`arabicAbjad`).
const ARABIC_ABJAD: &[char] = &[
    'أ', 'ب', 'ج', 'د', 'ه', 'و', 'ز', 'ح', 'ط', 'ي', 'ك', 'ل', 'م', 'ن', 'س', 'ع', 'ف', 'ص', 'ق',
    'ر', 'ش', 'ت', 'ث', 'خ', 'ذ', 'ض', 'ظ', 'غ',
];

/// The Hebrew letters and their number values, largest first.
const HEBREW: [(i64, char); 22] = [
    (400, 'ת'),
    (300, 'ש'),
    (200, 'ר'),
    (100, 'ק'),
    (90, 'צ'),
    (80, 'פ'),
    (70, 'ע'),
    (60, 'ס'),
    (50, 'נ'),
    (40, 'מ'),
    (30, 'ל'),
    (20, 'כ'),
    (10, 'י'),
    (9, 'ט'),
    (8, 'ח'),
    (7, 'ז'),
    (6, 'ו'),
    (5, 'ה'),
    (4, 'ד'),
    (3, 'ג'),
    (2, 'ב'),
    (1, 'א'),
];

/// `n` in the number format `format`, an `ST_NumberFormat` token (ECMA-376
/// §17.18.59). Empty for `none` and `bullet`, which have no number
/// sequence, for a zero in a format that has none (letters, Roman), and
/// past the largest number Word writes in a format. A format this function
/// does not know reads as `decimal`; so does a negative number.
///
/// Word also sets a zero-width non-joiner beside an Arabic number
/// (MS-OI29500 w, x). It is left out: it changes nothing unless an Arabic
/// letter of the level's own text touches the number.
pub fn spell(format: &str, n: i64) -> String {
    match format {
        "none" | "bullet" => String::new(),
        _ if n < 0 => n.to_string(),
        "decimalZero" => format!("{n:02}"),
        "lowerLetter" => letters(n, LATIN),
        "upperLetter" => letters(n, LATIN).to_uppercase(),
        "lowerRoman" => roman(n).to_lowercase(),
        "upperRoman" => roman(n),
        "arabicAlpha" => letters(n, ARABIC_ALPHABET),
        "arabicAbjad" => letters(n, ARABIC_ABJAD),
        "hebrew1" => hebrew_numeral(n),
        /* How Word goes on after the 22 letters is not verified. */
        "hebrew2" if n <= HEBREW.len() as i64 => {
            let letters: Vec<char> = HEBREW.iter().rev().map(|&(_, c)| c).collect();
            self::letters(n, &letters)
        }
        "chicago" if n > 116 => String::new(),
        "chicago" => letters(n, &['*', '†', '‡', '§']),
        "decimalEnclosedCircle" => match u32::try_from(n) {
            /* U+2460 ① … U+2473 ⑳. */
            Ok(n @ 1..=20) => char::from_u32(0x245F + n).into_iter().collect(),
            _ => n.to_string(),
        },
        "numberInDash" => format!("- {n} -"),
        "hex" if n > 0xFFFF => String::new(),
        "hex" => format!("{n:X}"),
        "ordinal" => format!("{n}{}", ordinal_suffix(n)),
        "cardinalText" | "ordinalText" if n > 999_999 => String::new(),
        "cardinalText" => capitalized(cardinal_words(n as usize)),
        "ordinalText" => capitalized(ordinal_words(n as usize)),
        _ => n.to_string(),
    }
}

/// Letter number `n` of `alphabet`; past its end the letters REPEAT — 26 is
/// `z`, 27 `aa`, 28 `bb`, 53 `aaa` — it is not a base-26 number.
fn letters(n: i64, alphabet: &[char]) -> String {
    if n > i64::from(MAX_LETTER_COUNTER) {
        return n.to_string();
    }
    let Some(index) = usize::try_from(n).ok().and_then(|n| n.checked_sub(1)) else {
        return String::new();
    };
    let letter = alphabet[index % alphabet.len()];
    std::iter::repeat_n(letter, index / alphabet.len() + 1).collect()
}

/// The Roman numeral `n`, nothing for 0; from 4000 on the `M`s repeat.
fn roman(n: i64) -> String {
    if n > i64::from(MAX_LETTER_COUNTER) {
        return n.to_string();
    }
    const NUMERALS: [(i64, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut left = n;
    let mut out = String::new();
    for (value, numeral) in NUMERALS {
        while left >= value {
            out.push_str(numeral);
            left -= value;
        }
    }
    out
}

/// The Hebrew numeral `n`, nothing for 0; past 999 digits. 15 and 16 are
/// written 9 + 6 and 9 + 7.
fn hebrew_numeral(n: i64) -> String {
    if n > 999 {
        return n.to_string();
    }
    let mut left = n;
    let mut out = String::new();
    for (value, letter) in HEBREW {
        while left >= value && !(value == 10 && (15..=16).contains(&left)) {
            out.push(letter);
            left -= value;
        }
    }
    out
}

fn ordinal_suffix(n: i64) -> &'static str {
    match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    }
}

/// `n` (below a million) in English: `twenty-one`, `one hundred five`.
fn cardinal_words(n: usize) -> String {
    const ONES: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 10] = [
        "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    let (head, joint, rest) = match n {
        0..=19 => return ONES[n].to_owned(),
        20..=99 => (TENS[n / 10].to_owned(), "-", n % 10),
        100..=999 => (format!("{} hundred", ONES[n / 100]), " ", n % 100),
        _ => (
            format!("{} thousand", cardinal_words(n / 1000)),
            " ",
            n % 1000,
        ),
    };
    match rest {
        0 => head,
        rest => format!("{head}{joint}{}", cardinal_words(rest)),
    }
}

/// [`cardinal_words`] with its last word an ordinal: `twenty-first`.
fn ordinal_words(n: usize) -> String {
    let words = cardinal_words(n);
    let last = words.rfind([' ', '-']).map_or(0, |at| at + 1);
    let (head, last) = words.split_at(last);
    let ordinal = match last {
        "one" => "first".to_owned(),
        "two" => "second".to_owned(),
        "three" => "third".to_owned(),
        "five" => "fifth".to_owned(),
        "eight" => "eighth".to_owned(),
        "nine" => "ninth".to_owned(),
        "twelve" => "twelfth".to_owned(),
        _ => match last.strip_suffix('y') {
            Some(stem) => format!("{stem}ieth"),
            None => format!("{last}th"),
        },
    };
    format!("{head}{ordinal}")
}

fn capitalized(mut words: String) -> String {
    if let Some(first) = words.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    words
}

/// One row per `ST_NumberFormat` value: the variant and its token.
macro_rules! page_number_formats {
    ($($variant:ident = $token:literal,)*) => {
        /// The number format of page numbers (`<w:pgNumType w:fmt>`) and of
        /// note marks (`<w:numFmt>` in the note properties): every
        /// `ST_NumberFormat` value, so a section or a note setting the
        /// editor re-writes keeps the one it had. `custom` alone is
        /// missing: it means nothing without its `w:format` pattern, which
        /// the editor does not model.
        #[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
        pub enum PageNumFormat {
            #[default]
            $($variant,)*
        }

        impl PageNumFormat {
            /// Every format, in the table's order.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// The format a `w:val` / `w:fmt` names; `decimal` for one that
            /// is no format.
            pub fn from_token(token: &str) -> Self {
                match token.trim() {
                    $($token => Self::$variant,)*
                    _ => Self::default(),
                }
            }

            /// Its token in the file.
            pub fn token(self) -> &'static str {
                match self {
                    $(Self::$variant => $token,)*
                }
            }
        }
    };
}

page_number_formats! {
    Decimal = "decimal",
    LowerRoman = "lowerRoman",
    UpperRoman = "upperRoman",
    LowerLetter = "lowerLetter",
    UpperLetter = "upperLetter",
    Ordinal = "ordinal",
    CardinalText = "cardinalText",
    OrdinalText = "ordinalText",
    Hex = "hex",
    Chicago = "chicago",
    IdeographDigital = "ideographDigital",
    JapaneseCounting = "japaneseCounting",
    Aiueo = "aiueo",
    Iroha = "iroha",
    DecimalFullWidth = "decimalFullWidth",
    DecimalHalfWidth = "decimalHalfWidth",
    JapaneseLegal = "japaneseLegal",
    JapaneseDigitalTenThousand = "japaneseDigitalTenThousand",
    DecimalEnclosedCircle = "decimalEnclosedCircle",
    DecimalFullWidth2 = "decimalFullWidth2",
    AiueoFullWidth = "aiueoFullWidth",
    IrohaFullWidth = "irohaFullWidth",
    DecimalZero = "decimalZero",
    Bullet = "bullet",
    Ganada = "ganada",
    Chosung = "chosung",
    DecimalEnclosedFullstop = "decimalEnclosedFullstop",
    DecimalEnclosedParen = "decimalEnclosedParen",
    DecimalEnclosedCircleChinese = "decimalEnclosedCircleChinese",
    IdeographEnclosedCircle = "ideographEnclosedCircle",
    IdeographTraditional = "ideographTraditional",
    IdeographZodiac = "ideographZodiac",
    IdeographZodiacTraditional = "ideographZodiacTraditional",
    TaiwaneseCounting = "taiwaneseCounting",
    IdeographLegalTraditional = "ideographLegalTraditional",
    TaiwaneseCountingThousand = "taiwaneseCountingThousand",
    TaiwaneseDigital = "taiwaneseDigital",
    ChineseCounting = "chineseCounting",
    ChineseLegalSimplified = "chineseLegalSimplified",
    ChineseCountingThousand = "chineseCountingThousand",
    KoreanDigital = "koreanDigital",
    KoreanCounting = "koreanCounting",
    KoreanLegal = "koreanLegal",
    KoreanDigital2 = "koreanDigital2",
    VietnameseCounting = "vietnameseCounting",
    RussianLower = "russianLower",
    RussianUpper = "russianUpper",
    None = "none",
    NumberInDash = "numberInDash",
    Hebrew1 = "hebrew1",
    Hebrew2 = "hebrew2",
    ArabicAlpha = "arabicAlpha",
    ArabicAbjad = "arabicAbjad",
    HindiVowels = "hindiVowels",
    HindiConsonants = "hindiConsonants",
    HindiNumbers = "hindiNumbers",
    HindiCounting = "hindiCounting",
    ThaiLetters = "thaiLetters",
    ThaiNumbers = "thaiNumbers",
    ThaiCounting = "thaiCounting",
    BahtText = "bahtText",
    DollarText = "dollarText",
}

impl PageNumFormat {
    /// The number `n` as this format writes it ([`spell`]).
    pub fn render(self, n: u32) -> String {
        spell(self.token(), i64::from(n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::numbering::NumFmt;

    /// What Word's page rendering of the probe document shows (2026-12-24,
    /// section N2 and N3), row by row.
    #[test]
    fn counters_read_as_word_draws_them() {
        for (format, from, shown) in [
            ("lowerLetter", 25, &["y", "z", "aa", "bb"][..]),
            ("upperLetter", 52, &["ZZ", "AAA"]),
            ("upperRoman", 3998, &["MMMCMXCVIII", "MMMCMXCIX", "MMMM"]),
            ("decimalZero", 9, &["09", "10"]),
            ("lowerRoman", 0, &["", "i"]),
            ("ordinal", 1, &["1st", "2nd"]),
            ("ordinalText", 1, &["First", "Second"]),
            ("cardinalText", 1, &["One", "Two"]),
            ("arabicAlpha", 1, &["أ", "ب"]),
            ("arabicAbjad", 1, &["أ", "ب"]),
            ("hebrew1", 1, &["א", "ב"]),
            ("numberInDash", 1, &["- 1 -", "- 2 -"]),
            ("none", 1, &["", ""]),
            ("decimalEnclosedCircle", 1, &["①", "②"]),
            ("chicago", 1, &["*", "†"]),
            ("hex", 1, &["1", "2"]),
        ] {
            for (n, shown) in (from..).zip(shown) {
                assert_eq!(spell(format, n), *shown, "{format} {n}");
                /* A list marker, a page number and a note mark alike. */
                assert_eq!(NumFmt::from_token(format).spell(n as i32), *shown);
                assert_eq!(PageNumFormat::from_token(format).render(n as u32), *shown);
            }
        }
    }

    /// Past what the probe shows: the same rules further on, and the limits
    /// Microsoft documents (MS-OI29500 §17.18.59 j, k, l).
    #[test]
    fn counters_go_on_and_stop_where_words_do() {
        for (format, n, shown) in [
            ("lowerLetter", 0, ""),
            ("lowerLetter", 1990, &*"n".repeat(77)),
            ("lowerLetter", 32_768, "32768"),
            ("lowerRoman", 1990, "mcmxc"),
            (
                "lowerRoman",
                32_767,
                &*format!("{}dcclxvii", "m".repeat(32)),
            ),
            ("lowerRoman", 32_768, "32768"),
            ("upperRoman", i64::from(i32::MAX), "2147483647"),
            ("arabicAlpha", 3, "ت"),
            ("arabicAlpha", 28, "ي"),
            ("arabicAlpha", 30, "بب"),
            ("arabicAbjad", 3, "ج"),
            ("arabicAbjad", 28, "غ"),
            ("arabicAbjad", 31, "جج"),
            ("hebrew1", 11, "יא"),
            ("hebrew1", 15, "טו"),
            ("hebrew1", 16, "טז"),
            ("hebrew1", 17, "יז"),
            ("hebrew1", 115, "קטו"),
            ("hebrew1", 999, "תתקצט"),
            ("hebrew1", 1000, "1000"),
            ("hebrew2", 11, "כ"),
            ("hebrew2", 22, "ת"),
            ("hebrew2", 23, "23"),
            ("chicago", 4, "§"),
            ("chicago", 5, "**"),
            ("chicago", 116, &*"§".repeat(29)),
            ("chicago", 117, ""),
            ("decimalEnclosedCircle", 20, "⑳"),
            ("decimalEnclosedCircle", 21, "21"),
            ("hex", 10, "A"),
            ("hex", 65_535, "FFFF"),
            ("hex", 65_536, ""),
            ("ordinal", 3, "3rd"),
            ("ordinal", 4, "4th"),
            ("ordinal", 11, "11th"),
            ("ordinal", 112, "112th"),
            ("ordinal", 121, "121st"),
            ("cardinalText", 21, "Twenty-one"),
            ("cardinalText", 100, "One hundred"),
            ("cardinalText", 115, "One hundred fifteen"),
            (
                "cardinalText",
                999_999,
                "Nine hundred ninety-nine thousand nine hundred ninety-nine",
            ),
            ("cardinalText", 1_000_000, ""),
            ("ordinalText", 3, "Third"),
            ("ordinalText", 5, "Fifth"),
            ("ordinalText", 8, "Eighth"),
            ("ordinalText", 9, "Ninth"),
            ("ordinalText", 12, "Twelfth"),
            ("ordinalText", 14, "Fourteenth"),
            ("ordinalText", 20, "Twentieth"),
            ("ordinalText", 21, "Twenty-first"),
            ("ordinalText", 100, "One hundredth"),
            ("ordinalText", 1002, "One thousand second"),
            ("ordinalText", 1_000_000, ""),
            /* Digits: no face the editor ships draws these. */
            ("hindiNumbers", 7, "7"),
            ("thaiLetters", 7, "7"),
            ("japaneseCounting", 7, "7"),
            /* Below zero there are only digits. */
            ("upperRoman", -3, "-3"),
            ("decimalZero", -3, "-3"),
        ] {
            assert_eq!(spell(format, n), shown, "{format} {n}");
        }
        for format in PageNumFormat::ALL {
            for n in [0, 1, 27, 4000, i64::from(MAX_LETTER_COUNTER), i64::MAX] {
                assert!(spell(format.token(), n).chars().count() <= 1261);
            }
        }
    }

    /// Every token reads back as the format that writes it; what is no
    /// format is `decimal`.
    #[test]
    fn page_number_formats_and_their_tokens() {
        for &format in PageNumFormat::ALL {
            assert_eq!(PageNumFormat::from_token(format.token()), format);
        }
        assert_eq!(
            PageNumFormat::from_token(" lowerRoman "),
            PageNumFormat::LowerRoman
        );
        for token in ["", "custom", "LowerRoman", "nonsense"] {
            assert_eq!(PageNumFormat::from_token(token), PageNumFormat::Decimal);
        }
        /* A list marker reads the very same tokens. */
        for format in PageNumFormat::ALL {
            let list = NumFmt::from_token(format.token());
            assert_eq!(list.token(), format.token());
            assert_eq!(list.spell(30), format.render(30), "{}", format.token());
        }
    }
}
