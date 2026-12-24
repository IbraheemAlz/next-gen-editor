//! Issue #889 — the number formats that are a table: the digits of a script,
//! letters and signs in their order, and the numerals of East Asia. The
//! tables are those of ECMA-376 §17.18.59, corrected where Microsoft says
//! Word does otherwise (MS-OI29500 §17.18.59, the letters in the comments).

use super::letters;

/// `n` in the format `format`; `None` for one that is no table here, and for
/// a number past the end of its table (both read as digits). Empty where Word
/// writes nothing any more (j, m, n).
pub(super) fn spell(format: &str, n: i64) -> Option<String> {
    let set = |range: std::ops::RangeInclusive<char>, n: i64| {
        let i = usize::try_from(n).ok()?.checked_sub(1)?;
        range.into_iter().nth(i).map(String::from)
    };
    let list = |signs: &str, n: i64| {
        let i = usize::try_from(n).ok()?.checked_sub(1)?;
        signs.chars().nth(i).map(String::from)
    };
    let digits = |zero: char| {
        let all: Vec<char> = (zero..).take(10).collect();
        Some(in_digits(n, &all))
    };
    let named = |ten: &str| Some(in_digits(n, &ten.chars().collect::<Vec<_>>()));
    match format {
        "decimalFullWidth" | "decimalFullWidth2" => digits('０'),
        "hindiNumbers" => digits('०'),
        "thaiNumbers" => digits('๐'),
        "ideographDigital" => named(DIGITS),
        "japaneseDigitalTenThousand" if n > 9_999 => Some(String::new()),
        "japaneseDigitalTenThousand" => named(DIGITS),
        "koreanDigital2" if n > 999_999 => Some(String::new()),
        "koreanDigital2" => named("零一二三四五六七八九"),
        "taiwaneseDigital" => named("○一二三四五六七八九"),
        "koreanDigital" => named("영일이삼사오육칠팔구"),
        "decimalEnclosedCircle" => set('①'..='⑳', n),
        /* s */
        "decimalEnclosedCircleChinese" => set('①'..='⑩', n),
        "decimalEnclosedFullstop" => set('⒈'..='⒛', n),
        "decimalEnclosedParen" => set('⑴'..='⒇', n),
        "ideographEnclosedCircle" => set('㈠'..='㈩', n),
        "ideographTraditional" => list(STEMS, n),
        "ideographZodiac" => list(BRANCHES, n),
        /* The sixty pairs of a stem and a branch, then from the first again. */
        "ideographZodiacTraditional" => Some(format!("{}{}", again(STEMS, n), again(BRANCHES, n))),
        /* c, r, u: the set starts again, its letters do not repeat. */
        "aiueo" => Some(again(AIUEO, n)),
        "aiueoFullWidth" => Some(again(AIUEO_FULL, n)),
        "iroha" => Some(again(IROHA, n)),
        "irohaFullWidth" => Some(again(IROHA_FULL, n)),
        "ganada" => Some(again("가나다라마바사아자차카타파하", n)),
        "chosung" => Some(again("ㄱㄴㄷㄹㅁㅂㅅㅇㅈㅊㅋㅌㅍㅎ", n)),
        /* b: Word has the two the other way round. */
        "hindiVowels" => Some(repeated('क'..='ह', "", n)),
        "hindiConsonants" => Some(letters(n, &HINDI_VOWELS)),
        "thaiLetters" => Some(repeated('ก'..='ฮ', "ฃฅฆฤฦ", n)),
        "russianLower" => Some(repeated('а'..='я', "йъь", n)),
        "russianUpper" => Some(repeated('А'..='Я', "ЙЪЬ", n)),
        _ => numeral(format, n),
    }
}

const DIGITS: &str = "〇一二三四五六七八九";
const STEMS: &str = "甲乙丙丁戊己庚辛壬癸";
const BRANCHES: &str = "子丑寅卯辰巳午未申酉戌亥";
const HINDI_VOWELS: [&str; 18] = [
    "अ", "आ", "इ", "ई", "उ", "ऊ", "ऋ", "ऌ", "ऍ", "ऎ", "ए", "ऐ", "ऑ", "ऒ", "ओ", "औ", "अं", "अः",
];
const AIUEO: &str = "ｱｲｳｴｵｶｷｸｹｺｻｼｽｾｿﾀﾁﾂﾃﾄﾅﾆﾇﾈﾉﾊﾋﾌﾍﾎﾏﾐﾑﾒﾓﾔﾕﾖﾗﾘﾙﾚﾛﾜｦﾝ";
const AIUEO_FULL: &str =
    "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヲン";
const IROHA: &str = "ｲﾛﾊﾆﾎﾍﾄﾁﾘﾇﾙｦﾜｶﾖﾀﾚｿﾂﾈﾅﾗﾑｳヰﾉｵｸﾔﾏｹﾌｺｴﾃｱｻｷﾕﾒﾐｼヱﾋﾓｾｽﾝ";
const IROHA_FULL: &str = "イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセスン";

/// `n` digit by digit.
fn in_digits(n: i64, digits: &[char]) -> String {
    let own = |c: char| c.to_digit(10).map_or(c, |d| digits[d as usize]);
    n.to_string().chars().map(own).collect()
}

/// Sign number `n` of `signs`, from the first one again past their end;
/// nothing for 0.
fn again(signs: &str, n: i64) -> String {
    let count = signs.chars().count() as i64;
    let sign = |i: i64| signs.chars().nth((i % count) as usize);
    n.checked_sub(1)
        .filter(|i| *i >= 0)
        .and_then(sign)
        .into_iter()
        .collect()
}

