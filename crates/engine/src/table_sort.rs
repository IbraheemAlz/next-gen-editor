//! Issue #864 — Word's Sort for the rows of a table.
//!
//! Up to three keys, each a grid column read as text, a number or a date.
//! The sort is stable: rows equal on every key keep their order. Rows that
//! repeat as header rows never move, nor does the first row when the user
//! says it is a heading. A table with vertically merged cells is refused
//! ([`SortRefusal::VerticalMerge`]), as Word refuses it: its rows are not
//! independent.
//!
//! ## The order of text
//!
//! There is no collation library in the dependency tree, so text is
//! compared by a documented rule ([`collation_key`]): letter case, accents
//! on Latin letters, Arabic vowel marks and the tatweel do not count; the
//! alef forms (أ إ آ ٱ) are one letter, as are ي / ى; digits of every script
//! are the same digits and come before letters; and the letters stand in
//! Unicode order, which for Arabic is the alphabet. Texts equal by that
//! rule fall back to their exact spelling. Empty cells come first, last in
//! a descending sort.

use crate::{BlockPath, CellMove, DocumentTree, Table, VMergeRole};
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortKind {
    #[default]
    Text,
    Number,
    Date,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SortKey {
    /// Grid column.
    pub column: u32,
    pub kind: SortKind,
    pub descending: bool,
}

/// Why a table cannot be sorted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortRefusal {
    /// The path addresses no table.
    NoTable,
    /// A cell spans several rows.
    VerticalMerge,
    /// No key, more than three, or a column the table does not have.
    BadKeys,
}

/// Word's dialog has three lines.
pub const MAX_SORT_KEYS: usize = 3;

/// What a cell compares by.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    /// Nothing the kind can read: before everything else.
    None,
    Text(String, String),
    Number(f64),
    /// Year, month, day.
    Date(i32, u32, u32),
}

impl Value {
    fn read(kind: SortKind, text: &str) -> Self {
        let text = text.trim();
        match kind {
            SortKind::Text if text.is_empty() => Value::None,
            SortKind::Text => Value::Text(collation_key(text), text.to_owned()),
            SortKind::Number => first_number(text).map_or(Value::None, Value::Number),
            SortKind::Date => read_date(text).map_or(Value::None, |(y, m, d)| Value::Date(y, m, d)),
        }
    }

    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Value::None, Value::None) => Ordering::Equal,
            (Value::None, _) => Ordering::Less,
            (_, Value::None) => Ordering::Greater,
            (Value::Text(a, x), Value::Text(b, y)) => a.cmp(b).then_with(|| x.cmp(y)),
            (Value::Number(a), Value::Number(b)) => a.total_cmp(b),
            (Value::Date(a, b, c), Value::Date(x, y, z)) => (a, b, c).cmp(&(x, y, z)),
            /* One key reads every cell the same way. */
            _ => Ordering::Equal,
        }
    }
}

/// The value of a decimal digit of any script Word writes numbers in.
fn digit(c: char) -> Option<u32> {
    match c {
        '0'..='9' => Some(c as u32 - '0' as u32),
        '\u{0660}'..='\u{0669}' => Some(c as u32 - 0x0660),
        '\u{06F0}'..='\u{06F9}' => Some(c as u32 - 0x06F0),
        _ => None,
    }
}

/// `text` as it is ordered (module docs).
pub(crate) fn collation_key(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if let Some(d) = digit(c) {
            out.push(char::from(b'0' + d as u8));
            continue;
        }
        match c {
            /* Vowel marks, the superscript alef, tatweel, combining accents. */
            '\u{0610}'..='\u{061A}'
            | '\u{064B}'..='\u{065F}'
            | '\u{0670}'
            | '\u{06D6}'..='\u{06ED}'
            | '\u{0640}'
            | '\u{0300}'..='\u{036F}' => {}
            'أ' | 'إ' | 'آ' | 'ٱ' => out.push('ا'),
            'ى' => out.push('ي'),
            _ => out.extend(c.to_lowercase().map(without_accent)),
        }
    }
    out
}

