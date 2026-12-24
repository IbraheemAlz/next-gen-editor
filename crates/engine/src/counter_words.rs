//! Issue #889 — numbers in words, in the language of the text around them:
//! `cardinalText` (`One`, `واحد`), `ordinalText` (`First`, `الأول`) and the
//! counting formats of Hindi, Thai and Vietnamese. English is spelled in
//! [`super`], every other language by the rules in `number_words.txt`.
//!
//! The file holds rule sets in the notation of Unicode's rule-based number
//! formats ([UTS #35 part 3, RBNF][rbnf]), the part of it a counter needs.
//! `@fr` opens a language, `%name` a set, and every other line is a rule:
//! the first number it is for, then its text. In the text, with `d` the
//! largest power of ten (of `r` in `61/20`, r = 20) not above that number:
//!
//! - `←←` is `n / d`, `→→` the rest `n % d`, both spelled by the same set;
//!   `←%x←`, `→%x→` by the set `%x`, and `=%x=` is `n` itself by it;
//! - `[…]` is left out when there is no rest;
//! - an apostrophe in front keeps the blank behind it.
//!
//! [rbnf]: https://unicode.org/reports/tr35/tr35-numbers.html#Rule-Based_Number_Formatting

use std::collections::HashMap;
use std::sync::LazyLock;

const DATA: &str = include_str!("number_words.txt");

/// Above this no language here has a rule, and Word writes nothing
/// (MS-OI29500 §17.18.59).
pub(super) const MAX_WORDS: i64 = 999_999;

struct Rule {
    from: i64,
    divisor: i64,
    text: &'static str,
}

/// The sets by language and name, each in the order of its numbers.
static SETS: LazyLock<HashMap<(&str, &str), Vec<Rule>>> = LazyLock::new(|| {
    let mut sets: HashMap<(&str, &str), Vec<Rule>> = HashMap::new();
    let (mut language, mut set) = ("", "");
    for line in DATA.lines() {
        if let Some(tag) = line.strip_prefix('@') {
            language = tag;
        } else if let Some(name) = line.strip_prefix('%') {
            set = name;
        } else if let Some((from, text)) = line.split_once(' ')
            && !from.starts_with('#')
        {
            let (from, radix) = from.split_once('/').unwrap_or((from, "10"));
            let (from, radix): (i64, i64) =
                (from.parse().unwrap_or(0), radix.parse().unwrap_or(10));
            let mut divisor = 1;
            while divisor * radix <= from {
                divisor *= radix;
            }
            sets.entry((language, set)).or_default().push(Rule {
                from,
                divisor,
                text: text.strip_prefix('\'').unwrap_or(text),
            });
        }
    }
    sets
});

/// `n` as the language `tag` (`fr`) counts it; `None` for a language with no
/// rules here, and for a number outside `0..=`[`MAX_WORDS`].
pub(super) fn cardinal(tag: &str, n: i64) -> Option<String> {
    words(tag, "cardinal", n)
}

/// `n` as the language `tag` puts things in order (`premier`).
pub(super) fn ordinal(tag: &str, n: i64) -> Option<String> {
    words(tag, "ordinal", n)
}

fn words(tag: &str, set: &str, n: i64) -> Option<String> {
    if !(0..=MAX_WORDS).contains(&n) {
        return None;
    }
    let mut out = String::new();
    write(tag, set, n, &mut out).then_some(out)
}

/// Append `n` as `set` spells it; `false` when it has no rule for it.
fn write(tag: &str, set: &str, n: i64, out: &mut String) -> bool {
    let Some(rules) = SETS.get(&(tag, set)) else {
        return false;
    };
    let above = rules.partition_point(|r| r.from <= n);
    let Some(mut rule) = above.checked_sub(1).map(|i| &rules[i]) else {
        return false;
    };
    /* A round number belongs to the rule in front of one that is about the
    rest and does not start round (`200` is no `101 …`). */
    if rule.text.contains('→')
        && n % rule.divisor == 0
        && rule.from % rule.divisor != 0
        && above > 1
    {
        rule = &rules[above - 2];
    }
    let mut left = rule.text;
    while let Some(at) = left.find(['←', '→', '=', '[', ']']) {
        out.push_str(&left[..at]);
        let mark = left[at..].chars().next().unwrap_or(']');
        left = &left[at + mark.len_utf8()..];
        let value = match mark {
            '[' if n % rule.divisor == 0 => {
                left = left.split_once(']').map_or("", |(_, behind)| behind);
                continue;
            }
            '[' | ']' => continue,
            '←' => n / rule.divisor,
            '→' => n % rule.divisor,
            _ => n,
        };
        let Some((name, behind)) = left.split_once(mark) else {
            return false;
        };
        left = behind;
        if !write(tag, name.strip_prefix('%').unwrap_or(set), value, out) {
            return false;
        }
    }
    out.push_str(left);
    true
}

#[cfg(test)]
#[path = "counter_words_tests.rs"]
mod tests;
