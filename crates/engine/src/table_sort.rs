//! Word's Sort, for the rows of a table (issue #864) and for paragraphs
//! (issue #921).
//!
//! Up to three keys, each a grid column, or a field of a paragraph, read as
//! text, a number or a date. The sort is stable: rows equal on every key keep
//! their order. Rows that
//! repeat as header rows never move, nor does the first row when the user
//! says it is a heading. A table with vertically merged cells is refused
//! ([`SortRefusal::VerticalMerge`]), as Word refuses it: its rows are not
//! independent.
//!
//! A row or a paragraph takes along everything it holds; numbers in a list
//! are counted anew. What lies over SEVERAL of them stays around the places:
//! a content control, a comment and a bookmark, which cover afterwards
//! whatever they covered, from the first to the last.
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

use crate::envelope::Enveloped;
use crate::paragraph_run::{live_text, text_fields};
use crate::{Block, Table, TableRow, VMergeRole, mutate_paragraph_in_top};
use crate::{BlockPath, BodyFragment, BodyPassthrough, DocumentTree, LogicalPos, PathStep};
use crate::{ParagraphRun, RunRefusal, StoryRef, TextSeparator};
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

/// One "Sort by" line over paragraphs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParagraphSortKey {
    /// The field, counted from 0; `None` = all of the paragraph.
    pub field: Option<u32>,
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
        out.push_str(&live_text(p, 0, p.text.len() as u32));
    }
    out
}

/// Which of `units` belongs to which place, when they are out of order:
/// `values` is what each compares by, one for a key.
fn sorted_order(values: Vec<Vec<Value>>, descending: &[bool]) -> Option<Vec<usize>> {
    let mut units: Vec<(usize, Vec<Value>)> = values.into_iter().enumerate().collect();
    crate::sort::by(&mut units, |(_, a), (_, b)| {
        descending
            .iter()
            .zip(a.iter().zip(b))
            .map(|(descending, (a, b))| {
                let o = a.cmp(b);
                if *descending { o.reverse() } else { o }
            })
            .find(|o| *o != Ordering::Equal)
            .unwrap_or(Ordering::Equal)
    });
    let order: Vec<usize> = units.into_iter().map(|(was, _)| was).collect();
    order
        .iter()
        .enumerate()
        .any(|(i, was)| i != *was)
        .then_some(order)
}

/// The envelopes around SEVERAL units (a content control that holds rows two
/// to five): they stay around those places while what is in them moves.
pub(crate) fn shared_envelopes<'a, T: Enveloped + 'a>(
    units: impl Iterator<Item = &'a T>,
) -> HashSet<u32> {
    let around = units.filter_map(|u| u.envelope().map(|b| (&b.before, &b.after)));
    let mut opened = HashSet::new();
    for (before, after) in around {
        let own: HashSet<u32> = before.iter().filter_map(opens).collect();
        let closed: HashSet<u32> = after.iter().filter_map(closes).collect();
        opened.extend(own.difference(&closed).copied());
    }
    opened
}

pub(crate) fn opens(f: &BodyFragment) -> Option<u32> {
    match f {
        BodyFragment::Open { id, .. } => Some(*id),
        _ => None,
    }
}

pub(crate) fn closes(f: &BodyFragment) -> Option<u32> {
    match f {
        BodyFragment::Close { id } => Some(*id),
        _ => None,
    }
}

