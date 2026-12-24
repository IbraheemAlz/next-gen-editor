//! Issue #947 — the numbers of a chart changed where they are.
//!
//! The chart part keeps every byte the change does not touch: its colours,
//! its fonts, whatever this editor does not know of it. The workbook inside
//! the document says the same numbers afterwards ([`workbook`]), so Word's
//! "Edit Data" opens on them. A chart without a workbook has its numbers in
//! the part alone; one whose numbers belong to a file somewhere else, or
//! stand in cells this editor cannot follow, keeps them
//! ([`ChartNow::locked`]).

mod files;
mod markup;
mod new;
mod shape;
mod workbook;

#[cfg(test)]
#[path = "chart_edit_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "new_chart_tests.rs"]
mod new_chart_tests;

pub(crate) use files::{
    WORKBOOK_CONTENT_TYPE, own_workbooks, rels_to_workbook, rows_of, saved_file,
};
pub use files::{bring_chart_files, chart_of, with_chart};
pub use new::new_chart;

use crate::parts::chart::{file_series, parse_chart_xml};
use engine::chart::{ChartSeries, LegendPosition, PlotKind};
use markup::{Edits, Element, escaped, parse};
use workbook::{Formulas, Sheet};

/// Categories and series a chart may have after an edit: what the reader
/// draws of one.
pub const MAX_ROWS: usize = engine::chart::MAX_CHART_POINTS;
pub const MAX_SERIES: usize = engine::chart::MAX_CHART_SERIES;

/// The kinds a chart can be made into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartChoice {
    Column,
    Bar,
    Line,
    Area,
    Pie,
    Doughnut,
}

/// One series of a chart.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SeriesData {
    pub name: String,
    /// One per category; `None` = an empty cell.
    pub values: Vec<Option<f64>>,
    /// Which series of the chart it was, by its place in the list; `None` =
    /// a new one.
    pub source: Option<usize>,
}

/// What "Edit data" shows of a chart and gets back.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartData {
    /// `None`: a chart of several kinds, which keeps them.
    pub kind: Option<ChartChoice>,
    pub title: Option<String>,
    pub legend: Option<LegendPosition>,
    /// The points say their numbers.
    pub labels: bool,
    pub categories: Vec<String>,
    /// In the order of the file.
    pub series: Vec<SeriesData>,
}

/// A chart as it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartNow {
    pub data: ChartData,
    /// Its numbers and names cannot be changed here.
    pub locked: bool,
}

/// Where a chart has its numbers from.
#[derive(Debug, Clone, Copy)]
pub enum ChartSource<'a> {
    /// The part itself is all there is.
    Part,
    /// The workbook in the document.
    Workbook(&'a [u8]),
    /// A file outside of the document, or one this editor does not read.
    Elsewhere,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartEditError {
    /// Not a chart whose numbers this editor changes.
    Unknown,
    /// [`ChartNow::locked`], or cells in the way of new rows.
    Locked,
    /// No series, no category, or more than a chart holds.
    Size,
}

/// A chart after an edit: its part, and its workbook where that changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditedChart {
    pub part: Vec<u8>,
    pub workbook: Option<Vec<u8>>,
}

/// The part as text, with the series the reader finds in it.
fn read(part: &[u8]) -> Option<(&str, Vec<ChartSeries>)> {
    let src = std::str::from_utf8(crate::parts::document::strip_utf8_bom(part)).ok()?;
    Some((src, file_series(part)?))
}

