//! Issue #947 — a chart's kind, title, legend and labels, and what a new
//! series takes from the one beside it. The order of the elements is the
//! schema's (ECMA-376 Part 1, 21.2.2): Word opens no chart that breaks it.

use super::markup::{Edits, Element, escaped, parse};
use super::{ChartChoice, all_series, groups};
use engine::chart::LegendPosition;

const DRAWING_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
/// The children of a series that stand in front of its labels.
const BEFORE_LABELS: [&str; 9] = [
    "idx",
    "order",
    "tx",
    "spPr",
    "invertIfNegative",
    "pictureOptions",
    "marker",
    "explosion",
    "dPt",
];

/// Series `src` as the model of a new one: its looks, none of its points'.
pub(super) fn copied_series(src: &str, idx: u32, order: u32) -> Option<String> {
    let ser = parse(src)?;
    let mut edits = Edits::default();
    let old: u32 = ser
        .val(src, "idx")
        .and_then(|i| i.parse().ok())
        .unwrap_or(0);
    for (name, value) in [("idx", idx), ("order", order)] {
        if let Some(e) = ser.child(name) {
            edits.set(src, e, "val", &value.to_string());
        }
    }
    for k in &ser.kids {
        match k.name {
            "tx" | "dPt" | "trendline" | "errBars" | "extLst" => edits.remove(k),
            "dLbls" => k.children("dLbl").for_each(|l| edits.remove(l)),
            /* The next colour of the theme; a colour of the author's own is
            the other series'. */
            "spPr" | "marker" if any(k, &|e| e.name == "srgbClr") => {
                if k.name == "spPr" {
                    edits.remove(k);
                } else if let Some(shape) = k.child("spPr") {
                    edits.remove(shape);
                }
            }
            "spPr" | "marker" => {
                let accent = |i: u32| format!("accent{}", i % 6 + 1);
                each(k, &mut |e| {
                    if e.name == "schemeClr" && e.value(src, "val") == Some(accent(old)) {
                        edits.set(src, e, "val", &accent(idx));
                    }
                });
            }
            _ => {}
        }
    }
    Some(edits.applied(src))
}

pub(super) fn each<'e, 'a>(e: &'e Element<'a>, f: &mut impl FnMut(&'e Element<'a>)) {
    f(e);
    for k in &e.kids {
        each(k, f);
    }
}

fn any(e: &Element, is: &dyn Fn(&Element) -> bool) -> bool {
    is(e) || e.kids.iter().any(|k| any(k, is))
}

/* -------------------------------- kind -------------------------------- */

fn is_round(kind: ChartChoice) -> bool {
    matches!(kind, ChartChoice::Pie | ChartChoice::Doughnut)
}