/// `unit`, which moved to where `was` stood, gets the ends of the `shared`
/// envelopes that `was` had, instead of its own.
fn take_envelopes<T: Enveloped>(unit: &mut T, was: &T, shared: &HashSet<u32>) {
    let is_shared = |f: &BodyFragment| {
        opens(f)
            .or(closes(f))
            .is_some_and(|id| shared.contains(&id))
    };
    let part = |list: &[BodyFragment], wanted: bool| -> Vec<BodyFragment> {
        let kept = list.iter().filter(|f| is_shared(f) == wanted);
        kept.cloned().collect()
    };
    let place = was.envelope().cloned().unwrap_or_default();
    let own = unit.envelope().cloned().unwrap_or_default();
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
    if unit.envelope().is_some() || !around.is_empty() {
        *unit.slot() = (!around.is_empty()).then(|| Box::new(around));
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
        Ok(sorted.and_then(|(t, sorted)| {
            self.rows_in_order(table_path, &sorted, &shared_envelopes(t.rows.iter()))
        }))
    }

    /// The rows of the table at `table_path` in the order `sorted` says, with
    /// what hangs on them. The envelopes `around` them stay around their
    /// places.
    pub(crate) fn rows_in_order(
        &self,
        table_path: &BlockPath,
        SortedRows { range, order }: &SortedRows,
        around: &HashSet<u32>,
    ) -> Option<Self> {
        let count = self.table_at_path(table_path)?.rows.len();
        let moved = places_after(count, *range.start(), order.iter().copied());
        let container = &table_path.steps;
        let (free, marks) = self.take_up_bookmarks(container, &moved);
        let mut out = free.try_mutate_table(table_path.clone(), |t| {
            let mut sorted: Vec<_> = order.iter().map(|r| t.rows[*r].clone()).collect();
            if !around.is_empty() {
                for (row, was) in sorted.iter_mut().zip(t.rows.range(range.clone())) {
                    take_envelopes(row, was, around);
                }
            }
            t.rows.splice(range.clone(), sorted);
            true
        })?;
        out.move_comments_with_rows(table_path, &moved);
        out = out.set_down_moved_bookmarks(container, &moved, marks, |doc, row, at_end| {
            doc.row_edge(table_path, row, at_end)
        });
        /* List items renumber in the new order. */
        Some(out.with_list_markers_refreshed())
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
        let range = first..=last;
        let rows = range.clone().filter(|r| takes_part(&t.rows[*r]));
        let rows: Vec<usize> = rows.collect();
        let values = rows.iter().map(|r| {
            keys.iter()
                .map(|k| Value::read(k.kind, &cell_text(t, *r, k.column)))
                .collect()
        });
        let descending: Vec<bool> = keys.iter().map(|k| k.descending).collect();
        let order = sorted_order(values.collect(), &descending);
        Ok(order.map(|order| {
            let order = order.into_iter().map(|i| rows[i]).collect();
            (t, SortedRows { range, order })
        }))
    }

    /// Comments follow the rows of the table at `table`, whose row `r` is row
    /// `moved[r]` now.
    pub(crate) fn move_comments_with_rows(&mut self, table: &BlockPath, moved: &[u32]) {
        self.move_comments(&table.steps, moved, |doc, row, at_end| {
            doc.row_edge(table, row, at_end)
        });
    }

    /// Issue #921 — sort the paragraphs of `run` (module docs), the first of
    /// them staying where it is when it is a `header`. `Ok(None)` when they
    /// are in that order already.
    pub fn try_sort_paragraphs(
        &self,
        run: &ParagraphRun,
        keys: &[ParagraphSortKey],
        separator: TextSeparator,
        header: bool,
    ) -> Result<Option<Self>, RunRefusal> {
        if keys.is_empty() || keys.len() > MAX_SORT_KEYS {
            return Err(RunRefusal::BadKeys);
        }
        let paragraphs = self.run_paragraphs(run)?;
        /* What is one line on the page is sorted as one (#1409). */
        let mut lines: Vec<(u32, u32)> = Vec::new();
        for n in run.from..=run.to {
            match lines.last_mut() {
                Some(line) if self.one_line(run, n - 1) => line.1 = n,
                _ => lines.push((n, n)),
            }
        }
        let skipped = usize::from(header).min(lines.len());
        let values = lines[skipped..].iter().map(|(first, last)| {
            let line = match first < last {
                true => self.paragraph_when_accepted(&LogicalPos::new(run.path(*first), 0)),
                false => None,
            };
            let one = paragraphs[(first - run.from) as usize];
            let p = line.as_ref().map_or(one, |(p, _)| p);
            let fields = text_fields(p, separator);
            let read = |k: &ParagraphSortKey| {
                let (lo, hi) = match k.field {
                    None => (0, p.text.len() as u32),
                    Some(n) => fields.get(n as usize).copied().unwrap_or_default(),
                };
                Value::read(k.kind, &live_text(p, lo, hi))
            };
            keys.iter().map(read).collect()
        });
        let descending: Vec<bool> = keys.iter().map(|k| k.descending).collect();
        let Some(order) = sorted_order(values.collect(), &descending) else {
            return Ok(None);
        };
        let Some(blocks) = self.run_container(run) else {
            return Ok(None);
        };
        let sorted = ParagraphRun {
            from: lines[skipped].0,
            ..run.clone()
        };
        let order: Vec<usize> = order
            .into_iter()
            .map(|was| lines[skipped + was])
            .flat_map(|(first, last)| first as usize..=last as usize)
            .collect();
        let around = shared_envelopes(blocks.iter().copied());
        let out = self.blocks_in_order(&sorted, &order, &around);
        match &out {
            Some(out) if !out.keeps_lines(self, &sorted) => Err(RunRefusal::StruckMark),
            _ => Ok(out),
        }
    }

    /// The blocks of `run` in `order`, each by its index now, with what hangs
    /// on them. The envelopes `around` them stay around their places.
    pub(crate) fn blocks_in_order(
        &self,
        run: &ParagraphRun,
        order: &[usize],
        around: &HashSet<u32>,
    ) -> Option<Self> {
        let count = self.run_container(run)?.len();
        let first = run.from as usize;
        let moved = places_after(count, first, order.iter().copied());
        let (mut out, marks) = self.take_up_bookmarks(&run.container, &moved);
        let blocks = out.run_container(run)?;
        let put: Vec<(u32, Block)> = order
            .iter()
            .zip(first..)
            .filter(|(was, now)| *was != now)
            .map(|(was, now)| {
                let mut block = blocks[*was].clone();
                if !around.is_empty() {
                    take_envelopes(&mut block, blocks[now], around);
                }
                (now as u32, block)
            })
            .collect();
        out.put_in_run(run, put);
        let edge = |doc: &Self, block: u32, at_end: bool| {
            let path = run.path(block);
            Some(match at_end {
                true => doc.end_position_of(&path),
                false => LogicalPos::new(path, 0),
            })
        };
        out.move_comments(&run.container, &moved, edge);
        out = out.set_down_moved_bookmarks(&run.container, &moved, marks, edge);
        Some(out.with_list_markers_refreshed())
    }

    /// The tree without the bookmarks that begin in one unit (as
    /// [`Self::move_comments`] has it) and end in another, when either of
    /// them moves, and those: moved along with their units, their two
    /// elements would change their order.
    fn take_up_bookmarks(
        &self,
        container: &[PathStep],
        moved: &[u32],
    ) -> (Self, Vec<crate::BookmarkRange>) {
        let units = Units::of(container, moved);
        let moves = |unit: Option<usize>| unit.is_some_and(|n| moved[n] != n as u32);
        let mut marks = self.bookmarks();
        marks.retain(|b| {
            let (from, to) = (units.at(&b.start), units.at(&b.end));
            from != to && (moves(from) || moves(to))
        });
        let out = marks.iter().fold(self.clone(), |doc, b| {
            doc.without_bookmark(&b.name).unwrap_or(doc)
        });
        (out, marks)
    }

    /// [`Self::take_up_bookmarks`]' bookmarks around the same units again,
    /// from the first to the last of them.
    fn set_down_moved_bookmarks(
        self,
        container: &[PathStep],
        moved: &[u32],
        marks: Vec<crate::BookmarkRange>,
        edge: impl Fn(&Self, u32, bool) -> Option<LogicalPos> + Copy,
    ) -> Self {
        let units = Units::of(container, moved);
        marks.into_iter().fold(self, |doc, b| {
            let (start, end) = units.range(&doc, (&b.start, &b.end), edge);
            doc.with_bookmark(&StoryRef::body(), &b.name, &start, &end)
                .unwrap_or(doc)
        })
    }

    /// Comments follow the units (rows of a table, blocks of a container)
    /// that `moved`: unit `n` stands at `moved[n]` now. One over several of
    /// them covers them wherever they went, from the first to the last;
    /// `edge` is the start or the end of a unit.
    fn move_comments(
        &mut self,
        container: &[PathStep],
        moved: &[u32],
        edge: impl Fn(&Self, u32, bool) -> Option<LogicalPos>,
    ) {
        let units = Units::of(container, moved);
        let mut ranges = std::mem::take(&mut self.comment_ranges);
        let mut touched = Vec::new();
        for range in &mut ranges {
            let (start, end) = units.range(self, (&range.start, &range.end), &edge);
            for (pos, now) in [(&mut range.start, start), (&mut range.end, end)] {
                let along = units.moved(pos);
                if along != now {
                    touched.extend([along.path, now.path.clone()]);
                }
                *pos = now;
            }
        }
        self.comment_ranges = ranges;
        /* The markup of a paragraph an end left or came to says otherwise:
        it is written anew. */
        for path in touched {
            mutate_paragraph_in_top(&mut self.blocks, &path, |_| ());
        }
    }
}