/// The chart of `part`; `None` for one whose numbers this editor does not
/// change: points with an x value of their own, a kind it does not draw,
/// more rows than it reads.
pub fn chart_now(part: &[u8], source: ChartSource) -> Option<ChartNow> {
    let (src, series) = read(part)?;
    let root = parse(src)?;
    let area = root.at(&["chart", "plotArea"])?;
    let spec = parse_chart_xml(part, None);
    let rows = series
        .iter()
        .map(|s| s.values.len().max(s.categories.len()))
        .max()?;
    let declared = |e: &Element| e.val(src, "ptCount").and_then(|n| n.parse::<usize>().ok());
    let caches = all_series(area).into_iter().flat_map(caches);
    let longest = caches.filter_map(declared).max().unwrap_or(0);
    if !spec.is_drawn() || longest > MAX_ROWS || rows == 0 {
        return None;
    }
    let named = series.iter().find(|s| !s.categories.is_empty());
    let mut categories = named.map_or_else(Vec::new, |s| s.categories.clone());
    categories.resize(rows, String::new());
    let one_kind = groups(area).len() == 1;
    let kind = spec.plots.first().map(|p| match p.kind {
        PlotKind::Bar {
            horizontal: false, ..
        } => ChartChoice::Column,
        PlotKind::Bar { .. } => ChartChoice::Bar,
        PlotKind::Area => ChartChoice::Area,
        PlotKind::Pie { .. } => ChartChoice::Pie,
        PlotKind::Doughnut { .. } => ChartChoice::Doughnut,
        _ => ChartChoice::Line,
    });
    let data = ChartData {
        kind: kind.filter(|_| one_kind),
        title: spec.title_text().map(|t| t.replace('\u{2028}', " ")),
        legend: spec.legend.as_ref().map(|l| l.position),
        labels: spec
            .series()
            .any(|s| s.labels.parts.value || s.labels.parts.percent),
        categories,
        series: series
            .iter()
            .enumerate()
            .map(|(i, s)| SeriesData {
                name: s.name.clone(),
                values: (0..rows)
                    .map(|r| s.values.get(r).copied().flatten())
                    .collect(),
                source: Some(i),
            })
            .collect(),
    };
    let locked = match source {
        ChartSource::Part => false,
        ChartSource::Elsewhere => true,
        ChartSource::Workbook(bytes) => {
            let sheet = Sheet::of(src, &all_series(area));
            !sheet.is_some_and(|s| s.is_in(bytes))
        }
    };
    let levels = |s: &&Element| s.at(&["cat", "multiLvlStrRef"]).is_some();
    let locked = locked || all_series(area).iter().any(levels);
    Some(ChartNow { data, locked })
}

/// `part` and its workbook saying `wanted`.
pub fn edited(
    part: &[u8],
    source: ChartSource,
    wanted: &ChartData,
) -> Result<EditedChart, ChartEditError> {
    let now = chart_now(part, source).ok_or(ChartEditError::Unknown)?;
    let rows = wanted.categories.len();
    let fits = (1..=MAX_ROWS).contains(&rows) && (1..=MAX_SERIES).contains(&wanted.series.len());
    if !fits || wanted.series.iter().any(|s| s.values.len() != rows) {
        return Err(ChartEditError::Size);
    }
    let (src, series) = read(part).ok_or(ChartEditError::Unknown)?;
    let mut out = src.to_string();
    let mut workbook = None;
    let same_data =
        |a: &ChartData, b: &ChartData| (&a.categories, &a.series) == (&b.categories, &b.series);
    if !same_data(&now.data, wanted) {
        if now.locked {
            return Err(ChartEditError::Locked);
        }
        let mut formulas = None;
        if let ChartSource::Workbook(bytes) = source {
            let root = parse(src).ok_or(ChartEditError::Unknown)?;
            let area = root.at(&["chart", "plotArea"]);
            let all = area.map(all_series).unwrap_or_default();
            let sheet = Sheet::of(src, &all).ok_or(ChartEditError::Locked)?;
            let days = category_numbers(src, &all, &series);
            let raw = |c: &str| days.iter().find(|(t, _)| t == c).map(|(_, v)| *v);
            let (bytes, new) = sheet
                .edited(bytes, &now.data, wanted, &raw)
                .ok_or(ChartEditError::Locked)?;
            workbook = Some(bytes);
            formulas = Some(new);
        }
        out = with_series(&out, &series, &now.data, wanted, formulas.as_ref())
            .ok_or(ChartEditError::Unknown)?;
    }
    type Step<'a> = &'a dyn Fn(&str) -> Option<String>;
    let steps: [(bool, Step); 4] = [
        (now.data.kind != wanted.kind, &|s| {
            shape::with_kind(s, wanted.kind?)
        }),
        (now.data.title != wanted.title, &|s| {
            shape::with_title(s, wanted.title.as_deref())
        }),
        (now.data.legend != wanted.legend, &|s| {
            shape::with_legend(s, wanted.legend)
        }),
        (now.data.labels != wanted.labels, &|s| {
            shape::with_labels(s, wanted.labels)
        }),
    ];
    for (_, step) in steps.iter().filter(|(differs, _)| *differs) {
        out = step(&out).ok_or(ChartEditError::Unknown)?;
    }
    Ok(EditedChart {
        part: out.into_bytes(),
        workbook,
    })
}