/// The chart, which has one group of series, as `kind`.
pub(super) fn with_kind(src: &str, kind: ChartChoice) -> Option<String> {
    let root = parse(src)?;
    let chart = root.child("chart")?;
    let area = chart.child("plotArea")?;
    let group = groups(area).into_iter().next()?;
    let mut edits = Edits::default();
    let lying = kind == ChartChoice::Bar;
    let q = |name: &str| group.qname(name);
    let flag = |name: &str, value: &str| format!("<{} val=\"{value}\"/>", q(name));
    if matches!(kind, ChartChoice::Column | ChartChoice::Bar)
        && matches!(group.name, "barChart" | "bar3DChart")
        && let Some(dir) = group.child("barDir")
    {
        edits.set(src, dir, "val", if lying { "bar" } else { "col" });
        turn_axes(src, area, lying, "between", &mut edits);
        return Some(edits.applied(src));
    }
    let stacked = group.val(src, "grouping").filter(|g| g.contains("tacked"));
    let standard = |name: &str| stacked.clone().unwrap_or(name.into());
    let name = match kind {
        ChartChoice::Column | ChartChoice::Bar => "barChart",
        ChartChoice::Line => "lineChart",
        ChartChoice::Area => "areaChart",
        ChartChoice::Pie => "pieChart",
        ChartChoice::Doughnut => "doughnutChart",
    };
    let mut out = format!("<{}>", q(name));
    match kind {
        ChartChoice::Column | ChartChoice::Bar => {
            out += &flag("barDir", if lying { "bar" } else { "col" });
            out += &flag("grouping", &standard("clustered"));
        }
        ChartChoice::Line | ChartChoice::Area => out += &flag("grouping", &standard("standard")),
        _ => {}
    }
    out += &flag("varyColors", if is_round(kind) { "1" } else { "0" });
    for s in group.children("ser") {
        out += &series_as(
            &src[s.all.clone()],
            group.name,
            kind,
            drawing_prefix(src, &root),
        )?;
    }
    if let Some(l) = group.child("dLbls") {
        out += &without_places(&src[l.all.clone()])?;
    }
    match kind {
        ChartChoice::Column | ChartChoice::Bar => {
            out += &flag("gapWidth", "150");
            if stacked.is_some() {
                out += &flag("overlap", "100");
            }
        }
        ChartChoice::Line => out += &flag("marker", "1"),
        ChartChoice::Pie => out += &flag("firstSliceAng", "0"),
        ChartChoice::Doughnut => out += &(flag("firstSliceAng", "0") + &flag("holeSize", "50")),
        ChartChoice::Area => {}
    }
    let axes: Vec<&Element> = area.kids.iter().filter(|k| is_axis(k)).collect();
    let mut new_axes = String::new();
    if is_round(kind) {
        let below = area.children("dTable");
        axes.iter()
            .copied()
            .chain(below)
            .for_each(|a| edits.remove(a));
    } else {
        let plane = |a: &&&Element| a.name != "serAx";
        let ids: Vec<String> = axes
            .iter()
            .filter(plane)
            .filter_map(|a| a.val(src, "axId"))
            .take(2)
            .collect();
        axes.iter()
            .filter(|a| a.name == "serAx")
            .for_each(|a| edits.remove(a));
        let ids = match <[String; 2]>::try_from(ids) {
            Ok(ids) => ids,
            Err(_) => {
                axes.iter().for_each(|a| edits.remove(a));
                new_axes = minted_axes(&q, lying);
                [AXES[0].to_string(), AXES[1].to_string()]
            }
        };
        out += &(flag("axId", &ids[0]) + &flag("axId", &ids[1]));
        let between = match kind {
            ChartChoice::Area => "midCat",
            _ => "between",
        };
        turn_axes(src, area, lying, between, &mut edits);
    }
    out += &format!("</{}>{new_axes}", q(name));
    edits.replace(group.all.clone(), out);
    for solid in ["view3D", "floor", "sideWall", "backWall"] {
        chart.children(solid).for_each(|e| edits.remove(e));
    }
    Some(edits.applied(src))
}

/// The ids of axes that did not exist.
const AXES: [&str; 2] = ["500000001", "500000002"];

fn is_axis(e: &Element) -> bool {
    matches!(e.name, "catAx" | "dateAx" | "valAx" | "serAx")
}

fn minted_axes(q: &dyn Fn(&str) -> String, lying: bool) -> String {
    let flag = |name: &str, value: &str| format!("<{} val=\"{value}\"/>", q(name));
    let axis = |name: &str, id: usize, pos: &str, own: &str, last: &str| {
        let scaling = q("scaling");
        [
            &format!("<{}>", q(name)),
            &flag("axId", AXES[id]),
            &format!("<{scaling}>{}</{scaling}>", flag("orientation", "minMax")),
            &flag("delete", "0"),
            &flag("axPos", pos),
            own,
            &flag("majorTickMark", "out"),
            &flag("minorTickMark", "none"),
            &flag("tickLblPos", "nextTo"),
            &flag("crossAx", AXES[1 - id]),
            &flag("crosses", "autoZero"),
            last,
            &format!("</{}>", q(name)),
        ]
        .concat()
    };
    let (cat, val) = if lying { ("l", "b") } else { ("b", "l") };
    let grid = format!("<{}/>", q("majorGridlines"));
    axis("catAx", 0, cat, "", "") + &axis("valAx", 1, val, &grid, &flag("crossBetween", "between"))
}

