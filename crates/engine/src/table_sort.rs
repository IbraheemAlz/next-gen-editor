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

use crate::{BlockPath, BodyFragment, BodyPassthrough, DocumentTree, LogicalPos, PathStep};
use crate::{Table, TableRow, VMergeRole, mutate_paragraph_in_top};
use std::cmp::Ordering;
use std::collections::HashSet;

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
    /// Issue #1095 — with review mode on: two rows would have to pass each
    /// other that hold what a document has once (a comment, a bookmark, a
    /// note, a content control), so neither can be in its old and its new
    /// place.
    Untrackable,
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

/// The first number in `text`, in digits of any script. A currency sign or
/// a unit beside it does not matter.
///
/// - Thousands are parted by `,`, `٬`, a no-break space or an apostrophe,
///   and by `.` where another mark follows (`1.234,56`): three digits stand
///   behind such a mark. Any other `.`, `٫` or `,` starts the decimals
///   (`2,5`).
/// - It is negative behind a minus or inside parentheses, unless a word
///   stands right before them: that is a label (`INV-001`, `Item (2)`).
pub(crate) fn first_number(text: &str) -> Option<f64> {
    let chars: Vec<char> = text.chars().collect();
    let is_digit = |i: usize| chars.get(i).is_some_and(|&c| digit(c).is_some());
    let three = |mark: usize| (1..=3).all(|k| is_digit(mark + k)) && !is_digit(mark + 4);
    let first = (0..chars.len()).find(|&i| is_digit(i))?;
    /* ".5", but not the point of "No.5". */
    let pointed = first > 0
        && matches!(chars[first - 1], '.' | '٫')
        && !(first > 1 && chars[first - 2].is_alphabetic());
    let start = first - usize::from(pointed);
    let mut number = String::new();
    let (mut end, mut run, mut points_part, mut decimals) = (start, 0, false, false);
    while end < chars.len() {
        let c = chars[end];
        if let Some(d) = digit(c) {
            number.push(char::from(b'0' + d as u8));
            run += 1;
        } else if decimals || !is_digit(end + 1) {
            break;
        } else {
            let thousands = three(end) && (1..=3).contains(&run) && number != "0";
            let another = || match chars.get(end + 4) {
                Some(',') => is_digit(end + 5),
                Some('.') => three(end + 4),
                _ => false,
            };
            let parts = match c {
                '٬' => true,
                ',' => thousands && !points_part,
                '.' => thousands && (points_part || another()),
                '\u{A0}' | '\u{202F}' | '\'' | '\u{2019}' => thousands,
                _ => false,
            };
            if parts {
                points_part |= c == '.';
                run = 0;
            } else if matches!(c, '.' | '٫' | ',') {
                number.push('.');
                decimals = true;
            } else {
                break;
            }
        }
        end += 1;
    }
    let beside = |c: &char| c.is_whitespace() || is_currency(*c) || is_direction_mark(*c);
    let before = &chars[..start];
    let negative = before.iter().rposition(|c| !beside(c)).is_some_and(|i| {
        let alone = before[..i].iter().all(beside);
        match before[i] {
            '(' => alone && chars[end..].contains(&')'),
            /* "Balance -5" is one too, "Room - 5" is not. */
            '-' | '\u{2212}' => alone || (i + 1 == start && beside(&before[i - 1])),
            _ => false,
        }
    });
    let n = number.parse::<f64>().ok()?;
    Some(if negative { -n } else { n })
}

fn is_currency(c: char) -> bool {
    matches!(
        c,
        '$' | '£' | '¥' | '€' | '\u{20A0}'..='\u{20CF}' | '\u{FDFC}'
    )
}