/// The numbers behind the categories, each with what it reads: a date is the
/// number of its day.
fn category_numbers(src: &str, all: &[&Element], series: &[ChartSeries]) -> Vec<(String, f64)> {
    let numbers = |c: &&Element| c.name == "numCache" || c.name == "numLit";
    let first = all.iter().zip(series).find_map(|(e, s)| {
        let cache = e.child("cat").and_then(cache).filter(numbers)?;
        Some((cache, &s.categories))
    });
    let Some((cache, texts)) = first else {
        return Vec::new();
    };
    let of = |pt: &Element| {
        let at: usize = pt.value(src, "idx")?.parse().ok()?;
        let v: f64 = pt.child("v")?.text(src).trim().parse().ok()?;
        Some((texts.get(at)?.clone(), v))
    };
    cache.children("pt").filter_map(of).collect()
}

/// The elements of `area` that hold series.
fn groups<'e, 'a>(area: &'e Element<'a>) -> Vec<&'e Element<'a>> {
    let holds = |k: &&Element| k.child("ser").is_some();
    area.kids.iter().filter(holds).collect()
}

/// Every series of `area`, in the order of the file.
fn all_series<'e, 'a>(area: &'e Element<'a>) -> Vec<&'e Element<'a>> {
    let of = |g: &'e Element<'a>| g.kids.iter().filter(|k| k.name == "ser");
    groups(area).into_iter().flat_map(of).collect()
}

/// The numbers and texts series `s` keeps of its cells.
fn caches<'e, 'a>(s: &'e Element<'a>) -> Vec<&'e Element<'a>> {
    let holders = s.kids.iter().filter(|k| matches!(k.name, "cat" | "val"));
    holders.filter_map(cache).collect()
}

/// The cache of `holder` (`c:cat`, `c:val`, `c:tx`).
fn cache<'e, 'a>(holder: &'e Element<'a>) -> Option<&'e Element<'a>> {
    let of = |k: &'e Element<'a>| match k.name {
        "numRef" | "strRef" => k
            .kids
            .iter()
            .find(|c| matches!(c.name, "numCache" | "strCache")),
        "numLit" | "strLit" => Some(k),
        _ => None,
    };
    holder.kids.iter().find_map(of)
}

/// A number as a cell and a cache hold it.
fn number(v: f64) -> String {
    let size = v.abs();
    if size != 0.0 && !(1e-7..1e15).contains(&size) {
        format!("{v:E}")
    } else {
        v.to_string()
    }
}