/// The axes of `area` where bars that lie (or stand) need them.
fn turn_axes(src: &str, area: &Element, lying: bool, between: &str, edits: &mut Edits) {
    for a in area.kids.iter().filter(|k| is_axis(k)) {
        let below = (a.name == "valAx") == lying;
        if let Some(pos) = a.child("axPos") {
            let far = matches!(pos.value(src, "val").as_deref(), Some("t" | "r"));
            let to = match (below, far) {
                (true, false) => "b",
                (true, true) => "t",
                (false, false) => "l",
                (false, true) => "r",
            };
            edits.set(src, pos, "val", to);
        }
        if let Some(c) = a.child("crossBetween") {
            edits.set(src, c, "val", between);
        }
    }
}

/// One series of a group `from` in a chart of `kind`.
fn series_as(
    src: &str,
    from: &str,
    kind: ChartChoice,
    (a, declared): (String, &str),
) -> Option<String> {
    let ser = parse(src)?;
    let line = kind == ChartChoice::Line;
    let was_line = from.starts_with("line");
    let was_round = from.starts_with("pie") || from.starts_with("doughnut");
    let mut edits = Edits::default();
    for k in &ser.kids {
        match k.name {
            "idx" | "order" | "tx" | "cat" | "val" => {}
            "trendline" | "errBars" if !is_round(kind) => {}
            "dLbls" => edits.replace(k.all.clone(), without_places(&src[k.all.clone()])?),
            "dPt" if is_round(kind) && was_round => {}
            "spPr" if is_round(kind) => edits.remove(k),
            /* The colour of a line is that of its stroke, of a column that of
            its inside. */
            "spPr" if line != was_line => {
                let paint = if line {
                    k.child("solidFill")
                } else {
                    k.at(&["ln", "solidFill"])
                };
                match paint.map(|p| (&src[p.all.clone()], p.prefix)) {
                    Some((fill, _)) if !line => edits.fill(src, k, fill),
                    Some((fill, a)) => {
                        let own =
                            format!("<{a}ln w=\"28575\" cap=\"rnd\">{fill}<{a}round/></{a}ln>");
                        edits.fill(src, k, &own);
                    }
                    None => edits.remove(k),
                }
            }
            "spPr" => {}
            _ => edits.remove(k),
        }
    }
    if line {
        let (marker, smooth) = (ser.qname("marker"), ser.qname("smooth"));
        let none = format!(
            "<{marker}><{} val=\"none\"/></{marker}>",
            ser.qname("symbol")
        );
        edits.insert(ser.behind(&["idx", "order", "tx", "spPr"]), none);
        let end = ser.inner.as_ref()?.end;
        edits.insert(end, format!("<{smooth} val=\"0\"/>"));
    }
    if is_round(kind) && !was_round {
        edits.insert(
            ser.behind(&BEFORE_LABELS),
            coloured_points(src, &ser, &a, declared),
        );
    }
    Some(edits.applied(src))
}

/// The first twelve points of `ser`, each in a colour of the theme with a white
/// line around it: a round chart as Word writes one. Where a point says
/// nothing, LibreOffice draws it white on white in a document without a theme.
fn coloured_points(src: &str, ser: &Element, a: &str, declared: &str) -> String {
    let held = ser.at(&["val", "numRef", "numCache"]);
    let held = held.or_else(|| ser.at(&["val", "numLit"]));
    let count = held.and_then(|h| h.val(src, "ptCount"));
    let count: usize = count.and_then(|n| n.parse().ok()).unwrap_or(0);
    let q = |name: &str| ser.qname(name);
    let mut out = String::new();
    for i in 0..count.min(12) {
        let darker = match i {
            0..6 => String::new(),
            _ => format!("<{a}lumMod val=\"60000\"/>"),
        };
        out += &format!(
            "<{pt}><{} val=\"{i}\"/><{} val=\"0\"/><{sp}{declared}><{a}solidFill>\
             <{a}schemeClr val=\"accent{}\">{darker}</{a}schemeClr></{a}solidFill>\
             <{a}ln w=\"19050\"><{a}solidFill><{a}schemeClr val=\"bg1\"/></{a}solidFill>\
             </{a}ln></{sp}></{pt}>",
            q("idx"),
            q("bubble3D"),
            i % 6 + 1,
            pt = q("dPt"),
            sp = q("spPr"),
        );
    }
    out
}