/// The invisible marks Word writes beside numbers in right-to-left text.
fn is_direction_mark(c: char) -> bool {
    matches!(
        c,
        '\u{200E}' | '\u{200F}' | '\u{061C}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// The year of a date that names none: before every other.
const NO_YEAR: i32 = i32::MIN;

/// A date: `2026-12-24`, or day, month and year in any of the usual
/// separators. With numbers only, the day comes first unless that cannot
/// be (`12/24/2026`); a month may be named in English or Arabic. A year of
/// two digits is in 1930–2029, as in Word; a date without one
/// (`5 February`) has [`NO_YEAR`].
pub(crate) fn read_date(text: &str) -> Option<(i32, u32, u32)> {
    /* Each with its number of digits. */
    let mut numbers: Vec<(u32, usize)> = Vec::new();
    let mut month: Option<u32> = None;
    let mut word = String::new();
    let mut last_word = String::new();
    let mut number: Option<(u32, usize)> = None;
    for c in text.chars().chain(std::iter::once(' ')) {
        if let Some(d) = digit(c) {
            let (n, len) = number.unwrap_or((0, 0));
            number = Some((n.saturating_mul(10).saturating_add(d), len + 1));
            continue;
        }
        numbers.extend(number.take());
        if c.is_alphabetic() {
            word.push(c);
        } else if !word.is_empty() {
            /* Some names are two words (تشرين الأول). */
            month = month
                .or_else(|| month_named(&format!("{last_word} {word}")))
                .or_else(|| month_named(&word));
            last_word = std::mem::take(&mut word);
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
        (Some(m), &[a, b, ..]) if a.1 >= 3 => (year(a)?, m, b.0),
        (Some(m), &[d, y, ..]) => (year(y)?, m, d.0),
        (Some(m), &[y]) if y.1 >= 3 => (year(y)?, m, 1),
        (Some(m), &[d]) => (NO_YEAR, m, d.0),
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
        &["اكتوبر", "تشرين الاول"],
        &["نوفمبر", "تشرين الثاني"],
        &["ديسمبر", "كانون الاول"],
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

/// The text of the cell over grid column `col` of row `row`, without what is
/// tracked as deleted.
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
        for (lo, hi) in p.live_ranges(0, p.text.len() as u32) {
            out.push_str(p.text.get(lo as usize..hi as usize).unwrap_or(""));
        }
    }
    out
}

fn markup_around(row: &TableRow) -> Option<&BodyPassthrough> {
    row.source_markup.as_deref()?.body_xml.as_deref()
}

/// The envelopes around SEVERAL rows (a content control that holds rows two
/// to five): they stay around those places while the rows in them move.
pub(crate) fn shared_envelopes(rows: &[TableRow]) -> HashSet<u32> {
    let around = |r| markup_around(r).map(|b| (&b.before, &b.after));
    let mut opened = HashSet::new();
    for (before, after) in rows.iter().filter_map(around) {
        let own: HashSet<u32> = before.iter().filter_map(opens).collect();
        let closed: HashSet<u32> = after.iter().filter_map(closes).collect();
        opened.extend(own.difference(&closed).copied());
    }
    opened
}

fn opens(f: &BodyFragment) -> Option<u32> {
    match f {
        BodyFragment::Open { id, .. } => Some(*id),
        _ => None,
    }
}

fn closes(f: &BodyFragment) -> Option<u32> {
    match f {
        BodyFragment::Close { id } => Some(*id),
        _ => None,
    }
}

/// `row`, which moved to where `was` stood, gets the ends of the `shared`
/// envelopes that `was` had, instead of its own.
fn take_envelopes(row: &mut TableRow, was: &TableRow, shared: &HashSet<u32>) {
    let is_shared = |f: &BodyFragment| {
        opens(f)
            .or(closes(f))
            .is_some_and(|id| shared.contains(&id))
    };
    let part = |list: &[BodyFragment], wanted: bool| -> Vec<BodyFragment> {
        let kept = list.iter().filter(|f| is_shared(f) == wanted);
        kept.cloned().collect()
    };
    let place = markup_around(was).cloned().unwrap_or_default();
    let own = markup_around(row).cloned().unwrap_or_default();
    let mut around = BodyPassthrough {
        before: [part(&place.before, true), part(&own.before, false)].concat(),
        after: [part(&own.after, false), part(&place.after, true)].concat(),
        placeholders: Vec::new(),
    };
    /* The kept prompt of a control stays with its opener (issue #862). */
    for id in around.before.iter().filter_map(opens).collect::<Vec<_>>() {
        let from = if shared.contains(&id) { &place } else { &own };
        around.set_placeholder(id, from.placeholder_of(id).map(str::to_owned));
    }
    if row.source_markup.is_some() || !around.is_empty() {
        let markup = row.source_markup.get_or_insert_default();
        markup.body_xml = (!around.is_empty()).then(|| Box::new(around));
    }
}

/// Which rows a sort moves, and where.
pub(crate) struct SortedRows {
    /// The rows the sort is about.
    pub(crate) range: std::ops::RangeInclusive<usize>,
    /// The rows of `range` that take part, by their index now, in their new
    /// order.
    pub(crate) order: Vec<usize>,
}

impl DocumentTree {
    /// Issue #864 — sort rows `from ..= to` of the table at `table_path`
    /// (module docs). `Ok(None)` when they are in that order already.
    pub fn try_sort_rows(
        &self,
        table_path: &BlockPath,
        rows: (u32, u32),
        keys: &[SortKey],
        header: bool,
    ) -> Result<Option<Self>, SortRefusal> {
        let sorted = self.sorted_rows(table_path, rows, keys, header, |_| true)?;
        let Some((t, SortedRows { range, order })) = sorted else {
            return Ok(None);
        };
        let mut moved: Vec<u32> = (0..t.rows.len() as u32).collect();
        for (now, was) in range.clone().zip(&order) {
            moved[*was] = now as u32;
        }
        let Some(mut out) = self.try_mutate_table(table_path.clone(), |t| {
            let mut sorted: Vec<_> = order.iter().map(|r| t.rows[*r].clone()).collect();
            let shared = shared_envelopes(&t.rows);
            if !shared.is_empty() {
                for (row, was) in sorted.iter_mut().zip(&t.rows[range.clone()]) {
                    take_envelopes(row, was, &shared);
                }
            }
            t.rows.splice(range, sorted);
            true
        }) else {
            return Ok(None);
        };
        out.move_comments_with_rows(table_path, &moved);
        /* List items renumber in the new order. */
        Ok(Some(out.with_list_markers_refreshed()))
    }

    /// The table at `table_path` and the order its rows `from ..= to` that
    /// `takes_part` get. `None` when they stand in it already.
    pub(crate) fn sorted_rows(
        &self,
        table_path: &BlockPath,
        (from, to): (u32, u32),
        keys: &[SortKey],
        header: bool,
        takes_part: impl Fn(&TableRow) -> bool,
    ) -> Result<Option<(&Table, SortedRows)>, SortRefusal> {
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
        let repeated = self.table_format(t).header_rows();
        let first = from.min(to) as usize;
        let first = first.max(repeated).max(first + usize::from(header));
        if first >= last {
            return Ok(None);
        }
        let mut rows: Vec<(usize, Vec<Value>)> = (first..=last)
            .filter(|r| takes_part(&t.rows[*r]))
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
        if rows.is_sorted_by_key(|(r, _)| *r) {
            return Ok(None);
        }
        let order = rows.into_iter().map(|(r, _)| r).collect();
        let range = first..=last;
        Ok(Some((t, SortedRows { range, order })))
    }

    /// Comments follow the rows of the table at `table`, whose row `r` is
    /// row `moved[r]` now. One over several rows covers them wherever they
    /// went, from the first to the last.
    pub(crate) fn move_comments_with_rows(&mut self, table: &BlockPath, moved: &[u32]) {
        let d = table.steps.len();
        let row_of = |p: &LogicalPos| match p.path.steps.get(d) {
            Some(PathStep::Cell { row, .. }) if p.path.steps[..d] == table.steps[..] => {
                Some(*row as usize).filter(|r| *r < moved.len())
            }
            _ => None,
        };
        let mut ranges = std::mem::take(&mut self.comment_ranges);
        let mut left = Vec::new();
        for range in &mut ranges {
            let (from, to) = (row_of(&range.start), row_of(&range.end));
            let ends = [(&mut range.start, from, false), (&mut range.end, to, true)];
            /* An end outside the table: every row on its side is covered. */
            let covered = from.unwrap_or(0)..=to.unwrap_or(moved.len() - 1);
            for (pos, row, at_end) in ends {
                let Some(row) = row else { continue };
                let rows = moved.get(covered.clone()).unwrap_or(&moved[row..=row]);
                let goal = if at_end {
                    rows.iter().max()
                } else {
                    rows.iter().min()
                };
                let goal = goal.copied().unwrap_or(moved[row]);
                if let PathStep::Cell { row: at, .. } = &mut pos.path.steps[d] {
                    *at = moved[row];
                }
                if goal != moved[row]
                    && let Some(edge) = self.row_edge(table, goal, at_end)
                {
                    left.push(std::mem::replace(pos, edge).path);
                }
            }
        }
        self.comment_ranges = ranges;
        /* The markup of a paragraph an end left names that end: it is
        written anew. */
        for path in left {
            mutate_paragraph_in_top(&mut self.blocks, &path, |_| ());
        }
    }
}
