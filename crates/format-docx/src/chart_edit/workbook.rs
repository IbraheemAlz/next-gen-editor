//! Issue #947 — the few cells of a chart in the workbook the document holds
//! for it. Which ones they are is what the chart's formulas say: names in one
//! line, categories and numbers behind them, one line per category. Every
//! other cell, sheet and part of the workbook is copied.

use super::markup::{Edits, Element, escaped, parse};
use super::{ChartData, number};
use crate::opc::limits::{PackageLimits, read_package_entries};
use crate::opc::part_names::rels_entry_name;
use crate::opc::relationships::{TargetMode, parse_relationships};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Write};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const WORKBOOK: &str = "xl/workbook.xml";

/// A cell by its column and row, the first one is (1, 1).
type Cell = (u32, u32);

/// `Sheet1!$B$2:$B$5` as its sheet (with the `!`, as it is written) and its
/// corners.
fn range(formula: &str) -> Option<(&str, Cell, Cell)> {
    let at = formula.rfind('!').map_or(0, |at| at + 1);
    let (sheet, cells) = formula.trim().split_at(at);
    if sheet.contains(['[', '(', ',']) {
        return None;
    }
    let (a, b) = cells.split_once(':').unwrap_or((cells, cells));
    let (a, b) = (cell(&a.replace('$', ""))?, cell(&b.replace('$', ""))?);
    (a.0 <= b.0 && a.1 <= b.1).then_some((sheet, a, b))
}

/// `AB12`.
fn cell(name: &str) -> Option<Cell> {
    let digits = name.find(|c: char| c.is_ascii_digit())?;
    let (letters, row) = name.split_at(digits);
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    let column = letters.bytes().try_fold(0u32, |n, b| {
        let b = b.to_ascii_uppercase();
        b.is_ascii_uppercase()
            .then(|| n * 26 + u32::from(b - b'A') + 1)
    })?;
    let row: u32 = row.parse().ok()?;
    (row > 0 && row <= 1_048_576 && column <= 16_384).then_some((column, row))
}