/// The letter under a precomposed Latin letter (Latin-1 and the common
/// Latin Extended-A ones).
fn without_accent(c: char) -> char {
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ĺ' | 'ļ' | 'ľ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'ţ' | 'ť' => 't',
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    }
}

/// The first number in `text`: digits of any script, `,` / `٬` between
/// thousands, `.` / `٫` before the decimals, a leading minus or
/// parentheses around it for a negative amount. A currency sign or a unit
/// beside it does not matter.
pub(crate) fn first_number(text: &str) -> Option<f64> {
    let chars: Vec<char> = text.chars().collect();
    let first = chars.iter().position(|&c| digit(c).is_some())?;
    let point = |c: char| matches!(c, '.' | '٫');
    let start = if first > 0 && point(chars[first - 1]) {
        first - 1
    } else {
        first
    };
    let negative = chars[..start]
        .iter()
        .rev()
        .find(|c| !c.is_whitespace() && !is_currency(**c))
        .is_some_and(|c| matches!(c, '-' | '\u{2212}' | '('));
    let mut number = String::new();
    let mut seen_point = false;
    for (i, &c) in chars.iter().enumerate().skip(start) {
        if let Some(d) = digit(c) {
            number.push(char::from(b'0' + d as u8));
        } else if point(c) && !seen_point && chars.get(i + 1).is_some_and(|&n| digit(n).is_some()) {
            number.push('.');
            seen_point = true;
        } else if matches!(c, ',' | '٬')
            && !seen_point
            && chars.get(i + 1).is_some_and(|&n| digit(n).is_some())
        {
        } else {
            break;
        }
    }
    number
        .parse::<f64>()
        .ok()
        .map(|n| if negative { -n } else { n })
}

fn is_currency(c: char) -> bool {
    matches!(
        c,
        '$' | '£' | '¥' | '€' | '\u{20A0}'..='\u{20CF}' | '\u{FDFC}'
    )
}

/// A date: `2026-12-24`, or day, month and year in any of the usual
/// separators. With numbers only, the day comes first unless that cannot
/// be (`12/24/2026`); a month may be named in English or Arabic. A year of
/// two digits is in 1930–2029, as in Word.
pub(crate) fn read_date(text: &str) -> Option<(i32, u32, u32)> {
    let mut numbers: Vec<(u32, usize)> = Vec::new();
    let mut month: Option<(u32, usize)> = None;
    let mut order = 0;
    let mut word = String::new();
    let mut number: Option<(u32, usize)> = None;
    for c in text.chars().chain(std::iter::once(' ')) {
        if let Some(d) = digit(c) {
            let (n, len) = number.unwrap_or((0, 0));
            number = Some((n.saturating_mul(10).saturating_add(d), len + 1));
            continue;
        }
        if let Some((n, len)) = number.take() {
            numbers.push((n, len));
            order += 1;
        }
        if c.is_alphabetic() {
            word.push(c);
        } else if !word.is_empty() {
            if let Some(m) = month_named(&std::mem::take(&mut word)) {
                month = month.or(Some((m, order)));
            }
            word.clear();
        }
    }
    let year = |(n, len): (u32, usize)| {
        let n = i32::try_from(n).ok()?;
        Some(match (len, n) {
            (1 | 2, 0..=29) => 2000 + n,
            (1 | 2, _) => 1900 + n,
            _ => n,
        })
    };
    let (y, m, d) = match (month, numbers.as_slice()) {
        (Some((m, _)), &[a, b, ..]) if a.1 >= 3 => (year(a)?, m, b.0),
        (Some((m, _)), &[d, y, ..]) => (year(y)?, m, d.0),
        (Some((m, _)), &[y]) => (year(y)?, m, 1),
        (None, &[a, b, c, ..]) if a.1 >= 3 => (year(a)?, b.0, c.0),
        (None, &[a, b, c, ..]) if b.0 > 12 => (year(c)?, a.0, b.0),
        (None, &[a, b, c, ..]) => (year(c)?, b.0, a.0),
        _ => return None,
    };
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

fn month_named(word: &str) -> Option<u32> {
    const ENGLISH: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    /* The names of Egypt and the Gulf, then those of the Levant. */
    const ARABIC: [&[&str]; 12] = [
        &["يناير", "كانون الثاني"],
        &["فبراير", "شباط"],
        &["مارس", "اذار"],
        &["ابريل", "نيسان"],
        &["مايو", "ايار"],
        &["يونيو", "حزيران"],
        &["يوليو", "تموز"],
        &["اغسطس", "اب"],
        &["سبتمبر", "ايلول"],
        &["اكتوبر"],
        &["نوفمبر"],
        &["ديسمبر"],
    ];
    let key = collation_key(word);
    let english = |m: &&str| key.starts_with(*m) && key.is_ascii();
    let at = ENGLISH.iter().position(english).or_else(|| {
        ARABIC
            .iter()
            .position(|names| names.contains(&key.as_str()))
    })?;
    Some(at as u32 + 1)
}

/// The text of the cell over grid column `col` of row `row`.
fn cell_text(table: &Table, row: usize, col: u32) -> String {
    let Some(cell) = table
        .cell_at_grid(row as u32, col)
        .and_then(|i| table.rows[row].cells.get(i))
    else {
        return String::new();
    };
    let mut out = String::new();
    for p in cell.blocks.iter().filter_map(crate::Block::as_paragraph) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&p.text);
    }
    out
}