/// `src` with the categories and series of `wanted`.
fn with_series(
    src: &str,
    series: &[ChartSeries],
    now: &ChartData,
    wanted: &ChartData,
    formulas: Option<&Formulas>,
) -> Option<String> {
    let root = parse(src)?;
    let area = root.at(&["chart", "plotArea"])?;
    let all = all_series(area);
    let mut edits = Edits::default();
    let of = |i: usize| wanted.series.iter().position(|s| s.source == Some(i));
    for (i, s) in all.iter().enumerate() {
        match of(i) {
            Some(at) => {
                let text = &src[s.all.clone()];
                let change = SeriesChange {
                    old: &series[i],
                    now,
                    wanted,
                    at,
                    formulas,
                };
                edits.replace(s.all.clone(), change.applied(text)?);
            }
            None => edits.remove(s),
        }
    }
    /* A new series stands behind the one in front of it in the list and
    looks like it, in the next colour. */
    let index = |e: &&Element, name: &str| e.val(src, name).and_then(|v| v.parse::<u32>().ok());
    let above = |name: &str| all.iter().filter_map(|e| index(e, name)).max();
    let (mut idx, mut order) = (above("idx").unwrap_or(0), above("order").unwrap_or(0));
    let kept = |s: &SeriesData| s.source.filter(|i| *i < all.len());
    let first = wanted.series.iter().find_map(kept).unwrap_or(0);
    let mut model = first;
    let mut in_front = true;
    for (at, s) in wanted.series.iter().enumerate() {
        if let Some(i) = kept(s) {
            (model, in_front) = (i, false);
            continue;
        }
        (idx, order) = (idx.checked_add(1)?, order.checked_add(1)?);
        let like = all.get(model)?;
        let text = shape::copied_series(&src[like.all.clone()], idx, order)?;
        let blank = ChartSeries {
            name: String::new(),
            ..series[model].clone()
        };
        let change = SeriesChange {
            old: &blank,
            now,
            wanted,
            at,
            formulas,
        };
        let place = if in_front {
            like.all.start
        } else {
            like.all.end
        };
        edits.insert(place, change.applied(&text)?);
    }
    /* A group that lost all of its series goes, and so do axes nothing
    stands over any more. */
    let gone = |g: &&&Element| {
        let own: Vec<usize> = (0..all.len())
            .filter(|i| g.all.contains(&all[*i].all.start))
            .collect();
        own.iter().all(|i| of(*i).is_none()) && !own.contains(&model)
    };
    let all_groups = groups(area);
    let gone: Vec<&&Element> = all_groups.iter().filter(gone).collect();
    if !gone.is_empty() && gone.len() < all_groups.len() {
        let mut whole = Edits::default();
        for g in &gone {
            whole.remove(g);
        }
        let left = all_groups
            .iter()
            .filter(|g| !gone.iter().any(|x| x.all == g.all));
        let used: Vec<String> = left
            .flat_map(|g| g.children("axId"))
            .filter_map(|a| a.value(src, "val"))
            .collect();
        for axis in area.kids.iter().filter(|k| k.name.ends_with("Ax")) {
            if axis.val(src, "axId").is_some_and(|id| !used.contains(&id)) {
                whole.remove(axis);
            }
        }
        /* The series of the groups that stay are changed in a second pass:
        no change lies in another. */
        let rest = whole.applied(src);
        let kept: Vec<usize> = (0..all.len())
            .filter(|i| !gone.iter().any(|g| g.all.contains(&all[*i].all.start)))
            .collect();
        let series: Vec<ChartSeries> = kept.iter().map(|i| series[*i].clone()).collect();
        let mut wanted = wanted.clone();
        for s in &mut wanted.series {
            s.source = s.source.and_then(|i| kept.iter().position(|k| *k == i));
        }
        return with_series(&rest, &series, now, &wanted, formulas);
    }
    Some(edits.applied(src))
}

/// One series on its way.
struct SeriesChange<'a> {
    old: &'a ChartSeries,
    now: &'a ChartData,
    wanted: &'a ChartData,
    /// Its place in the wanted list.
    at: usize,
    formulas: Option<&'a Formulas>,
}

/// What stands behind the values of a series.
const BEHIND_NAME: [&str; 2] = ["idx", "order"];
const BEFORE_VALUES: [&str; 14] = [
    "idx",
    "order",
    "tx",
    "spPr",
    "invertIfNegative",
    "pictureOptions",
    "marker",
    "explosion",
    "dPt",
    "dLbls",
    "trendline",
    "errBars",
    "cat",
    "val",
];

