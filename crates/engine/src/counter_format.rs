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
//! The formats that are a table (digits of a script, letters in their order,
//! the numerals of East Asia) are [`counter_sets`], those in words
//! [`counter_words`], in the language the caller names. Two count in digits
//! because Word does: `bahtText` and `dollarText` (notes d, t).

use serde::{Deserialize, Serialize};

use crate::DateLanguage;

#[path = "counter_sets.rs"]
mod counter_sets;
#[path = "counter_words.rs"]
mod counter_words;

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

/// The Hebrew letters and their number values, largest first; five to nine
/// hundred are the final forms.
const HEBREW: [(i64, char); 27] = [
    (900, 'ץ'),
    (800, 'ף'),
    (700, 'ן'),
    (600, 'ם'),
    (500, 'ך'),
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
/// `language` is the one of the text the number stands in. Only the formats
/// [`has_words`] names ask for it.
///
/// Word also sets a zero-width non-joiner beside an Arabic number
/// (MS-OI29500 w, x). It is left out: it changes nothing unless an Arabic
/// letter of the level's own text touches the number.
pub fn spell(format: &str, n: i64, language: DateLanguage) -> String {
    let tag = language.tag();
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
        "hebrew2" => hebrew_letters(n),
        "chicago" if n > 116 => String::new(),
        "chicago" => letters(n, &['*', '†', '‡', '§']),
        "numberInDash" => format!("- {n} -"),
        "hex" if n > 0xFFFF => String::new(),
        "hex" => format!("{n:X}"),
        "ordinal" => ordinal(n, tag),
        "cardinalText" | "ordinalText" if n > counter_words::MAX_WORDS => String::new(),
        "cardinalText" => capitalized(
            counter_words::cardinal(tag, n).unwrap_or_else(|| cardinal_words(n as usize)),
            tag,
        ),
        "ordinalText" => capitalized(
            counter_words::ordinal(tag, n).unwrap_or_else(|| ordinal_words(n as usize)),
            tag,
        ),
        "hindiCounting" => counter_words::cardinal("hi", n).unwrap_or_else(|| n.to_string()),
        "thaiCounting" => counter_words::cardinal("th", n).unwrap_or_else(|| n.to_string()),
        "vietnameseCounting" => counter_words::cardinal("vi", n).unwrap_or_else(|| n.to_string()),
        _ => counter_sets::spell(format, n).unwrap_or_else(|| n.to_string()),
    }
}

/// Whether a number in `format` depends on the language of its text.
pub fn has_words(format: &str) -> bool {
    matches!(format, "ordinal" | "cardinalText" | "ordinalText")
}

/// Issue #889 — `n` by the pattern of `<w:numFmt w:val="custom" w:format>`,
/// which shows the first numbers (`001, 002, 003, ...`). Its first entry
/// decides, as an XSLT `format` token does (ECMA-376 §17.9.17): zeros and a
/// one are the least number of digits, in the digits of their script; a
/// letter is the alphabet it begins (with a `ç` behind it the Turkish one,
/// with a `й` the Bulgarian one), a Greek one the Greek numerals (issue
/// #1228, [MS-DOCX] 2.4); anything else is the format that writes 1 like this.
/// What says nothing reads as `decimal`.
pub fn spell_pattern(pattern: &str, n: i64, language: DateLanguage) -> String {
    /* The digit zero of the scripts that have ten in a row. */
    const ZEROS: [char; 9] = ['0', '٠', '۰', '०', '০', '੦', '๐', '໐', '０'];
    let first = pattern
        .split([',', '،', ';', ' '])
        .find(|entry| !entry.is_empty())
        .unwrap_or("1");
    let digits = ZEROS.into_iter().find(|zero| {
        let (end, one) = (first.chars().next_back(), *zero as u32 + 1);
        end.map(u32::from) == Some(one) && first.chars().rev().skip(1).all(|c| c == *zero)
    });
    if let Some(zero) = digits
        && n >= 0
    {
        /* The width comes from the file. */
        let width = first.chars().count().min(20);
        let own = |c: char| char::from_u32(zero as u32 + c.to_digit(10)?);
        return format!("{n:0width$}").chars().filter_map(own).collect();
    }
    let alphabet = |letters: &str| {
        let all: Vec<char> = letters.chars().collect();
        self::letters(n, &all)
    };
    match first {
        _ if n < 0 => n.to_string(),
        "a" if pattern.contains('ç') => alphabet("abcçdefgğhıijklmnoöprsştuüvyz"),
        "A" if pattern.contains('Ç') => alphabet("ABCÇDEFGĞHIİJKLMNOÖPRSŞTUÜVYZ"),
        "а" if pattern.contains('й') => alphabet("абвгдежзийклмнопрстуфхцчшщъюя"),
        "А" if pattern.contains('Й') => alphabet("АБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЮЯ"),
        "α" => greek(n, &GREEK_SMALL),
        "Α" => greek(n, &GREEK_CAPITAL),
        _ => {
            let same = |format: &&PageNumFormat| spell(format.token(), 1, language) == first;
            let format = PageNumFormat::ALL.iter().find(same).copied();
            spell(format.unwrap_or_default().token(), n, language)
        }
    }
}