/// Labels without their places: each kind has its own words for them.
fn without_places(src: &str) -> Option<String> {
    let labels = parse(src)?;
    let mut edits = Edits::default();
    each(&labels, &mut |e| {
        if e.name == "dLblPos" {
            edits.remove(e);
        }
    });
    Some(edits.applied(src))
}

/* -------------------------------- title -------------------------------- */

/// The prefix the part has for the drawing language, with its colon, and
/// what declares one where it has none.
fn drawing_prefix(src: &str, root: &Element) -> (String, &'static str) {
    let tag = &src[root.tag.clone()];
    let bound = tag.split("xmlns:").skip(1).find_map(|rest| {
        let (prefix, value) = rest.split_once('=')?;
        let value = value.trim_start();
        value[1.min(value.len())..]
            .starts_with(DRAWING_NS)
            .then(|| format!("{}:", prefix.trim()))
    });
    match bound {
        Some(prefix) => (prefix, ""),
        None => (
            "a:".into(),
            " xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"",
        ),
    }
}

/// The chart with `title`, or without any.
pub(super) fn with_title(src: &str, title: Option<&str>) -> Option<String> {
    let root = parse(src)?;
    let chart = root.child("chart")?;
    let mut edits = Edits::default();
    let q = |name: &str| chart.qname(name);
    let own = chart.child("title");
    let off = if title.is_none() { "1" } else { "0" };
    if let (Some(e), None) = (own, title) {
        edits.remove(e);
    }
    if let Some(title) = title {
        let (a, declared) = drawing_prefix(src, &root);
        let said = escaped(title);
        let run = format!("<{a}r><{a}rPr lang=\"en-US\"/><{a}t>{said}</{a}t></{a}r>");
        match own {
            None => {
                let (t, tx, rich) = (q("title"), q("tx"), q("rich"));
                let new = format!(
                    "<{t}{declared}><{tx}><{rich}><{a}bodyPr/><{a}p>{run}</{a}p></{rich}></{tx}>\
                     <{} val=\"0\"/></{t}>",
                    q("overlay")
                );
                edits.insert(chart.tag.end, new);
            }
            Some(e) => say(src, e, &said, &run, &a, declared, &mut edits),
        }
    }
    match chart.child("autoTitleDeleted") {
        Some(e) => edits.set(src, e, "val", off),
        None => {
            let at = own.map_or(chart.tag.end, |t| t.all.end);
            edits.insert(at, format!("<{} val=\"{off}\"/>", q("autoTitleDeleted")));
        }
    }
    Some(edits.applied(src))
}

/// Title `e` says `said`, in the looks of its first words.
fn say(src: &str, e: &Element, said: &str, run: &str, a: &str, declared: &str, edits: &mut Edits) {
    if let Some(rich) = e.at(&["tx", "rich"]) {
        let mut paragraphs = rich.children("p");
        let Some(first) = paragraphs.next() else {
            let end = rich.inner.as_ref().map_or(rich.all.end, |i| i.end);
            edits.insert(end, format!("<{a}p{declared}>{run}</{a}p>"));
            return;
        };
        paragraphs.for_each(|p| edits.remove(p));
        let runs = first
            .kids
            .iter()
            .filter(|k| matches!(k.name, "r" | "fld" | "br"));
        let kept = first
            .kids
            .iter()
            .find(|k| k.name == "r" && k.child("t").is_some());
        for r in runs.filter(|r| kept.is_none_or(|k| k.all != r.all)) {
            edits.remove(r);
        }
        match kept.and_then(|k| k.child("t")) {
            Some(t) => edits.fill(src, t, said),
            None if first.inner.is_none() => {
                edits.replace(first.all.clone(), format!("<{a}p{declared}>{run}</{a}p>"));
            }
            None => edits.insert(first.behind(&["pPr"]), run),
        }
        return;
    }
    /* An automatic title: its looks stand in `txPr`. */
    let look = e.child("txPr");
    let paragraph = look.and_then(|l| l.child("p"));
    let inside = match (look, paragraph) {
        (Some(l), Some(p)) if p.inner.is_some() => {
            let at = p.behind(&["pPr"]);
            let whole = l.inner.clone().unwrap_or(at..at);
            [&src[whole.start..at], run, &src[at..whole.end]].concat()
        }
        _ => format!("<{a}bodyPr/><{a}p>{run}</{a}p>"),
    };
    let (tx, rich) = (e.qname("tx"), e.qname("rich"));
    let new = format!("<{tx}><{rich}{declared}>{inside}</{rich}></{tx}>");
    match e.child("tx") {
        Some(old) => edits.replace(old.all.clone(), new),
        None if e.inner.is_none() => edits.fill(src, e, &new),
        None => edits.insert(e.tag.end, new),
    }
    if let Some(l) = look {
        edits.remove(l);
    }
}