impl SeriesChange<'_> {
    fn applied(&self, src: &str) -> Option<String> {
        let ser = parse(src)?;
        let new = &self.wanted.series[self.at];
        let mut edits = Edits::default();
        let formula =
            |of: fn(&Formulas, usize) -> Option<String>| self.formulas.and_then(|f| of(f, self.at));
        self.name(src, &ser, new, formula(Formulas::name), &mut edits);
        self.categories(src, &ser, formula(Formulas::categories), &mut edits);
        self.values(src, &ser, new, formula(Formulas::values), &mut edits);
        Some(edits.applied(src))
    }

    fn name(
        &self,
        src: &str,
        ser: &Element,
        new: &SeriesData,
        formula: Option<String>,
        edits: &mut Edits,
    ) {
        let q = |name: &str| ser.qname(name);
        let (pt, v, count) = (q("pt"), q("v"), q("ptCount"));
        let said = escaped(&new.name);
        let one = format!("<{count} val=\"1\"/><{pt} idx=\"0\"><{v}>{said}</{v}></{pt}>");
        let Some(tx) = ser.child("tx") else {
            if new.name.is_empty() {
                return;
            }
            let tx = q("tx");
            let inside = match formula {
                Some(f) => {
                    let (r, f_, c) = (q("strRef"), q("f"), q("strCache"));
                    format!("<{r}><{f_}>{}</{f_}><{c}>{one}</{c}></{r}>", escaped(&f))
                }
                None => format!("<{v}>{said}</{v}>"),
            };
            edits.insert(ser.behind(&BEHIND_NAME), format!("<{tx}>{inside}</{tx}>"));
            return;
        };
        if let (Some(f), Some(place)) = (formula, tx.at(&["strRef", "f"])) {
            edits.fill(src, place, &escaped(&f));
        }
        if self.old.name == new.name {
            return;
        }
        match (cache(tx), tx.child("v")) {
            (Some(c), _) => edits.fill(src, c, &one),
            (None, Some(v)) => edits.fill(src, v, &said),
            (None, None) => edits.fill(src, tx, &format!("<{v}>{said}</{v}>")),
        }
    }

    fn categories(&self, src: &str, ser: &Element, formula: Option<String>, edits: &mut Edits) {
        let Some(cat) = ser.child("cat") else {
            /* A chart that counts its categories goes on doing so. */
            if self.wanted.categories.iter().all(String::is_empty) {
                return;
            }
            let cat = ser.qname("cat");
            let at = ser.behind(&BEFORE_VALUES[..12]);
            let source = self.texts(ser, formula.as_deref());
            edits.insert(at, format!("<{cat}>{source}</{cat}>"));
            return;
        };
        if let Some(f) = &formula
            && let Some(r) = cat
                .kids
                .iter()
                .find(|k| matches!(k.name, "strRef" | "numRef"))
            && let Some(place) = r.child("f")
        {
            edits.fill(src, place, &escaped(f));
        }
        if self.now.categories == self.wanted.categories {
            return;
        }
        let Some(kept) = cache(cat) else {
            edits.fill(src, cat, &self.texts(ser, formula.as_deref()));
            return;
        };
        /* What reads as before is written as before: a date stays the
        number of its day. */
        let raw = |text: &str| {
            let at = self.old.categories.iter().position(|c| c == text)?;
            let pt = kept
                .children("pt")
                .find(|p| p.value(src, "idx").as_deref() == Some(&at.to_string()))?;
            Some(pt.child("v")?.text(src))
        };
        let numbers = matches!(kept.name, "numCache" | "numLit");
        let texts: Vec<Option<String>> = self
            .wanted
            .categories
            .iter()
            .map(|c| match (c.is_empty(), numbers) {
                (true, _) => None,
                (false, false) => Some(c.clone()),
                (false, true) => raw(c).or_else(|| {
                    let v: f64 = c.trim().parse().ok()?;
                    v.is_finite().then(|| number(v))
                }),
            })
            .collect();
        let lost = self
            .wanted
            .categories
            .iter()
            .zip(&texts)
            .any(|(c, t)| !c.is_empty() && t.is_none());
        if lost {
            /* A word among the numbers: all of them are texts now. */
            let old = cat
                .kids
                .iter()
                .find_map(|k| k.child("f"))
                .map(|f| f.text(src));
            edits.fill(
                src,
                cat,
                &self.texts(ser, formula.as_deref().or(old.as_deref())),
            );
            return;
        }
        set_points(src, kept, &texts, |a, b| a == b, edits);
    }

    /// The categories as a source of texts.
    fn texts(&self, like: &Element, formula: Option<&str>) -> String {
        let q = |name: &str| like.qname(name);
        let (pt, v, count) = (q("pt"), q("v"), q("ptCount"));
        let points: String = self
            .wanted
            .categories
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.is_empty())
            .map(|(i, c)| format!("<{pt} idx=\"{i}\"><{v}>{}</{v}></{pt}>", escaped(c)))
            .collect();
        let all = format!(
            "<{count} val=\"{}\"/>{points}",
            self.wanted.categories.len()
        );
        match formula {
            Some(f) => {
                let (r, f_, c) = (q("strRef"), q("f"), q("strCache"));
                format!("<{r}><{f_}>{}</{f_}><{c}>{all}</{c}></{r}>", escaped(f))
            }
            None => {
                let lit = q("strLit");
                format!("<{lit}>{all}</{lit}>")
            }
        }
    }

    fn values(
        &self,
        src: &str,
        ser: &Element,
        new: &SeriesData,
        formula: Option<String>,
        edits: &mut Edits,
    ) {
        let texts: Vec<Option<String>> = new.values.iter().map(|v| v.map(number)).collect();
        let val = ser.child("val");
        if let (Some(f), Some(place)) = (&formula, val.and_then(|v| v.at(&["numRef", "f"]))) {
            edits.fill(src, place, &escaped(f));
        }
        if let Some(kept) = val.and_then(cache) {
            let same = |a: &str, b: &str| matches!((a.trim().parse::<f64>(), b.parse::<f64>()), (Ok(a), Ok(b)) if a == b);
            set_points(src, kept, &texts, same, edits);
            return;
        }
        let q = |name: &str| ser.qname(name);
        let (pt, v, count, lit) = (q("pt"), q("v"), q("ptCount"), q("numLit"));
        let points: String = texts
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let t = t.as_ref()?;
                Some(format!("<{pt} idx=\"{i}\"><{v}>{t}</{v}></{pt}>"))
            })
            .collect();
        let format = q("formatCode");
        let content = format!(
            "<{lit}><{format}>General</{format}><{count} val=\"{}\"/>{points}</{lit}>",
            texts.len()
        );
        match val {
            Some(val) => edits.fill(src, val, &content),
            None => {
                let val = q("val");
                edits.insert(
                    ser.behind(&BEFORE_VALUES),
                    format!("<{val}>{content}</{val}>"),
                );
            }
        }
    }
}

