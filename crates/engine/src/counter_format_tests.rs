use super::*;
use crate::ArabicMonths;
use crate::numbering::NumFmt;

const ENGLISH: DateLanguage = DateLanguage::English;
const ARABIC: DateLanguage = DateLanguage::Arabic(ArabicMonths::Standard);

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
            assert_eq!(spell(format, n, ENGLISH), *shown, "{format} {n}");
            /* A list marker, a page number and a note mark alike. */
            let list = NumFmt::from_token(format).spell(n as i32, ENGLISH);
            assert_eq!(list, *shown);
            let page = PageNumFormat::from_token(format).render(n as u32, ENGLISH);
            assert_eq!(page, *shown);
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
        ("hebrew1", 500, "ך"),
        ("hebrew1", 999, "ץצט"),
        ("hebrew1", 1000, "א"),
        ("hebrew1", 5785, "הןפה"),
        ("hebrew1", 10_000, "10000"),
        ("hebrew2", 11, "כ"),
        ("hebrew2", 22, "ת"),
        ("hebrew2", 23, "תא"),
        ("hebrew2", 45, "תתא"),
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
        /* Word counts in digits here too (d, t). */
        ("bahtText", 7, "7"),
        ("dollarText", 7, "7"),
        /* Below zero there are only digits. */
        ("upperRoman", -3, "-3"),
        ("decimalZero", -3, "-3"),
    ] {
        assert_eq!(spell(format, n, ENGLISH), shown, "{format} {n}");
    }
    for format in PageNumFormat::ALL {
        for n in [0, 1, 27, 4000, i64::from(MAX_LETTER_COUNTER), i64::MAX] {
            for language in [ENGLISH, ARABIC] {
                assert!(spell(format.token(), n, language).chars().count() <= 3_642);
            }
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
        for language in [ENGLISH, ARABIC] {
            let page = format.render(30, language);
            assert_eq!(list.spell(30, language), page, "{}", format.token());
        }
    }
}

/// Issue #889 — a pattern of its own: Word's `001, 002, 003, ...` and the
/// alphabets no standard format has.
#[test]
fn a_custom_format_goes_on_as_its_pattern_starts() {
    let arabic_words = "الأول, الثاني, الثالث, ...";
    for (pattern, n, shown) in [
        ("001, 002, 003, ...", 7, "007"),
        ("001, 002, 003, ...", 1234, "1234"),
        ("0001, 0002, 0003, ...", 12, "0012"),
        ("00001, 00002, 00003, ...", 0, "00000"),
        ("٠١, ٠٢, ٠٣, ...", 12, "١٢"),
        ("a, b, c, ...", 28, "bb"),
        ("a, b, c, ç, ...", 4, "ç"),
        ("A, B, C, Ç, ...", 30, "AA"),
        ("α, β, γ, ...", 3, "γ"),
        ("Α, Β, Γ, ...", 24, "ΚΔ"),
        ("а, б, в, ...", 3, "в"),
        ("i, ii, iii, ...", 4, "iv"),
        ("①, ②, ③, ...", 5, "⑤"),
        ("1st, 2nd, 3rd, ...", 3, "3rd"),
        (arabic_words, 2, "الثاني"),
        ("", 5, "5"),
        ("nonsense", 5, "5"),
        ("001, 002, 003, ...", -5, "-5"),
    ] {
        let language = if pattern == arabic_words {
            ARABIC
        } else {
            ENGLISH
        };
        assert_eq!(spell_pattern(pattern, n, language), shown, "{pattern} {n}");
    }
    /* The width comes from the file. */
    let wide = format!("{}1", "0".repeat(60_000));
    assert_eq!(spell_pattern(&wide, 5, ENGLISH).len(), 20);
}

/// Issue #1228 — Word's Greek patterns are the Greek numerals, its Bulgarian
/// ones an alphabet of 29 letters ([MS-DOCX] 2.4).
#[test]
fn greek_and_bulgarian_patterns_count_as_word_does() {
    for (n, small, capital) in [
        (0, "", ""),
        (1, "α", "Α"),
        (6, "στ", "ΣΤ"),
        (9, "θ", "Θ"),
        (10, "ι", "Ι"),
        (11, "ια", "ΙΑ"),
        (16, "ιστ", "ΙΣΤ"),
        (90, "ϟ", "Ϟ"),
        (99, "ϟθ", "ϞΘ"),
        (105, "ρε", "ΡΕ"),
        (999, "ϡϟθ", "ϠϞΘ"),
        (1000, ",α", ",Α"),
        (2026, ",βκστ", ",ΒΚΣΤ"),
        (9999, ",θϡϟθ", ",ΘϠϞΘ"),
        (10_000, "α", "Α"),
    ] {
        assert_eq!(spell_pattern("α, β, γ, ...", n, ENGLISH), small, "{n}");
        assert_eq!(spell_pattern("Α, Β, Γ, ...", n, ENGLISH), capital, "{n}");
    }
    assert_eq!(spell_pattern("α, β, γ, ...", -6, ENGLISH), "-6");
    for (n, small, capital) in [
        (1, "а", "А"),
        (10, "й", "Й"),
        (11, "к", "К"),
        (27, "ъ", "Ъ"),
        (28, "ю", "Ю"),
        (29, "я", "Я"),
        (30, "аа", "АА"),
    ] {
        assert_eq!(spell_pattern("а, й, к, ...", n, ENGLISH), small, "{n}");
        assert_eq!(spell_pattern("А, Й, К, ...", n, ENGLISH), capital, "{n}");
    }
}