impl DocumentTree {
    /// Issue #864 — sort rows `from ..= to` of the table at `table_path`
    /// (module docs). `Ok(None)` when they are in that order already.
    pub fn try_sort_rows(
        &self,
        table_path: &BlockPath,
        (from, to): (u32, u32),
        keys: &[SortKey],
        header: bool,
    ) -> Result<Option<Self>, SortRefusal> {
        let t = self.table_at_path(table_path).ok_or(SortRefusal::NoTable)?;
        if keys.is_empty()
            || keys.len() > MAX_SORT_KEYS
            || keys.iter().any(|k| k.column as usize >= t.grid_width())
        {
            return Err(SortRefusal::BadKeys);
        }
        if t.rows
            .iter()
            .flat_map(|r| &r.cells)
            .any(|c| c.props.v_merge != VMergeRole::None)
        {
            return Err(SortRefusal::VerticalMerge);
        }
        let last = (from.max(to) as usize).min(t.rows.len().saturating_sub(1));
        let repeated = t.header_row_count();
        let first = from.min(to) as usize;
        let first = first.max(repeated).max(first + usize::from(header));
        if first >= last {
            return Ok(None);
        }
        let mut rows: Vec<(usize, Vec<Value>)> = (first..=last)
            .map(|r| {
                let values = keys
                    .iter()
                    .map(|k| Value::read(k.kind, &cell_text(t, r, k.column)))
                    .collect();
                (r, values)
            })
            .collect();
        rows.sort_by(|(_, a), (_, b)| {
            keys.iter()
                .zip(a.iter().zip(b))
                .map(|(k, (a, b))| {
                    let o = a.cmp(b);
                    if k.descending { o.reverse() } else { o }
                })
                .find(|o| *o != Ordering::Equal)
                .unwrap_or(Ordering::Equal)
        });
        if rows.iter().enumerate().all(|(i, (r, _))| first + i == *r) {
            return Ok(None);
        }
        let mut moved: Vec<u32> = (0..t.rows.len() as u32).collect();
        for (i, (was, _)) in rows.iter().enumerate() {
            moved[*was] = (first + i) as u32;
        }
        let Some(mut out) = self.try_mutate_table(table_path.clone(), |t| {
            let mut sorted: Vec<_> = rows.iter().map(|(r, _)| t.rows[*r].clone()).collect();
            crate::content_control::keep_shared_envelopes(&t.rows[first..=last], &mut sorted);
            t.rows.splice(first..=last, sorted);
            true
        }) else {
            return Ok(None);
        };
        /* Comment anchors go with their rows; list items renumber in the
        new order. */
        out.remap_table_cells(table_path, |row, col| match moved.get(row as usize) {
            Some(&to) if to != row => CellMove::To { row: to, col },
            _ => CellMove::Keep,
        });
        Ok(Some(out.with_list_markers_refreshed()))
    }
}