/// [`letters`] over a range of them without those in `but`.
fn repeated(range: std::ops::RangeInclusive<char>, but: &str, n: i64) -> String {
    let all: Vec<char> = range.filter(|c| !but.contains(*c)).collect();
    letters(n, &all)
}

/// How a language of East Asia builds a number out of digits and powers of
/// ten.
struct Numerals {
    /// One to nine.
    digits: &'static str,
    /// Ten, a hundred, a thousand, ten thousand.
    powers: [char; 4],
    /// What stands for a gap (`一百〇五`); nothing when `None`.
    gap: Option<char>,
    /// A one in front of ten, hundred, thousand: `一百`, not `百`.
    ones: Ones,
    max: i64,
}

#[derive(Clone, Copy, PartialEq)]
enum Ones {
    Always,
    /// Not where the number starts with ten to nineteen: `十一`, `一百一十`.
    NotLeadingTen,
    Never,
}

/// `n` in the numerals of `format`, `None` for a format without any and for
/// 0; empty past the largest number Word writes with them.
fn numeral(format: &str, n: i64) -> Option<String> {
    let chinese = Numerals {
        digits: "一二三四五六七八九",
        powers: ['十', '百', '千', '万'],
        gap: Some('〇'),
        ones: Ones::NotLeadingTen,
        max: 999_999,
    };
    let legal = Numerals {
        digits: "壹贰叁肆伍陆柒捌玖",
        powers: ['拾', '佰', '仟', '萬'],
        gap: Some('零'),
        ones: Ones::Always,
        ..chinese
    };
    let korean = Numerals {
        digits: "일이삼사오육칠팔구",
        powers: ['십', '백', '천', '만'],
        gap: None,
        ones: Ones::Never,
        ..chinese
    };
    let numerals = match format {
        /* From a hundred on digit by digit. */
        "chineseCounting" | "taiwaneseCounting" if n >= 100 => {
            return spell("taiwaneseDigital", n);
        }
        "chineseCounting" | "taiwaneseCounting" | "chineseCountingThousand" => chinese,
        "taiwaneseCountingThousand" => Numerals {
            powers: ['十', '百', '千', '萬'],
            gap: Some('零'),
            ..chinese
        },
        /* q */
        "chineseLegalSimplified" => legal,
        /* v, z */
        "ideographLegalTraditional" => Numerals {
            digits: "壹貳叁肆伍陸柒捌玖",
            ..legal
        },
        "japaneseCounting" => Numerals {
            gap: None,
            ones: Ones::Never,
            ..chinese
        },
        "japaneseLegal" if n > 99_999_999 => return None,
        "japaneseLegal" => Numerals {
            digits: "壱弐参四伍六七八九",
            powers: ['拾', '百', '阡', '萬'],
            gap: None,
            max: 99_999_999,
            ..legal
        },
        "koreanCounting" => korean,
        "koreanLegal" if (1..100).contains(&n) => {
            const TENS: [&str; 10] = [
                "", "열", "스물", "서른", "마흔", "쉰", "예순", "일흔", "여든", "아흔",
            ];
            const ONES: [&str; 10] = [
                "", "하나", "둘", "셋", "넷", "다섯", "여섯", "일곱", "여덟", "아홉",
            ];
            let n = n as usize;
            return Some(format!("{}{}", TENS[n / 10], ONES[n % 10]));
        }
        /* bb */
        "koreanLegal" => Numerals {
            max: 9_999_999,
            ..korean
        },
        _ => return None,
    };
    match n {
        0 => None,
        n if n > numerals.max => Some(String::new()),
        n => Some(numerals.write(n)),
    }
}

impl Numerals {
    fn write(&self, n: i64) -> String {
        let (myriads, rest) = (n / 10_000, n % 10_000);
        if myriads == 0 {
            return self.group(rest, true);
        }
        let mut out = match myriads {
            /* Ten thousand is `만`, but `一万`. */
            1 if self.powers[3] == '만' => String::new(),
            _ => self.group(myriads, true),
        };
        out.push(self.powers[3]);
        if rest > 0 {
            /* e: Word writes no zero for the missing thousands of a number
            between ten and a hundred thousand. */
            if rest < 1_000 && myriads >= 10 {
                out.extend(self.gap);
            }
            out.push_str(&self.group(rest, false));
        }
        out
    }

    fn digit(&self, d: i64) -> String {
        let digit = usize::try_from(d - 1).ok();
        digit
            .and_then(|i| self.digits.chars().nth(i))
            .into_iter()
            .collect()
    }

    /// One to 9 999; `leading` when the number starts here.
    fn group(&self, n: i64, leading: bool) -> String {
        let mut out = String::new();
        let mut gap = false;
        for (value, power) in [(1000, 2), (100, 1), (10, 0), (1, usize::MAX)] {
            let d = n / value % 10;
            if d == 0 {
                gap = !out.is_empty();
                continue;
            }
            if std::mem::take(&mut gap) {
                out.extend(self.gap);
            }
            let one = match self.ones {
                _ if d > 1 || value == 1 => true,
                Ones::Always => true,
                Ones::Never => false,
                Ones::NotLeadingTen => !(leading && value == 10 && out.is_empty()),
            };
            if one {
                out.push_str(&self.digit(d));
            }
            out.extend(self.powers.get(power));
        }
        out
    }
}

#[cfg(test)]
#[path = "counter_sets_tests.rs"]
mod tests;