/// The points of `cache` say `texts`; one that says `same` already is left
/// as it is written.
fn set_points(
    src: &str,
    cache: &Element,
    texts: &[Option<String>],
    same: impl Fn(&str, &str) -> bool,
    edits: &mut Edits,
) {
    let q = |name: &str| cache.qname(name);
    let n = texts.len().to_string();
    let mut at = cache.behind(&["formatCode", "ptCount"]);
    match cache.child("ptCount") {
        Some(count) => edits.set(src, count, "val", &n),
        None => edits.insert(at, format!("<{} val=\"{n}\"/>", q("ptCount"))),
    }
    let mut there: Vec<Option<&Element>> = vec![None; texts.len()];
    for pt in cache.children("pt") {
        let index = pt.value(src, "idx").and_then(|i| i.parse::<usize>().ok());
        match index.and_then(|i| there.get_mut(i)) {
            Some(place) if place.is_none() => *place = Some(pt),
            _ => edits.remove(pt),
        }
    }
    let (pt, v) = (q("pt"), q("v"));
    for (i, (text, old)) in texts.iter().zip(there).enumerate() {
        match (text, old) {
            (Some(t), Some(p)) => {
                at = p.all.end;
                match p.child("v") {
                    Some(v) if same(&v.text(src), t) => {}
                    Some(v) => edits.fill(src, v, &escaped(t)),
                    None => edits.fill(src, p, &format!("<{v}>{}</{v}>", escaped(t))),
                }
            }
            (None, Some(p)) => {
                at = p.all.end;
                edits.remove(p);
            }
            (Some(t), None) => {
                let t = escaped(t);
                edits.insert(at, format!("<{pt} idx=\"{i}\"><{v}>{t}</{v}></{pt}>"));
            }
            (None, None) => {}
        }
    }
}