/// Where each of `count` units stands once those from `first` on are in
/// `order`, each by its index now.
fn places_after(count: usize, first: usize, order: impl Iterator<Item = usize>) -> Vec<u32> {
    let mut moved: Vec<u32> = (0..count as u32).collect();
    for (now, was) in (first as u32..).zip(order) {
        moved[was] = now;
    }
    moved
}

/// The rows of a table, or the blocks of a container, and where each went.
struct Units<'a> {
    /// The steps to the table or the container.
    container: &'a [PathStep],
    moved: &'a [u32],
}

impl<'a> Units<'a> {
    fn of(container: &'a [PathStep], moved: &'a [u32]) -> Self {
        Self { container, moved }
    }

    /// The unit `pos` is in.
    fn at(&self, pos: &LogicalPos) -> Option<usize> {
        let steps = pos.path.steps.strip_prefix(self.container)?;
        let n = match steps.first()? {
            PathStep::Cell { row, .. } => *row,
            PathStep::Block(n) => *n,
        };
        Some(n as usize).filter(|n| *n < self.moved.len())
    }

    /// `pos` in the unit it is in, where that stands now.
    fn moved(&self, pos: &LogicalPos) -> LogicalPos {
        let mut out = pos.clone();
        if let Some(unit) = self.at(pos) {
            match &mut out.path.steps[self.container.len()] {
                PathStep::Cell { row: n, .. } | PathStep::Block(n) => *n = self.moved[unit],
            }
        }
        out
    }

    /// A range over units that moved, over all it covered.
    fn range(
        &self,
        doc: &DocumentTree,
        (start, end): (&LogicalPos, &LogicalPos),
        edge: impl Fn(&DocumentTree, u32, bool) -> Option<LogicalPos>,
    ) -> (LogicalPos, LogicalPos) {
        let (from, to) = (self.at(start), self.at(end));
        /* An end outside: every unit on its side is covered. */
        let covered = from.unwrap_or(0)..=to.unwrap_or(self.moved.len().saturating_sub(1));
        let goal = |unit: Option<usize>, pos: &LogicalPos, at_end: bool| {
            let along = self.moved(pos);
            let Some(unit) = unit else { return along };
            let places = self.moved.get(covered.clone()).unwrap_or_default().iter();
            let goal = if at_end { places.max() } else { places.min() };
            match goal.copied().filter(|goal| *goal != self.moved[unit]) {
                Some(goal) => edge(doc, goal, at_end).unwrap_or(along),
                None => along,
            }
        };
        (goal(from, start, false), goal(to, end, true))
    }
}