/* --------------------------- legend, labels --------------------------- */

pub(super) fn with_legend(src: &str, position: Option<LegendPosition>) -> Option<String> {
    let root = parse(src)?;
    let chart = root.child("chart")?;
    let mut edits = Edits::default();
    let q = |name: &str| chart.qname(name);
    let at = position.map(|p| match p {
        LegendPosition::Right => "r",
        LegendPosition::Bottom => "b",
        LegendPosition::Top => "t",
        LegendPosition::Left => "l",
        LegendPosition::TopRight => "tr",
    });
    match (chart.child("legend"), at) {
        (Some(e), None) => edits.remove(e),
        (Some(e), Some(at)) => {
            match e.child("legendPos") {
                Some(p) => edits.set(src, p, "val", at),
                None => {
                    let pos = format!("<{} val=\"{at}\"/>", q("legendPos"));
                    let rest = e.content(src);
                    edits.fill(src, e, &(pos + rest));
                    return Some(edits.applied(src));
                }
            }
            /* The place it was dragged to is not the new one. */
            e.children("layout").for_each(|l| edits.remove(l));
        }
        (None, Some(at)) => {
            let l = q("legend");
            let new = format!(
                "<{l}><{} val=\"{at}\"/><{} val=\"0\"/></{l}>",
                q("legendPos"),
                q("overlay")
            );
            edits.insert(chart.child("plotArea")?.all.end, new);
        }
        (None, None) => {}
    }
    Some(edits.applied(src))
}

/// Every point with its number (a slice with its share), or none.
pub(super) fn with_labels(src: &str, on: bool) -> Option<String> {
    let root = parse(src)?;
    let area = root.at(&["chart", "plotArea"])?;
    let mut edits = Edits::default();
    let holders = groups(area).into_iter().chain(all_series(area));
    if !on {
        for h in holders {
            h.children("dLbls").for_each(|l| edits.remove(l));
        }
        return Some(edits.applied(src));
    }
    for g in groups(area) {
        let share = g.name.starts_with("pie") || g.name.starts_with("doughnut");
        let shown = if share { "showPercent" } else { "showVal" };
        for s in g.children("ser") {
            let old = s.child("dLbls");
            if let Some(flag) = old.and_then(|l| l.child(shown)) {
                edits.set(src, flag, "val", "1");
                continue;
            }
            let l = s.qname("dLbls");
            let flags: String = [
                "showLegendKey",
                "showVal",
                "showCatName",
                "showSerName",
                "showPercent",
                "showBubbleSize",
            ]
            .iter()
            .map(|f| format!("<{} val=\"{}\"/>", s.qname(f), u8::from(*f == shown)))
            .collect();
            let new = format!("<{l}>{flags}</{l}>");
            match old {
                Some(old) => edits.replace(old.all.clone(), new),
                None => edits.insert(s.behind(&BEFORE_LABELS), new),
            }
        }
    }
    Some(edits.applied(src))
}
