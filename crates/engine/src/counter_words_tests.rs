use super::*;
use crate::DateLanguage;

/// Counting and ordering words a reader of each language would write.
#[test]
fn numbers_in_words() {
    for (tag, n, one, order) in [
        ("ar", 1, "واحد", "الأول"),
        ("ar", 2, "اثنان", "الثاني"),
        ("ar", 10, "عشرة", "العاشر"),
        ("ar", 11, "أحد عشر", "الحادي عشر"),
        ("ar", 12, "اثنا عشر", "الثاني عشر"),
        ("ar", 13, "ثلاثة عشر", "الثالث عشر"),
        ("ar", 20, "عشرون", "العشرون"),
        ("ar", 21, "واحد وعشرون", "الحادي والعشرون"),
        ("ar", 35, "خمسة وثلاثون", "الخامس والثلاثون"),
        ("ar", 100, "مائة", "المائة"),
        ("ar", 101, "مائة وواحد", "الأول بعد المائة"),
        ("ar", 200, "مائتان", "المائتان"),
        (
            "ar",
            225,
            "مائتان وخمسة وعشرون",
            "الخامس والعشرون بعد المائتين",
        ),
        ("ar", 1000, "ألف", "الألف"),
        (
            "ar",
            1447,
            "ألف وأربعمائة وسبعة وأربعون",
            "السابع والأربعون بعد الأربعمائة بعد الألف",
        ),
        ("fr", 1, "un", "premier"),
        ("fr", 21, "vingt et un", "vingt et unième"),
        ("fr", 71, "soixante et onze", "soixante et onzième"),
        ("fr", 80, "quatre-vingts", "quatre-vingtième"),
        ("fr", 81, "quatre-vingt-un", "quatre-vingt-unième"),
        (
            "fr",
            99,
            "quatre-vingt-dix-neuf",
            "quatre-vingt-dix-neuvième",
        ),
        ("fr", 100, "cent", "centième"),
        ("fr", 201, "deux cent un", "deux cent unième"),
        ("fr", 1000, "mille", "millième"),
        ("de", 1, "eins", "erste"),
        ("de", 7, "sieben", "siebte"),
        ("de", 21, "einundzwanzig", "einundzwanzigste"),
        ("de", 101, "einhunderteins", "einhunderterste"),
        ("es", 21, "veintiuno", "vigésimo primero"),
        ("es", 100, "cien", "centésimo"),
        ("it", 3, "tre", "terzo"),
        ("it", 28, "ventotto", "ventottesimo"),
        ("pt", 3, "três", "terceiro"),
        ("pt", 45, "quarenta e cinco", "quadragésimo quinto"),
        ("tr", 1, "bir", "birinci"),
        ("tr", 21, "yirmi bir", "yirmi birinci"),
        ("id", 1, "satu", "pertama"),
        ("id", 12, "dua belas", "kedua belas"),
        ("fa", 1, "یک", "اول"),
        ("fa", 3, "سه", "سوم"),
        ("fa", 21, "بیست و یک", "بیست و یکم"),
        ("fa", 30, "سی", "سی\u{200c}ام"),
        ("hi", 1, "एक", "पहला"),
        ("hi", 105, "एक सौ पाँच", "एक सौ पाँचवाँ"),
        ("th", 1, "หนึ่ง", "ที่หนึ่ง"),
        ("th", 21, "ยี่สิบเอ็ด", "ที่ยี่สิบเอ็ด"),
        ("vi", 1, "một", "thứ nhất"),
        ("vi", 15, "mười lăm", "thứ mười lăm"),
        ("vi", 21, "hai mươi mốt", "thứ hai mươi mốt"),
    ] {
        assert_eq!(cardinal(tag, n).as_deref(), Some(one), "{tag} {n}");
        assert_eq!(ordinal(tag, n).as_deref(), Some(order), "{tag} {n}");
    }
}

/// Every rule can be followed to its end, for any number: no mark is left in
/// the words, and none is empty.
#[test]
fn every_rule_ends_in_words() {
    let tags: std::collections::BTreeSet<&str> = SETS.keys().map(|(tag, _)| *tag).collect();
    assert_eq!(tags.len(), 12);
    let some = (0..2_100)
        .chain((2_100..=MAX_WORDS).step_by(997))
        .chain([MAX_WORDS]);
    for n in some {
        for tag in &tags {
            for word in [cardinal(tag, n), ordinal(tag, n)] {
                let word = word.unwrap_or_else(|| panic!("{tag} {n}: no words"));
                assert!(
                    !word.is_empty() && word.trim() == word,
                    "{tag} {n}: {word:?}"
                );
                let left = |c: char| "←→=[]%'".contains(c) || c.is_ascii_digit();
                assert!(!word.contains(left), "{tag} {n}: {word:?}");
            }
        }
    }
    assert_eq!(cardinal("fr", MAX_WORDS + 1), None);
    assert_eq!(cardinal("fr", -1), None);
    assert_eq!(cardinal("en", 1), None);
}

/// The formats of a list say them with a capital letter, in the language of
/// the text; the counting formats in their own.
#[test]
fn the_number_formats_that_are_words() {
    let arabic = DateLanguage::for_tag("ar-SA");
    let spell = super::super::spell;
    assert_eq!(spell("ordinalText", 3, arabic), "الثالث");
    assert_eq!(spell("cardinalText", 3, arabic), "ثلاثة");
    assert_eq!(spell("cardinalText", 3, DateLanguage::English), "Three");
    assert_eq!(spell("hindiCounting", 2, arabic), "दो");
    assert_eq!(spell("thaiCounting", 2, DateLanguage::English), "สอง");
    assert_eq!(spell("vietnameseCounting", 2, DateLanguage::English), "hai");
    assert_eq!(super::super::capitalized("iki".into(), "tr"), "İki");
    assert_eq!(super::super::capitalized("être".into(), "fr"), "Être");
}