fn letters(mut column: u32) -> String {
    let mut out = Vec::new();
    while column > 0 {
        out.push(b'A' + ((column - 1) % 26) as u8);
        column = (column - 1) / 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

fn name_of((column, row): Cell) -> String {
    format!("{}{row}", letters(column))
}

/// Where the numbers of a chart stand. A "place" is the column of a series
/// and a "line" the row of a category; the other way round in a chart whose
/// series are rows.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Sheet {
    /// The sheet's name with the `!`, as the formulas write it.
    sheet: String,
    by_rows: bool,
    /// The line of the series' names.
    names: Option<u32>,
    /// The line of the first category, and how many there are.
    first: u32,
    count: u32,
    /// The place of the categories.
    categories: Option<u32>,
    /// The place of every series.
    places: Vec<u32>,
}

/// The formulas of a chart after an edit.
pub(super) struct Formulas {
    names: Vec<Option<String>>,
    categories: Option<String>,
    values: Vec<String>,
}

impl Formulas {
    pub fn name(&self, at: usize) -> Option<String> {
        self.names.get(at).cloned().flatten()
    }

    pub fn categories(&self, _: usize) -> Option<String> {
        self.categories.clone()
    }

    pub fn values(&self, at: usize) -> Option<String> {
        self.values.get(at).cloned()
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Content {
    Nothing,
    Number(f64),
    Text(String),
}

impl Sheet {
    /// What the formulas of `series` say; `None` where they name no such
    /// block of cells.
    pub fn of(src: &str, series: &[&Element]) -> Option<Sheet> {
        let formula = |s: &Element, holder: &str| {
            let holder = s.child(holder)?;
            let source = holder.kids.iter().find(|k| k.name.ends_with("Ref"))?;
            Some(source.child("f")?.text(src))
        };
        let mut out: Option<Sheet> = None;
        for s in series {
            let values = formula(s, "val")?;
            let (sheet, a, b) = range(&values)?;
            let named = formula(s, "tx");
            let named = match &named {
                Some(f) => {
                    let (own, from, to) = range(f)?;
                    if own != sheet || from != to {
                        return None;
                    }
                    Some(from)
                }
                None => None,
            };
            /* One number alone: its name stands beside or above it. */
            let by_rows = match (a.0 == b.0, a.1 == b.1) {
                (true, true) => named.is_some_and(|n| n.1 == a.1),
                (true, false) => false,
                (false, true) => true,
                (false, false) => return None,
            };
            let turn = |c: Cell| if by_rows { (c.1, c.0) } else { c };
            let (from, to) = (turn(a), turn(b));
            let categories = match formula(s, "cat") {
                Some(f) => {
                    let (own, a, b) = range(&f)?;
                    let (a, b) = (turn(a), turn(b));
                    if own != sheet || a.0 != b.0 || (a.1, b.1) != (from.1, to.1) {
                        return None;
                    }
                    Some(a.0)
                }
                None => None,
            };
            let names = match named.map(turn) {
                Some(n) if n.0 != from.0 || n.1 >= from.1 => return None,
                n => n.map(|n| n.1),
            };
            let own = Sheet {
                sheet: sheet.to_string(),
                by_rows,
                names,
                first: from.1,
                count: to.1 - from.1 + 1,
                categories,
                places: vec![from.0],
            };
            match &mut out {
                None => out = Some(own),
                Some(all) => {
                    all.places.push(from.0);
                    let same = Sheet {
                        places: all.places.clone(),
                        ..own
                    };
                    if same != *all {
                        return None;
                    }
                }
            }
        }
        let all = out?;
        let mut seen = HashSet::new();
        let mut cells = all.places.iter().chain(&all.categories);
        cells.all(|p| seen.insert(*p)).then_some(all)
    }

    fn cell(&self, place: u32, line: u32) -> Cell {
        if self.by_rows {
            (line, place)
        } else {
            (place, line)
        }
    }

    fn formula(&self, place: u32, from: u32, to: u32) -> String {
        let one = |line: u32| {
            let (column, row) = self.cell(place, line);
            format!("${}${row}", letters(column))
        };
        match from == to {
            true => format!("{}{}", self.sheet, one(from)),
            false => format!("{}{}:{}", self.sheet, one(from), one(to)),
        }
    }

    /// The categories and the series fill one block, as Word lays them out.
    fn is_packed(&self) -> bool {
        let start = self.categories.map_or(self.places[0], |c| c + 1);
        let row = self.places.iter().zip(start..);
        row.into_iter().all(|(place, next)| *place == next)
    }

    /// Does the workbook `bytes` have that sheet?
    pub fn is_in(&self, bytes: &[u8]) -> bool {
        Book::open(bytes).is_some_and(|b| b.sheet_entry(&self.sheet).is_some())
    }

    /// The workbook `bytes` saying `wanted` instead of `now`, and the
    /// formulas that lead to it; `raw`: the number a category stands for (a
    /// date). `None` when there is no such sheet or when something else
    /// stands where new rows have to go.
    pub fn edited(
        &self,
        bytes: &[u8],
        now: &ChartData,
        wanted: &ChartData,
        raw: &dyn Fn(&str) -> Option<f64>,
    ) -> Option<(Vec<u8>, Formulas)> {
        let mut book = Book::open(bytes)?;
        let entry = book.sheet_entry(&self.sheet)?;
        let packed = self.is_packed();
        let mut next = self.places.iter().max()? + 1;
        let places: Vec<u32> = wanted
            .series
            .iter()
            .enumerate()
            .map(|(i, s)| match s.source.and_then(|i| self.places.get(i)) {
                _ if packed => self.places[0] + i as u32,
                Some(place) => *place,
                None => {
                    next += 1;
                    next - 1
                }
            })
            .collect();
        let rows = u32::try_from(wanted.categories.len()).ok()?;
        let line = |i: usize| self.first + i as u32;
        /* What every cell of the block said, and what it has to say. */
        let was = |place: u32, i: usize| -> Content {
            let value = |s: &super::SeriesData| s.values.get(i).copied().flatten();
            if Some(place) == self.categories {
                return text(now.categories.get(i).map_or("", String::as_str));
            }
            let series = self.places.iter().position(|p| *p == place);
            match series.and_then(|k| value(now.series.get(k)?)) {
                Some(v) => Content::Number(v),
                None => Content::Nothing,
            }
        };
        let mut cells: Vec<(Cell, Content, bool)> = Vec::new();
        let mut put = |cell: Cell, new: Content, own: bool, old: Content| {
            if new != old {
                cells.push((cell, new, own));
            }
        };
        let most = wanted.categories.len().max(now.categories.len());
        /* The lines the chart had are its own; what stands in others is not. */
        let own = |i: usize| (i as u32) < self.count;
        if let Some(place) = self.categories {
            for i in 0..most {
                let c = wanted.categories.get(i).map_or("", String::as_str);
                let typed = || c.trim().parse::<f64>().ok().filter(|v| v.is_finite());
                let new = match raw(c).or_else(typed) {
                    Some(v) => Content::Number(v),
                    None => text(c),
                };
                let old = match was(place, i) {
                    /* The same words as before: the cell is right. */
                    Content::Text(t) if t == c => new.clone(),
                    old => old,
                };
                put(self.cell(place, line(i)), new, own(i), old);
            }
        }
        let mut taken: HashSet<String> = HashSet::new();
        let mut headers: Vec<(Cell, String)> = Vec::new();
        for (s, place) in wanted.series.iter().zip(&places) {
            let there = self.places.contains(place);
            for i in 0..most {
                let new = s.values.get(i).copied().flatten();
                let new = new.map_or(Content::Nothing, Content::Number);
                put(
                    self.cell(*place, line(i)),
                    new,
                    there && own(i),
                    was(*place, i),
                );
            }
            if let Some(names) = self.names {
                let name = unique(&s.name, &mut taken);
                let k = self.places.iter().position(|p| p == place);
                let old = k.and_then(|k| now.series.get(k)).map(|s| s.name.clone());
                let cell = self.cell(*place, names);
                if old.as_ref() != Some(&name) {
                    put(cell, text(&name), there, Content::Nothing);
                }
                headers.push((cell, name));
            }
        }
        if packed {
            for place in self.places.iter().filter(|p| !places.contains(p)) {
                for i in 0..now.categories.len() {
                    put(
                        self.cell(*place, line(i)),
                        Content::Nothing,
                        true,
                        was(*place, i),
                    );
                }
                if let Some(names) = self.names {
                    let gone = Content::Text(String::new());
                    put(self.cell(*place, names), Content::Nothing, true, gone);
                }
            }
        }
        let block = |last_place: u32, rows: u32| -> Option<(Cell, Cell)> {
            let from = self.cell(self.categories?, self.names?);
            Some((from, self.cell(last_place, self.first + rows - 1)))
        };
        let blocks = packed.then(|| {
            let last = places.iter().max().copied()?;
            Some((
                block(*self.places.iter().max()?, self.count)?,
                block(last, rows)?,
            ))
        });
        /* A cell in a new line looks like the last one that was there. */
        let like = |c: Cell| {
            let (place, l) = if self.by_rows { (c.1, c.0) } else { c };
            (l >= self.first).then(|| self.cell(place, self.first + self.count - 1))
        };
        let block = blocks.flatten();
        book.write(&entry, cells, &headers, block, self.by_rows, &like)?;
        let last = self.first + rows - 1;
        let formulas = Formulas {
            names: places
                .iter()
                .map(|p| self.names.map(|n| self.formula(*p, n, n)))
                .collect(),
            categories: self.categories.map(|p| self.formula(p, self.first, last)),
            values: places
                .iter()
                .map(|p| self.formula(*p, self.first, last))
                .collect(),
        };
        Some((zipped(&book.entries)?, formulas))
    }
}

fn text(t: &str) -> Content {
    match t {
        "" => Content::Nothing,
        t => Content::Text(t.to_string()),
    }
}

/// `name` as the head of a column: no two of a table are the same, none is
/// empty.
fn unique(name: &str, taken: &mut HashSet<String>) -> String {
    let base = if name.trim().is_empty() {
        "Series"
    } else {
        name
    };
    let mut out = base.to_string();
    let mut n = 1;
    while !taken.insert(out.to_lowercase()) {
        n += 1;
        out = format!("{base}{n}");
    }
    out
}

/// The parts of a workbook.
struct Book {
    entries: Vec<(String, Vec<u8>)>,
}

impl Book {
    fn open(bytes: &[u8]) -> Option<Book> {
        let entries = read_package_entries(bytes, &PackageLimits::DEFAULT).ok()?;
        let book = Book { entries };
        book.part(WORKBOOK).map(|_| ())?;
        Some(book)
    }

    fn part(&self, name: &str) -> Option<&str> {
        let (_, bytes) = self.entries.iter().find(|(n, _)| n == name)?;
        let bytes = crate::parts::document::strip_utf8_bom(bytes);
        std::str::from_utf8(bytes).ok()
    }

    fn set(&mut self, name: &str, text: String) {
        if let Some((_, bytes)) = self.entries.iter_mut().find(|(n, _)| n == name) {
            *bytes = text.into_bytes();
        }
    }

    /// The parts `part` leads to whose relationship type ends with `kind`.
    fn leads_to(&self, part: &str, kind: &str) -> Vec<(String, String)> {
        let rels = self.part(&rels_entry_name(part));
        let rows = rels.and_then(|r| parse_relationships(r.as_bytes()).ok());
        let rows = rows.map(|r| r.items).unwrap_or_default();
        rows.into_iter()
            .filter(|r| r.target_mode == TargetMode::Internal && r.rel_type.ends_with(kind))
            .map(|r| (r.id, joined(part, &r.target)))
            .collect()
    }

    /// The part of the sheet `named` (`'My sheet'!`; without a name: the
    /// first one).
    fn sheet_entry(&self, named: &str) -> Option<String> {
        let src = self.part(WORKBOOK)?;
        let root = parse(src)?;
        let name = named.strip_suffix('!').unwrap_or(named);
        let name = name
            .strip_prefix('\'')
            .and_then(|n| n.strip_suffix('\''))
            .map_or_else(|| name.to_string(), |n| n.replace("''", "'"));
        let sheet = root.child("sheets")?.children("sheet").find(|s| {
            name.is_empty()
                || s.value(src, "name")
                    .is_some_and(|n| n.eq_ignore_ascii_case(&name))
        })?;
        let prefix = &src[sheet.tag.clone()];
        let id = prefix
            .split_whitespace()
            .find_map(|a| a.split_once(":id=\"")?.1.split('"').next())?;
        let sheets = self.leads_to(WORKBOOK, "/worksheet");
        let entry = sheets.into_iter().find(|(own, _)| own == id)?.1;
        self.part(&entry).map(|_| entry)
    }

    /// Puts `cells` into the sheet `entry` (a cell that is not the chart's
    /// `own` must be empty), and the heads of its tables with them.
    fn write(
        &mut self,
        entry: &str,
        cells: Vec<(Cell, Content, bool)>,
        headers: &[(Cell, String)],
        blocks: Option<((Cell, Cell), (Cell, Cell))>,
        by_rows: bool,
        like: &dyn Fn(Cell) -> Option<Cell>,
    ) -> Option<()> {
        let src = self.part(entry)?;
        let (new, had_formula) = with_cells(src, cells, like)?;
        let tables: Vec<String> = self
            .leads_to(entry, "/table")
            .into_iter()
            .map(|(_, t)| t)
            .collect();
        if by_rows && !tables.is_empty() {
            return None;
        }
        let mut done = Vec::new();
        for t in tables {
            let changed = with_table(self.part(&t)?, headers, blocks)?;
            done.push((t, changed));
        }
        self.set(entry, new);
        for (t, text) in done {
            self.set(&t, text);
        }
        if had_formula {
            self.drop_calculation_order();
        }
        Some(())
    }

    /// The order the formulas are worked out in names every cell with one:
    /// without it a spreadsheet makes a new one.
    fn drop_calculation_order(&mut self) -> Option<()> {
        let (_, chain) = self.leads_to(WORKBOOK, "/calcChain").into_iter().next()?;
        let without = |src: &str, is: &dyn Fn(&str, &Element) -> bool| {
            let root = parse(src)?;
            let mut edits = Edits::default();
            for row in root.kids.iter().filter(|k| is(src, k)) {
                edits.remove(row);
            }
            Some(edits.applied(src))
        };
        let rels = rels_entry_name(WORKBOOK);
        let rows = without(self.part(&rels)?, &|src, row| {
            row.value(src, "Type")
                .is_some_and(|t| t.ends_with("/calcChain"))
        })?;
        let types = without(self.part("[Content_Types].xml")?, &|src, row| {
            row.value(src, "PartName")
                .is_some_and(|p| p.trim_start_matches('/') == chain)
        })?;
        self.set(&rels, rows);
        self.set("[Content_Types].xml", types);
        self.entries.retain(|(n, _)| *n != chain);
        Some(())
    }
}

/// The parts `entries` as one file.
pub(super) fn zipped(entries: &[(String, Vec<u8>)]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut zip = ZipWriter::new(Cursor::new(&mut out));
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o644);
    for (name, bytes) in entries {
        zip.start_file(name.as_str(), options).ok()?;
        zip.write_all(bytes).ok()?;
    }
    zip.finish().ok()?;
    Some(out)
}

/// The entry `target` of a relationship of `part` leads to.
fn joined(part: &str, target: &str) -> String {
    if let Some(whole) = target.strip_prefix('/') {
        return whole.to_string();
    }
    let mut dirs: Vec<&str> = part.split('/').collect();
    dirs.pop();
    for step in target.split('/') {
        match step {
            "." => {}
            ".." => {
                dirs.pop();
            }
            step => dirs.push(step),
        }
    }
    dirs.join("/")
}

/// The look (`s`) of every cell of the row `at`.
fn looks(src: &str, data: &Element, at: u32) -> Option<HashMap<u32, String>> {
    let is = |r: &&Element| r.value(src, "r").as_deref() == Some(&at.to_string());
    let row = data.children("row").find(is)?;
    let cells = row.children("c").filter_map(|c| {
        let (column, _) = cell(&c.value(src, "r")?)?;
        Some((column, format!(" s=\"{}\"", c.value(src, "s")?)))
    });
    Some(cells.collect())
}

/// The sheet `src` with `cells`, and whether one of them had a formula. A
/// cell the sheet does not have yet looks as the one `like` names.
fn with_cells(
    src: &str,
    cells: Vec<(Cell, Content, bool)>,
    like: &dyn Fn(Cell) -> Option<Cell>,
) -> Option<(String, bool)> {
    let root = parse(src)?;
    let data = root.child("sheetData")?;
    let mut known: HashMap<u32, HashMap<u32, String>> = HashMap::new();
    let mut look_like = |at: Cell| -> String {
        let Some((column, row)) = like(at) else {
            return String::new();
        };
        let row = known
            .entry(row)
            .or_insert_with(|| looks(src, data, row).unwrap_or_default());
        row.get(&column).cloned().unwrap_or_default()
    };
    let mut by_row: std::collections::BTreeMap<u32, Vec<(u32, Content, bool)>> = Default::default();
    let mut far: Cell = (0, 0);
    for ((column, row), content, own) in cells {
        if content != Content::Nothing {
            far = (far.0.max(column), far.1.max(row));
        }
        by_row.entry(row).or_default().push((column, content, own));
    }
    let q = |name: &str| data.qname(name);
    let written = |name: Cell, look: &str, content: &Content| -> String {
        let (c, v, at) = (q("c"), q("v"), name_of(name));
        match content {
            Content::Nothing if look.is_empty() => String::new(),
            Content::Nothing => format!("<{c} r=\"{at}\"{look}/>"),
            Content::Number(n) => {
                format!("<{c} r=\"{at}\"{look}><{v}>{}</{v}></{c}>", number(*n))
            }
            Content::Text(t) => {
                let (is, t_) = (q("is"), q("t"));
                let space = match t.trim() == t {
                    true => "",
                    false => " xml:space=\"preserve\"",
                };
                format!(
                    "<{c} r=\"{at}\"{look} t=\"inlineStr\"><{is}><{t_}{space}>{}</{t_}></{is}></{c}>",
                    escaped(t)
                )
            }
        }
    };
    let mut edits = Edits::default();
    let mut had_formula = false;
    let mut rows = data.children("row").peekable();
    let mut number_of = 0u32;
    let mut end = data.inner.as_ref().map(|i| i.start);
    let mut fresh = String::new();
    for (at, mut cells) in by_row {
        engine::sort::by_key(&mut cells, |(column, ..)| *column);
        /* The row of that number, or the place in front of the next one. */
        let mut found = None;
        while let Some(row) = rows.peek() {
            let own = row.value(src, "r").and_then(|r| r.parse().ok());
            let own = own.unwrap_or(number_of + 1);
            if own > at {
                break;
            }
            number_of = own;
            end = Some(row.all.end);
            let row = rows.next()?;
            if own == at {
                found = Some(row);
                break;
            }
        }
        let Some(row) = found else {
            let new: String = cells
                .iter()
                .filter(|(_, content, _)| *content != Content::Nothing)
                .map(|(column, content, _)| {
                    written((*column, at), &look_like((*column, at)), content)
                })
                .collect();
            if !new.is_empty() {
                let r = q("row");
                let new = format!("<{r} r=\"{at}\">{new}</{r}>");
                match end {
                    Some(end) => edits.insert(end, new),
                    None => fresh.push_str(&new),
                }
            }
            continue;
        };
        if let Some(spans) = row.attribute(src, "spans")
            && let Some((from, to)) = src[spans.clone()].split_once(':')
            && let (Ok(from), Ok(to)) = (from.parse::<u32>(), to.parse::<u32>())
        {
            let first = cells.first()?.0.min(from);
            let last = cells.last()?.0.max(to);
            edits.replace(spans, format!("{first}:{last}"));
        }
        let mut own_cells = row.children("c").peekable();
        let mut column_of = 0u32;
        let mut behind = row.inner.as_ref().map(|i| i.start);
        let mut inside = String::new();
        for (column, content, own) in cells {
            let mut there = None;
            while let Some(c) = own_cells.peek() {
                let own = c.value(src, "r").and_then(|r| cell(&r)).map(|c| c.0);
                let own = own.unwrap_or(column_of + 1);
                if own > column {
                    break;
                }
                column_of = own;
                behind = Some(c.all.end);
                let c = own_cells.next()?;
                if own == column {
                    there = Some(c);
                    break;
                }
            }
            match there {
                Some(c) => {
                    let said = !c.kids.is_empty();
                    if said && !own {
                        return None;
                    }
                    if let Some(f) = c.child("f") {
                        /* Other cells may be told by this one. */
                        if f.value(src, "t").is_some_and(|t| t != "normal") {
                            return None;
                        }
                        had_formula = true;
                    }
                    let look = c.value(src, "s").map(|s| format!(" s=\"{s}\""));
                    let new = written((column, at), &look.unwrap_or_default(), &content);
                    edits.replace(c.all.clone(), new);
                }
                None if content == Content::Nothing => {}
                None => {
                    let new = written((column, at), &look_like((column, at)), &content);
                    match behind {
                        Some(behind) => edits.insert(behind, new),
                        None => inside.push_str(&new),
                    }
                }
            }
        }
        if row.inner.is_none() && !inside.is_empty() {
            edits.fill(src, row, &inside);
        }
    }
    if !fresh.is_empty() {
        edits.fill(src, data, &fresh);
    }
    if let Some(d) = root.child("dimension")
        && let Some(place) = d.attribute(src, "ref")
        && let Some((_, a, b)) = range(&src[place.clone()])
    {
        let b = (b.0.max(far.0), b.1.max(far.1));
        edits.replace(place, format!("{}:{}", name_of(a), name_of(b)));
    }
    Some((edits.applied(src), had_formula))
}

/// The table part `src`: a table that is the chart's block grows and shrinks
/// with it, and the heads of its columns say what the cells say. `None` for
/// one that would no longer fit its sheet.
fn with_table(
    src: &str,
    headers: &[(Cell, String)],
    blocks: Option<((Cell, Cell), (Cell, Cell))>,
) -> Option<String> {
    let table = parse(src)?;
    let own = table.value(src, "ref")?;
    let (_, from, to) = range(&own)?;
    let list = table.child("tableColumns")?;
    let columns: Vec<&Element> = list.children("tableColumn").collect();
    let mut edits = Edits::default();
    let place = |((a, b), (c, d)): (Cell, Cell)| format!("{}:{}", name_of((a, b)), name_of((c, d)));
    let to = match blocks {
        Some((old, new)) if old == (from, to) => {
            edits.set(src, &table, "ref", &place(new));
            if let Some(filter) = table.child("autoFilter") {
                edits.set(src, filter, "ref", &place(new));
            }
            new.1
        }
        /* Cells beside the table, or inside of it as they were. */
        _ => to,
    };
    let count = (to.0 - from.0 + 1) as usize;
    let head = |column: u32| {
        let head = headers
            .iter()
            .find(|((c, r), _)| (*c, *r) == (column, from.1));
        head.map(|(_, name)| name.as_str())
    };
    let ids = columns
        .iter()
        .filter_map(|c| c.value(src, "id")?.parse::<u32>().ok());
    let mut id = ids.max().unwrap_or(0);
    let mut end = list.behind(&["tableColumn"]);
    for i in 0..count.max(columns.len()) {
        match (columns.get(i), i < count) {
            (Some(c), true) => {
                end = c.all.end;
                if let Some(name) = head(from.0 + i as u32) {
                    edits.set(src, c, "name", &escaped(name));
                }
            }
            (Some(c), false) => edits.remove(c),
            (None, _) => {
                id += 1;
                let name = head(from.0 + i as u32)?;
                let new = format!(
                    "<{} id=\"{id}\" name=\"{}\"/>",
                    list.qname("tableColumn"),
                    escaped(name)
                );
                edits.insert(end, new);
            }
        }
    }
    edits.set(src, list, "count", &count.to_string());
    Some(edits.applied(src))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_have_names() {
        assert_eq!(cell("A1"), Some((1, 1)));
        assert_eq!(cell("AB12"), Some((28, 12)));
        assert_eq!((cell("A0"), cell("12"), cell("ABCD1")), (None, None, None));
        for column in [1, 26, 27, 52, 702, 703, 16_384] {
            assert_eq!(cell(&name_of((column, 7))), Some((column, 7)));
        }
        let r = range("'My ''own'' sheet'!$B$2:$B$5");
        assert_eq!(r, Some(("'My ''own'' sheet'!", (2, 2), (2, 5))));
        assert_eq!(range("Sheet1!$B$2"), Some(("Sheet1!", (2, 2), (2, 2))));
        for bad in [
            "S!C",
            "(S!$A$1,S!$A$3)",
            "[B.xlsx]S!$A$1:$A$2",
            "S!$B$5:$A$1",
            "",
        ] {
            assert_eq!(range(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_heads_of_a_table_are_all_different() {
        let mut taken = HashSet::new();
        let names = ["Sales", "sales", "", "", "Sales2"].map(|n| unique(n, &mut taken));
        assert_eq!(names, ["Sales", "sales2", "Series", "Series2", "Sales22"]);
    }
}
