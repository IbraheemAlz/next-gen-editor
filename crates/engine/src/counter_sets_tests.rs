use super::super::spell;
use crate::DateLanguage;

fn row(format: &str, numbers: &[i64], shown: &[&str]) {
    for (n, shown) in numbers.iter().zip(shown) {
        assert_eq!(
            spell(format, *n, DateLanguage::English),
            *shown,
            "{format} {n}"
        );
    }
    assert_eq!(numbers.len(), shown.len());
}

/// ECMA-376 §17.18.59: the digits of a script, and signs that end in digits.
#[test]
fn digits_and_enclosed_numbers() {
    row("hindiNumbers", &[1, 2, 10, 1990], &["१", "२", "१०", "१९९०"]);
    row("thaiNumbers", &[1, 25], &["๑", "๒๕"]);
    row("decimalFullWidth", &[1, 10], &["１", "１０"]);
    row("decimalFullWidth2", &[3], &["３"]);
    row("decimalHalfWidth", &[12], &["12"]);
    row("ideographDigital", &[1, 10, 105], &["一", "一〇", "一〇五"]);
    row(
        "japaneseDigitalTenThousand",
        &[10, 9_999, 10_000],
        &["一〇", "九九九九", ""],
    );
    row("taiwaneseDigital", &[10], &["一○"]);
    row("koreanDigital", &[10, 25], &["일영", "이오"]);
    row("koreanDigital2", &[10, 1_000_000], &["一零", ""]);
    row("decimalEnclosedCircle", &[1, 20, 21], &["①", "⑳", "21"]);
    /* s: Word goes on in digits after ten. */
    row("decimalEnclosedCircleChinese", &[10, 11], &["⑩", "11"]);
    row("decimalEnclosedFullstop", &[1, 20, 21], &["⒈", "⒛", "21"]);
    row("decimalEnclosedParen", &[1, 20, 21], &["⑴", "⒇", "21"]);
    row("ideographEnclosedCircle", &[1, 10, 11], &["㈠", "㈩", "11"]);
    row("ideographTraditional", &[1, 10, 11], &["甲", "癸", "11"]);
    row("ideographZodiac", &[1, 12, 13], &["子", "亥", "13"]);
}

/// Letters in their order: some sets start again (c, r, u), the others
/// repeat their letters.
#[test]
fn letters_of_other_scripts() {
    row(
        "ideographZodiacTraditional",
        &[1, 2, 11, 60, 61],
        &["甲子", "乙丑", "甲戌", "癸亥", "甲子"],
    );
    row("aiueo", &[1, 2, 45, 46, 47], &["ｱ", "ｲ", "ｦ", "ﾝ", "ｱ"]);
    row("aiueoFullWidth", &[1, 46, 48], &["ア", "ン", "イ"]);
    row("iroha", &[1, 25, 48, 49], &["ｲ", "ヰ", "ﾝ", "ｲ"]);
    row("irohaFullWidth", &[2, 48, 49], &["ロ", "ン", "イ"]);
    row("ganada", &[1, 14, 15], &["가", "하", "가"]);
    row("chosung", &[1, 14, 16], &["ㄱ", "ㅎ", "ㄴ"]);
    /* b: the two are the other way round in Word, whose page shows क ख. */
    row("hindiVowels", &[1, 2, 37, 38], &["क", "ख", "ह", "कक"]);
    row(
        "hindiConsonants",
        &[1, 16, 17, 18, 19],
        &["अ", "औ", "अं", "अः", "अअ"],
    );
    row(
        "thaiLetters",
        &[1, 2, 3, 4, 41, 42],
        &["ก", "ข", "ค", "ง", "ฮ", "กก"],
    );
    row(
        "russianLower",
        &[1, 10, 26, 29, 30],
        &["а", "к", "ы", "я", "аа"],
    );
    row("russianUpper", &[1, 2, 29], &["А", "Б", "Я"]);
    for (format, _) in [("aiueo", 0), ("ganada", 0), ("thaiLetters", 0)] {
        assert_eq!(spell(format, 0, DateLanguage::English), "", "{format}");
    }
}

/// The numerals of East Asia, gaps and leading ones as each writes them.
#[test]
fn numerals_of_east_asia() {
    let numbers = [
        1, 10, 11, 20, 21, 100, 105, 110, 1_005, 1_050, 10_000, 12_345,
    ];
    let chinese = [
        "一",
        "十",
        "十一",
        "二十",
        "二十一",
        "一百",
        "一百〇五",
        "一百一十",
        "一千〇五",
        "一千〇五十",
        "一万",
        "一万二千三百四十五",
    ];
    row("chineseCountingThousand", &numbers, &chinese);
    let taiwanese = chinese.map(|s| s.replace('〇', "零").replace('万', "萬"));
    let taiwanese: Vec<&str> = taiwanese.iter().map(String::as_str).collect();
    row("taiwaneseCountingThousand", &numbers, &taiwanese);
    /* e: no zero for the missing thousands below a hundred thousand. */
    row(
        "chineseCountingThousand",
        &[10_500, 100_500, 1_000_000],
        &["一万五百", "十万〇五百", ""],
    );
    for format in ["chineseCounting", "taiwaneseCounting"] {
        row(
            format,
            &[10, 21, 99, 100, 101],
            &["十", "二十一", "九十九", "一○○", "一○一"],
        );
    }
    row(
        "chineseLegalSimplified",
        &[3, 10, 11, 105, 1_000, 20_000],
        &["叁", "壹拾", "壹拾壹", "壹佰零伍", "壹仟", "贰萬"],
    );
    row(
        "ideographLegalTraditional",
        &[2, 6, 15, 208],
        &["貳", "陸", "壹拾伍", "貳佰零捌"],
    );
    row(
        "japaneseCounting",
        &[10, 11, 100, 105, 110, 1_000, 2_026, 10_000],
        &[
            "十",
            "十一",
            "百",
            "百五",
            "百十",
            "千",
            "二千二十六",
            "一万",
        ],
    );
    row(
        "japaneseLegal",
        &[1, 10, 23, 1_000, 10_000],
        &["壱", "壱拾", "弐拾参", "壱阡", "壱萬"],
    );
    row(
        "koreanCounting",
        &[1, 10, 11, 21, 100, 1_234, 10_000, 20_001],
        &[
            "일",
            "십",
            "십일",
            "이십일",
            "백",
            "천이백삼십사",
            "만",
            "이만일",
        ],
    );
    /* bb: from a hundred on as koreanCounting. */
    row(
        "koreanLegal",
        &[1, 10, 11, 20, 99, 100, 101, 9_999_999, 10_000_000],
        &[
            "하나",
            "열",
            "열하나",
            "스물",
            "아흔아홉",
            "백",
            "백일",
            "구백구십구만구천구백구십구",
            "",
        ],
    );
}