/// The Greek numerals: the ones, the tens and the hundreds.
type Greek = [[&'static str; 9]; 3];
const GREEK_SMALL: Greek = [
    ["α", "β", "γ", "δ", "ε", "στ", "ζ", "η", "θ"],
    ["ι", "κ", "λ", "μ", "ν", "ξ", "ο", "π", "ϟ"],
    ["ρ", "σ", "τ", "υ", "φ", "χ", "ψ", "ω", "ϡ"],
];
const GREEK_CAPITAL: Greek = [
    ["Α", "Β", "Γ", "Δ", "Ε", "ΣΤ", "Ζ", "Η", "Θ"],
    ["Ι", "Κ", "Λ", "Μ", "Ν", "Ξ", "Ο", "Π", "Ϟ"],
    ["Ρ", "Σ", "Τ", "Υ", "Φ", "Χ", "Ψ", "Ω", "Ϡ"],
];

/// `n` in Greek numerals, nothing for 0: 11 is `ια`. The thousands are the
/// ones with a comma in front, and behind 9999 the numbers begin again.
fn greek(n: i64, letters: &Greek) -> String {
    const LAST: i64 = 9_999;
    if n < 1 {
        return String::new();
    }
    let n = (n - 1) % LAST + 1;
    let mut out = String::new();
    for (value, comma, row) in [(1000, ",", 0), (100, "", 2), (10, "", 1), (1, "", 0)] {
        let digit = usize::try_from(n / value % 10).unwrap_or_default();
        if let Some(letter) = digit.checked_sub(1).and_then(|i| letters[row].get(i)) {
            out.push_str(comma);
            out.push_str(letter);
        }
    }
    out
}

/// Letter number `n` of `alphabet`; past its end the letters REPEAT — 26 is
/// `z`, 27 `aa`, 28 `bb`, 53 `aaa` — it is not a base-26 number.
fn letters<T: std::fmt::Display>(n: i64, alphabet: &[T]) -> String {
    if n > i64::from(MAX_LETTER_COUNTER) {
        return n.to_string();
    }
    let Some(index) = usize::try_from(n).ok().and_then(|n| n.checked_sub(1)) else {
        return String::new();
    };
    let letter = alphabet[index % alphabet.len()].to_string();
    letter.repeat(index / alphabet.len() + 1)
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

/// The Hebrew numeral `n`, nothing for 0; the thousands are written as the
/// ones are, past 9 999 digits. 15 and 16 are written 9 + 6 and 9 + 7.
fn hebrew_numeral(n: i64) -> String {
    if n > 9_999 {
        return n.to_string();
    }
    let mut out = match n / 1000 {
        0 => String::new(),
        thousands => hebrew_numeral(thousands),
    };
    let mut left = n % 1000;
    for (value, letter) in HEBREW {
        if left >= value && !(value == 10 && (15..=16).contains(&left)) {
            out.push(letter);
            left -= value;
        }
    }
    out
}

/// Letter number `n` of the Hebrew alphabet; past its 22 letters the last
/// one, tav, comes as often as the alphabet was gone through and then the
/// letter of the rest (23 is `תא`).
fn hebrew_letters(n: i64) -> String {
    if n > i64::from(MAX_LETTER_COUNTER) {
        return n.to_string();
    }
    let alphabet: Vec<char> = HEBREW.iter().rev().map(|&(_, c)| c).take(22).collect();
    let Some(index) = usize::try_from(n).ok().and_then(|n| n.checked_sub(1)) else {
        return String::new();
    };
    let last = alphabet[alphabet.len() - 1];
    let mut out: String = std::iter::repeat_n(last, index / alphabet.len()).collect();
    out.push(alphabet[index % alphabet.len()]);
    out
}

/// `n` as an ordinal number in digits (`1st`, `1er`). The marks are those of
/// Unicode CLDR 48; a language that is not listed has the English ones.
fn ordinal(n: i64, tag: &str) -> String {
    let suffix = match tag {
        "fr" if n == 1 => "er",
        "fr" => "e",
        "es" => ".º",
        "it" | "pt" => "º",
        "ar" | "de" | "fa" | "hi" | "tr" => ".",
        "id" => return format!("ke-{n}"),
        "th" => return format!("ที่ {n}"),
        "vi" => return format!("thứ {n}"),
        _ => match (n % 100, n % 10) {
            (11..=13, _) => "th",
            (_, 1) => "st",
            (_, 2) => "nd",
            (_, 3) => "rd",
            _ => "th",
        },
    };
    format!("{n}{suffix}")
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

/// `words` with its first letter a capital one, as Word starts them.
fn capitalized(words: String, tag: &str) -> String {
    let mut chars = words.chars();
    match chars.next() {
        Some('i') if tag == "tr" => format!("İ{}", chars.as_str()),
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => words,
    }
}

/// One row per `ST_NumberFormat` value: the variant and its token.
macro_rules! page_number_formats {
    ($($variant:ident = $token:literal,)*) => {
        /// The number format of page numbers (`<w:pgNumType w:fmt>`) and of
        /// note marks (`<w:numFmt>` in the note properties): every
        /// `ST_NumberFormat` value, so a section or a note setting the
        /// editor re-writes keeps the one it had. `custom` alone is
        /// missing: it means nothing without its `w:format` pattern, which
        /// a list level and the notes hold beside it ([`spell_pattern`]).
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
    /// The number `n` as this format writes it ([`spell`]) in a document in
    /// `language` ([`crate::DocumentTree::text_language`]).
    pub fn render(self, n: u32, language: DateLanguage) -> String {
        spell(self.token(), i64::from(n), language)
    }
}

#[cfg(test)]
#[path = "counter_format_tests.rs"]
mod tests;
