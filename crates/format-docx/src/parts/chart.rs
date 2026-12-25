//! Issue #859 — `word/charts/chartN.xml` (`c:chartSpace`, ECMA-376 Part 1
//! §21.2) → [`engine::chart::ChartSpec`]: the cached data and the formatting a
//! chart is drawn from, every colour and font decided through the theme.
//!
//! Read-only: the part rides the package byte for byte. Reading never fails:
//! a damaged part and a chart kind this reader does not draw (radar, bubble,
//! `cx:` charts, …) end in a spec without plots, which paints as a frame
//! naming the chart.
//!
//! Matching is by LOCAL name, like the theme reader's: a chart part is not
//! bound to the `c:` / `a:` prefixes. The part is untrusted input: the tree
//! below is bounded in nodes, depth and text, and every list the spec keeps
//! has its own cap (`engine::chart::MAX_CHART_*`).

use engine::chart::{
    AxisCrossing, AxisPair, BlanksAs, ChartAxis, ChartFont, ChartGrouping, ChartLabels,
    ChartLegend, ChartLine, ChartMarker, ChartOffset, ChartPaint, ChartPlace, ChartPlot,
    ChartSeries, ChartShape, ChartSpec, ChartTable, ChartText, DEFAULT_ACCENTS, DataTable,
    LabelParts, LabelPiece, LabelPosition, LegendPosition, MAX_CHART_POINTS, MAX_CHART_SERIES,
    MAX_CHART_TEXT_CHARS, MAX_CHARTS, MarkerSymbol, PlotKind, PointLabel, TickLabels, TickMark,
    TrendKind, Trendline, format_number,
};
use engine::{Block, DocumentTheme, InlineKind, SchemeColor};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Elements one part's tree keeps; a larger part is not drawn.
const MAX_NODES: usize = 300_000;
/// Element depth below which nothing of a chart is looked for.
const MAX_DEPTH: usize = 40;
/// Trend lines one series keeps.
const MAX_TRENDLINES: usize = 8;
/// Issue #1406 — labels of single points that the series of a group take over
/// from it, in all of them together. Every series without labels of its own
/// has a copy: 4,096 labels for 255 series, 26 KB of a file, took 2.3 GB. Four
/// series with a label at every point a chart may have keep them all; beyond
/// that the last points show the group's common label. Word writes the labels
/// of single points into the series, never into the group.
const MAX_GROUP_LABELS: usize = 4 * MAX_CHART_POINTS;
/// The extensions of Office 2013 that say what labels show: a series' cells
/// for "Value From Cells", and that labels show them. All others are skipped.
const LABEL_EXTENSIONS: [&str; 2] = [
    "{02D57815-91ED-43cb-92C2-25804820EDAC}",
    "{CE6537A1-D6FC-4f65-9D91-7224C49458BB}",
];

/// One element, by local name.
#[derive(Default)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    text: String,
    kids: Vec<Node>,
}

impl Node {
    fn child(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find(|k| k.name == name)
    }

    fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.kids.iter().filter(move |k| k.name == name)
    }

    /// The first element at `path` below this one.
    fn at(&self, path: &[&str]) -> Option<&Node> {
        path.iter().try_fold(self, |n, step| n.child(step))
    }

    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// `val` of the child element `name`.
    fn val(&self, name: &str) -> Option<&str> {
        self.child(name)?.attr("val")
    }

    /// A `CT_Boolean` child: the element without `val` is ON; `absent`
    /// when there is no such child.
    fn flag(&self, name: &str, absent: bool) -> bool {
        match self.child(name) {
            None => absent,
            Some(n) => !matches!(n.attr("val"), Some("0" | "false" | "off")),
        }
    }

    fn number(&self, name: &str) -> Option<f64> {
        finite(self.val(name)?)
    }

    fn index(&self, name: &str) -> Option<u32> {
        self.val(name)?.trim().parse().ok()
    }

    /// Below the extensions that are kept, the first element `name`.
    fn extension(&self, name: &str) -> Option<&Node> {
        let list = self.child("extLst")?;
        list.children("ext").find_map(|e| e.child(name))
    }
}

/// A number of the file: finite, or nothing. A percentage may carry its
/// sign (`Strict`).
fn finite(s: &str) -> Option<f64> {
    let v: f64 = s.trim().trim_end_matches('%').parse().ok()?;
    v.is_finite().then_some(v)
}

fn local(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|b| *b == b':') {
        Some(i) => &name[i + 1..],
        None => name,
    }
}

fn node_of(e: &BytesStart) -> Node {
    Node {
        name: String::from_utf8_lossy(local(e.name().as_ref())).into_owned(),
        attrs: e
            .attributes()
            .flatten()
            .filter(|a| !a.key.as_ref().starts_with(b"xmlns"))
            .take(32)
            .filter_map(|a| {
                let v = a.unescape_value().ok()?;
                let k = String::from_utf8_lossy(local(a.key.as_ref())).into_owned();
                Some((k, bounded(&v)))
            })
            .collect(),
        ..Node::default()
    }
}

fn bounded(s: &str) -> String {
    match s.char_indices().nth(MAX_CHART_TEXT_CHARS) {
        Some((end, _)) => s[..end].to_string(),
        None => s.to_string(),
    }
}

/// The part as a bounded tree; `None` when it is no XML document or larger
/// than a chart this reader draws.
fn tree(xml: &[u8]) -> Option<Node> {
    let mut reader = Reader::from_reader(crate::parts::document::strip_utf8_bom(xml));
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut open: Vec<Node> = Vec::new();
    let mut nodes = 0usize;
    /* Depth inside a subtree that is not kept (extensions, too deep). */
    let mut skipped = 0usize;
    loop {
        match reader.read_event_into(&mut buf).ok()? {
            Event::Start(e) => {
                let skip = skipped > 0 || open.len() >= MAX_DEPTH || {
                    local(e.name().as_ref()) == b"ext" && {
                        let known = node_of(&e);
                        !known
                            .attr("uri")
                            .is_some_and(|u| LABEL_EXTENSIONS.contains(&u))
                    }
                };
                if skip {
                    skipped += 1;
                } else {
                    nodes += 1;
                    open.push(node_of(&e));
                }
            }
            Event::Empty(e) if skipped == 0 => {
                nodes += 1;
                let n = node_of(&e);
                match open.last_mut() {
                    Some(p) => p.kids.push(n),
                    None => return Some(n),
                }
            }
            Event::End(_) => {
                if skipped > 0 {
                    skipped -= 1;
                } else {
                    let n = open.pop()?;
                    match open.last_mut() {
                        Some(p) => p.kids.push(n),
                        None => return Some(n),
                    }
                }
            }
            Event::Text(t) if skipped == 0 => {
                if let Some(n) = open.last_mut()
                    && matches!(
                        n.name.as_str(),
                        "v" | "t" | "formatCode" | "separator" | "name"
                    )
                    && let Ok(s) = t.unescape()
                {
                    let room = MAX_CHART_TEXT_CHARS.saturating_sub(n.text.len());
                    n.text.extend(s.chars().take(room));
                }
            }
            Event::CData(t) if skipped == 0 => {
                if let Some(n) = open.last_mut()
                    && let Ok(s) = std::str::from_utf8(&t)
                {
                    let room = MAX_CHART_TEXT_CHARS.saturating_sub(n.text.len());
                    n.text.extend(s.chars().take(room));
                }
            }
            Event::Eof => return None,
            _ => {}
        }
        if nodes > MAX_NODES {
            return None;
        }
        buf.clear();
    }
}

/// What a chart takes from the document around it.
struct Env<'a> {
    theme: Option<&'a DocumentTheme>,
    accents: [[u8; 3]; 6],
    /// [`ChartSpec::cut_short`].
    cut_short: Cell<bool>,
}

impl Env<'_> {
    fn new(theme: Option<&DocumentTheme>) -> Env<'_> {
        let mut accents = DEFAULT_ACCENTS;
        let slots = [
            SchemeColor::Accent1,
            SchemeColor::Accent2,
            SchemeColor::Accent3,
            SchemeColor::Accent4,
            SchemeColor::Accent5,
            SchemeColor::Accent6,
        ];
        for (a, slot) in accents.iter_mut().zip(slots) {
            if let Some(rgb) = theme.and_then(|t| t.colors.get(slot)) {
                *a = rgb;
            }
        }
        Env {
            theme,
            accents,
            cut_short: Cell::new(false),
        }
    }

    /// `all` of something, as many as a chart draws: `most`.
    fn up_to<T>(&self, most: usize, all: impl Iterator<Item = T>) -> impl Iterator<Item = T> {
        let cut_short = &self.cut_short;
        all.enumerate().map_while(move |(i, one)| {
            cut_short.set(cut_short.get() || i == most);
            (i < most).then_some(one)
        })
    }

    /// `a:schemeClr val`.
    fn scheme(&self, name: &str) -> Option<[u8; 3]> {
        let (slot, fallback) = match name {
            "tx1" | "dk1" => (SchemeColor::Dark1, [0, 0, 0]),
            "bg1" | "lt1" => (SchemeColor::Light1, [255, 255, 255]),
            "tx2" | "dk2" => (SchemeColor::Dark2, [0x44, 0x54, 0x6A]),
            "bg2" | "lt2" => (SchemeColor::Light2, [0xE7, 0xE6, 0xE6]),
            "hlink" => (SchemeColor::Hyperlink, [0x05, 0x63, 0xC1]),
            "folHlink" => (SchemeColor::FollowedHyperlink, [0x95, 0x4F, 0x72]),
            _ => {
                let n: usize = name.strip_prefix("accent")?.parse().ok()?;
                return self.accents.get(n.checked_sub(1)?).copied();
            }
        };
        Some(
            self.theme
                .and_then(|t| t.colors.get(slot))
                .unwrap_or(fallback),
        )
    }

    /// The colour of an element holding one colour choice (`a:solidFill`,
    /// `a:gs`, `a:fgClr`), its modifiers applied.
    fn color(&self, holder: &Node) -> Option<[u8; 4]> {
        holder.kids.iter().find_map(|c| {
            let rgb = match c.name.as_str() {
                "srgbClr" => rgb_hex(c.attr("val")?)?,
                "sysClr" => c
                    .attr("lastClr")
                    .and_then(rgb_hex)
                    .unwrap_or(match c.attr("val") {
                        Some("window") => [255, 255, 255],
                        _ => [0, 0, 0],
                    }),
                "schemeClr" => self.scheme(c.attr("val")?)?,
                "prstClr" => preset_color(c.attr("val")?)?,
                "scrgbClr" => {
                    let ch = |k: &str| Some(srgb_from_linear(percent(c.attr(k)?)?));
                    [ch("r")?, ch("g")?, ch("b")?]
                }
                "hslClr" => {
                    let h = finite(c.attr("hue")?)? / 21_600_000.0;
                    from_hsl([h, percent(c.attr("sat")?)?, percent(c.attr("lum")?)?])
                }
                _ => return None,
            };
            Some(modified(rgb, c))
        })
    }

    /// The paint a shape / line element names.
    fn paint(&self, holder: &Node) -> ChartPaint {
        for k in &holder.kids {
            let color = match k.name.as_str() {
                "noFill" => return ChartPaint::None,
                "solidFill" => self.color(k),
                /* A gradient / pattern paints in its first colour. */
                "gradFill" => k.at(&["gsLst", "gs"]).and_then(|g| self.color(g)),
                "pattFill" => k.child("fgClr").and_then(|c| self.color(c)),
                _ => continue,
            };
            return color.map_or(ChartPaint::Auto, ChartPaint::Solid);
        }
        ChartPaint::Auto
    }

    fn line(&self, sp_pr: Option<&Node>) -> ChartLine {
        let Some(ln) = sp_pr.and_then(|s| s.child("ln")) else {
            return ChartLine::default();
        };
        ChartLine {
            paint: self.paint(ln),
            width_pt: ln
                .attr("w")
                .and_then(finite)
                .map(|w| (w / 12_700.0).clamp(0.0, 1_584.0) as f32),
            dash: ln.val("prstDash").and_then(|d| match d {
                "dot" | "sysDot" => Some((1.0, 1.0)),
                "dash" => Some((4.0, 3.0)),
                "sysDash" => Some((3.0, 1.0)),
                "lgDash" | "lgDashDot" | "lgDashDotDot" => Some((8.0, 3.0)),
                "dashDot" | "sysDashDot" | "sysDashDotDot" => Some((4.0, 2.0)),
                _ => None,
            }),
        }
    }

    /// The `c:spPr` of `holder`.
    fn shape(&self, holder: &Node) -> ChartShape {
        let sp = holder.child("spPr");
        ChartShape {
            fill: sp.map_or(ChartPaint::Auto, |s| self.paint(s)),
            line: self.line(sp),
        }
    }

    /// A `typeface` value: a theme reference (`+mn-lt`) or a name.
    fn typeface(&self, name: &str) -> Option<String> {
        let fonts = self.theme.map(|t| &t.fonts);
        let named = match name {
            "+mn-lt" => fonts.map(|f| f.minor.latin.clone()),
            "+mj-lt" => fonts.map(|f| f.major.latin.clone()),
            "+mn-cs" => fonts.map(|f| complex_face(&f.minor)),
            "+mj-cs" => fonts.map(|f| complex_face(&f.major)),
            n if n.starts_with('+') => None,
            n => Some(n.to_string()),
        };
        named.filter(|n| !n.trim().is_empty())
    }

    /// `a:rPr` / `a:defRPr`.
    fn font(&self, r: &Node) -> ChartFont {
        let on = |k: &str| r.attr(k).map(|v| !matches!(v, "0" | "false" | "off"));
        ChartFont {
            latin: r
                .child("latin")
                .and_then(|l| self.typeface(l.attr("typeface")?)),
            complex: r
                .child("cs")
                .and_then(|l| self.typeface(l.attr("typeface")?)),
            size_pt: r.attr("sz").and_then(finite).map(|s| {
                (s / 100.0).clamp(
                    f64::from(engine::MIN_FONT_SIZE_PT),
                    f64::from(engine::MAX_FONT_SIZE_PT),
                ) as f32
            }),
            bold: on("b"),
            italic: on("i"),
            color: r.child("solidFill").and_then(|f| self.color(f)),
        }
    }

    /// The formatting a `c:txPr` gives.
    fn text_props(&self, holder: &Node) -> ChartFont {
        holder
            .at(&["txPr", "p", "pPr", "defRPr"])
            .map(|r| self.font(r))
            .unwrap_or_default()
    }

    /// `c:title`.
    fn title(&self, t: &Node) -> ChartText {
        let mut font = self.text_props(t);
        let mut text = String::new();
        if let Some(rich) = t.child("tx").and_then(|x| x.child("rich")) {
            for (i, p) in rich.children("p").enumerate() {
                if i > 0 {
                    text.push('\u{2028}');
                }
                if i == 0
                    && let Some(d) = p.at(&["pPr", "defRPr"])
                {
                    font = self.font(d).over(&font);
                }
                let mut first = i == 0;
                for r in &p.kids {
                    match r.name.as_str() {
                        "r" | "fld" => {
                            if first && let Some(rp) = r.child("rPr") {
                                font = self.font(rp).over(&font);
                            }
                            first = false;
                            text.push_str(r.child("t").map_or("", |t| t.text.as_str()));
                        }
                        "br" => text.push('\u{2028}'),
                        _ => {}
                    }
                }
            }
        } else if let Some(tx) = t.child("tx") {
            text = text_source(tx);
        }
        ChartText {
            text: clean(&text),
            font,
            overlay: t.flag("overlay", false),
            place: place(t),
        }
    }

    fn axis(&self, a: &Node) -> ChartAxis {
        let scaling = a.child("scaling");
        ChartAxis {
            deleted: a.flag("delete", false),
            min: scaling.and_then(|s| s.number("min")),
            max: scaling.and_then(|s| s.number("max")),
            major_unit: a.number("majorUnit").filter(|u| *u > 0.0),
            reversed: scaling.is_some_and(|s| s.val("orientation") == Some("maxMin")),
            gridlines: a
                .child("majorGridlines")
                .map(|g| self.line(g.child("spPr"))),
            title: a.child("title").map(|t| self.title(t)),
            format: own_format(a),
            ticks: match a.val("majorTickMark") {
                Some("none") => TickMark::None,
                Some("in") => TickMark::In,
                Some("out") => TickMark::Out,
                /* The schema's default for the element and its value. */
                _ => TickMark::Cross,
            },
            labels: match a.val("tickLblPos") {
                Some("none") => TickLabels::None,
                Some("low") => TickLabels::Low,
                Some("high") => TickLabels::High,
                _ => TickLabels::NextToAxis,
            },
            line: self.line(a.child("spPr")),
            font: self.text_props(a),
            label_turn: a
                .at(&["txPr", "bodyPr"])
                .and_then(|b| b.attr("rot"))
                .and_then(|r| r.trim().parse::<f32>().ok())
                .map(|r| r / 60_000.0)
                /* Word writes -1000 degrees for "automatic". */
                .filter(|r| r.abs() <= 90.0),
            label_skip: a.index("tickLblSkip").filter(|n| *n > 0),
            on_ticks: false,
            crosses: match (a.number("crossesAt"), a.val("crosses")) {
                (Some(v), _) => AxisCrossing::At(v),
                (None, Some("min")) => AxisCrossing::Min,
                (None, Some("max")) => AxisCrossing::Max,
                _ => AxisCrossing::Zero,
            },
        }
    }

    fn marker(&self, m: &Node) -> ChartMarker {
        ChartMarker {
            symbol: match m.val("symbol") {
                Some("none") => MarkerSymbol::None,
                Some("circle") => MarkerSymbol::Circle,
                Some("square") => MarkerSymbol::Square,
                Some("diamond") => MarkerSymbol::Diamond,
                Some("triangle") => MarkerSymbol::Triangle,
                Some("x") => MarkerSymbol::X,
                Some("plus") => MarkerSymbol::Plus,
                Some("star") => MarkerSymbol::Star,
                Some("dash") => MarkerSymbol::Dash,
                Some("dot") => MarkerSymbol::Dot,
                _ => MarkerSymbol::Auto,
            },
            size_pt: m.number("size").map(|s| s.clamp(2.0, 72.0) as f32),
            shape: self.shape(m),
        }
    }

    /// `c:dLbls`; the `show*` flags read as OFF when the file leaves them
    /// out, as Word reads them.
    fn labels(&self, l: &Node) -> ChartLabels {
        let own = self.up_to(MAX_CHART_POINTS, l.children("dLbl"));
        let mut points: Vec<PointLabel> = own.filter_map(|p| self.point_label(p)).collect();
        engine::sort::by_key(&mut points, |p| p.at);
        ChartLabels {
            parts: label_parts(l),
            points,
            leaders: l
                .flag("showLeaderLines", false)
                .then(|| self.line(l.at(&["leaderLines", "spPr"]))),
            position: label_position(l).unwrap_or_default(),
            separator: l.child("separator").map(|s| bounded(&s.text)),
            format: own_format(l),
            font: self.text_props(l),
        }
    }

    /// `c:dLbl`.
    fn point_label(&self, p: &Node) -> Option<PointLabel> {
        let mut own = PointLabel {
            at: p.index("idx")?,
            parts: label_parts(p),
            position: label_position(p),
            format: own_format(p),
            font: self.text_props(p),
            offset: place(p).map(|at| {
                let by = |o: Option<ChartOffset>| match o {
                    Some(ChartOffset::Edge(v) | ChartOffset::Moved(v)) => v,
                    None => 0.0,
                };
                (by(at.x), by(at.y))
            }),
            ..PointLabel::default()
        };
        if p.flag("delete", false) {
            return Some(own);
        }
        let rich = p.at(&["tx", "rich"]);
        let paragraphs = rich.into_iter().flat_map(|r| r.children("p"));
        for (i, par) in paragraphs.enumerate() {
            if i > 0 {
                own.text.push(LabelPiece::Text("\u{2028}".into()));
            }
            for r in &par.kids {
                let said = r.child("t").map_or("", |t| t.text.as_str());
                let piece = match (r.name.as_str(), r.attr("type")) {
                    ("fld", Some("CELLRANGE")) => LabelPiece::Cell,
                    ("fld", Some("SERIESNAME")) => LabelPiece::Series,
                    ("fld", Some("CATEGORYNAME")) => LabelPiece::Category,
                    ("fld", Some("VALUE" | "YVALUE")) => LabelPiece::Value,
                    ("fld", Some("XVALUE")) => LabelPiece::X,
                    ("fld", Some("PERCENTAGE")) => LabelPiece::Percent,
                    ("r" | "fld", _) => LabelPiece::Text(bounded(said)),
                    ("br", _) => LabelPiece::Text("\u{2028}".into()),
                    _ => continue,
                };
                if own.text.is_empty()
                    && let Some(rp) = r.child("rPr")
                {
                    own.font = self.font(rp).over(&own.font);
                }
                own.text.push(piece);
                if own.text.len() >= 64 {
                    return Some(own);
                }
            }
        }
        Some(own)
    }

    /// `c:trendline`.
    fn trendline(&self, t: &Node) -> Option<Trendline> {
        let label = t.child("trendlineLbl");
        let far = |name: &str| t.number(name).map_or(0.0, |v| v.clamp(0.0, 1e9));
        Some(Trendline {
            name: t.child("name").map(|n| clean(&n.text)).unwrap_or_default(),
            kind: match t.val("trendlineType") {
                Some("linear") => TrendKind::Linear,
                Some("exp") => TrendKind::Exponential,
                Some("log") => TrendKind::Logarithmic,
                Some("power") => TrendKind::Power,
                Some("poly") => {
                    TrendKind::Polynomial(t.index("order").unwrap_or(2).clamp(2, 6) as u8)
                }
                Some("movingAvg") => {
                    TrendKind::MovingAverage(t.index("period").unwrap_or(2).clamp(2, 255) as u16)
                }
                _ => return None,
            },
            forward: far("forward"),
            backward: far("backward"),
            intercept: t.number("intercept"),
            line: self.line(t.child("spPr")),
            shows_equation: t.flag("dispEq", false),
            shows_r_squared: t.flag("dispRSqr", false),
            format: label.and_then(own_format),
            font: label.map(|l| self.text_props(l)).unwrap_or_default(),
            place: label.and_then(place),
        })
    }

    /// `c:dTable`.
    fn data_table(&self, t: &Node) -> DataTable {
        DataTable {
            rows: t.flag("showHorzBorder", false),
            columns: t.flag("showVertBorder", false),
            outline: t.flag("showOutline", false),
            keys: t.flag("showKeys", false),
            line: self.line(t.child("spPr")),
            font: self.text_props(t),
        }
    }

    fn series(&self, s: &Node, position: usize, group: &ChartLabels) -> ChartSeries {
        let val = ["val", "yVal"]
            .iter()
            .find_map(|n| s.child(n))
            .and_then(data_source);
        let (values, format) = match val {
            Some(cache) => (
                self.numbers(cache),
                cache
                    .child("formatCode")
                    .map_or(String::new(), |f| f.text.clone()),
            ),
            None => Default::default(),
        };
        ChartSeries {
            idx: s.index("idx").unwrap_or(position as u32),
            name: s
                .child("tx")
                .map(|t| clean(&text_source(t)))
                .unwrap_or_default(),
            categories: (s.child("cat"))
                .map(|cat| self.categories(cat))
                .unwrap_or_default(),
            values,
            xs: s
                .child("xVal")
                .and_then(data_source)
                .map(|cache| self.numbers(cache))
                .filter(|xs| xs.iter().any(Option::is_some))
                .unwrap_or_default(),
            labels: s
                .child("dLbls")
                .map_or_else(|| group.clone(), |l| self.labels(l)),
            cells: s
                .extension("datalabelsRange")
                .and_then(|r| r.child("dlblRangeCache"))
                .map(|c| self.texts(c, None))
                .unwrap_or_default(),
            format,
            shape: self.shape(s),
            points: self
                .up_to(MAX_CHART_POINTS, s.children("dPt"))
                .filter_map(|p| Some((p.index("idx")?, self.shape(p))))
                .collect(),
            marker: s
                .child("marker")
                .map(|m| self.marker(m))
                .unwrap_or_default(),
            /* Word draws a line whose series does not say so smoothed (the
            element's schema default; the reference rendering agrees). */
            smooth: s.flag("smooth", true),
            trendlines: self
                .up_to(MAX_TRENDLINES, s.children("trendline"))
                .filter_map(|t| self.trendline(t))
                .collect(),
            exploded: explosion(s).unwrap_or(0.0),
            exploded_points: s
                .children("dPt")
                .take(MAX_CHART_POINTS)
                .filter_map(|p| Some((p.index("idx")?, explosion(p)?)))
                .collect(),
        }
    }
}

/// `c:explosion`, in percent of the radius.
fn explosion(holder: &Node) -> Option<f32> {
    Some(holder.number("explosion")?.clamp(0.0, 400.0) as f32)
}

/// What a `c:dLbls` / `c:dLbl` shows.
fn label_parts(n: &Node) -> LabelParts {
    if n.flag("delete", false) {
        return LabelParts::default();
    }
    let cells = n.extension("showDataLabelsRange");
    LabelParts {
        cell: cells.is_some_and(|c| !matches!(c.attr("val"), Some("0" | "false"))),
        series: n.flag("showSerName", false),
        category: n.flag("showCatName", false),
        value: n.flag("showVal", false),
        percent: n.flag("showPercent", false),
    }
}

/// `c:dLblPos`.
fn label_position(n: &Node) -> Option<LabelPosition> {
    Some(match n.val("dLblPos")? {
        "ctr" => LabelPosition::Centre,
        "inEnd" => LabelPosition::InsideEnd,
        "inBase" => LabelPosition::InsideBase,
        "outEnd" => LabelPosition::OutsideEnd,
        "t" => LabelPosition::Above,
        "b" => LabelPosition::Below,
        "l" => LabelPosition::Left,
        "r" => LabelPosition::Right,
        _ => return None,
    })
}

/// `c:layout/c:manualLayout`; `None` when it says nothing.
fn place(holder: &Node) -> Option<ChartPlace> {
    let m = holder.at(&["layout", "manualLayout"])?;
    let share = |name: &str| Some(m.number(name)?.clamp(-2.0, 2.0) as f32);
    let offset = |name: &str, mode: &str| {
        let v = share(name)?;
        Some(match m.val(mode) {
            Some("edge") => ChartOffset::Edge(v),
            _ => ChartOffset::Moved(v),
        })
    };
    let (x, y) = (offset("x", "xMode"), offset("y", "yMode"));
    /* A size, or the right / lower edge. */
    let size = |name: &str, mode: &str, from: Option<ChartOffset>| {
        let v = share(name)?;
        let v = match (m.val(mode), from) {
            (Some("edge"), Some(ChartOffset::Edge(at))) => v - at,
            _ => v,
        };
        (v > 0.0).then_some(v)
    };
    let found = ChartPlace {
        x,
        y,
        w: size("w", "wMode", x),
        h: size("h", "hMode", y),
        inner: m.val("layoutTarget") == Some("inner"),
    };
    let says = x.is_some() || y.is_some() || found.w.is_some() || found.h.is_some();
    says.then_some(found)
}

/// `c:numFmt` when the file formats the numbers itself.
fn own_format(holder: &Node) -> Option<String> {
    let n = holder.child("numFmt")?;
    let linked = matches!(n.attr("sourceLinked"), Some("1" | "true"));
    (!linked).then(|| bounded(n.attr("formatCode").unwrap_or("")))
}

/// The face a font collection gives complex-script text: its own, else the
/// Arabic one of its script list.
fn complex_face(f: &engine::ThemeFonts) -> String {
    if f.cs.is_empty() {
        f.by_script.get("Arab").cloned().unwrap_or_default()
    } else {
        f.cs.clone()
    }
}

/// Text a chart shows: controls (but the line separator) dropped.
fn clean(s: &str) -> String {
    let kept: String = s
        .chars()
        .map(|c| {
            if matches!(c, '\n' | '\t' | '\r') {
                ' '
            } else {
                c
            }
        })
        .filter(|c| !c.is_control())
        .collect();
    bounded(kept.trim())
}

/// The cache of a data reference (`c:strRef` / `c:numRef` / a literal).
fn data_source(holder: &Node) -> Option<&Node> {
    ["numRef", "strRef"]
        .iter()
        .find_map(|r| {
            let r = holder.child(r)?;
            r.child("numCache").or_else(|| r.child("strCache"))
        })
        .or_else(|| holder.child("numLit"))
        .or_else(|| holder.child("strLit"))
}

/// A `c:tx`: a cached cell, or the text itself.
fn text_source(tx: &Node) -> String {
    match data_source(tx) {
        Some(cache) => cache
            .children("pt")
            .filter_map(|p| p.child("v"))
            .map(|v| v.text.as_str())
            .collect::<Vec<_>>()
            .join(" "),
        None => tx.child("v").map_or(String::new(), |v| v.text.clone()),
    }
}

impl Env<'_> {
    /// `c:pt` children as an index → text list, bounded.
    fn points<'n>(&self, cache: &'n Node) -> Vec<Option<&'n str>> {
        let declared = cache.index("ptCount").unwrap_or(0) as usize;
        let mut out: Vec<Option<&str>> = vec![None; declared.min(MAX_CHART_POINTS)];
        for p in cache.children("pt") {
            let Some(i) = p.attr("idx").and_then(|i| i.trim().parse::<usize>().ok()) else {
                continue;
            };
            if i >= MAX_CHART_POINTS {
                self.cut_short.set(true);
                continue;
            }
            if i >= out.len() {
                out.resize(i + 1, None);
            }
            out[i] = p.child("v").map(|v| v.text.as_str());
        }
        out
    }

    fn numbers(&self, cache: &Node) -> Vec<Option<f64>> {
        let points = self.points(cache).into_iter();
        points.map(|p| p.and_then(finite)).collect()
    }

    /// `c:cat`: the texts of the innermost level.
    fn categories(&self, cat: &Node) -> Vec<String> {
        if let Some(ml) = cat.at(&["multiLvlStrRef", "multiLvlStrCache"]) {
            return (ml.child("lvl"))
                .map(|l| self.texts(l, None))
                .unwrap_or_default();
        }
        let Some(cache) = data_source(cat) else {
            return Vec::new();
        };
        self.texts(cache, cache.child("formatCode").map(|f| f.text.as_str()))
    }

    fn texts(&self, cache: &Node, format: Option<&str>) -> Vec<String> {
        self.points(cache)
            .into_iter()
            .map(|p| match (p, format) {
                (None, _) => String::new(),
                (Some(t), Some(f)) => match finite(t) {
                    Some(v) => format_number(f, v),
                    None => clean(t),
                },
                (Some(t), None) => clean(t),
            })
            .collect()
    }
}

/// Issue #947 — every series of a part, in the order of the file; `None` for
/// a chart whose points are more than one number per category, or of a kind
/// this reader does not draw.
pub(crate) fn file_series(xml: &[u8]) -> Option<Vec<ChartSeries>> {
    let root = tree(xml)?;
    let area = root.at(&["chart", "plotArea"])?;
    let (env, labels) = (Env::new(None), ChartLabels::default());
    let mut out = Vec::new();
    for g in area.kids.iter().filter(|k| k.child("ser").is_some()) {
        let kind = g.name.strip_suffix("Chart")?;
        let kind = kind.strip_suffix("3D").unwrap_or(kind);
        if !matches!(kind, "bar" | "line" | "area" | "pie" | "doughnut") {
            return None;
        }
        for s in g.children("ser") {
            out.push(env.series(s, out.len(), &labels));
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The chart of one part. Never fails (see the module docs).
pub fn parse_chart_xml(xml: &[u8], theme: Option<&DocumentTheme>) -> ChartSpec {
    let env = Env::new(theme);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    xml.hash(&mut h);
    theme.hash(&mut h);
    let body = theme.map(|t| &t.fonts.minor);
    let mut spec = ChartSpec {
        key: h.finish(),
        accents: env.accents,
        font: ChartFont {
            latin: Some(
                body.map(|f| f.latin.clone())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| "Calibri".into()),
            ),
            complex: body.map(complex_face).filter(|n| !n.is_empty()),
            size_pt: Some(10.0),
            bold: Some(false),
            italic: Some(false),
            color: env.scheme("tx1").map(|[r, g, b]| [r, g, b, 255]),
        },
        rounded: true,
        ..ChartSpec::default()
    };
    let Some(root) = tree(xml) else {
        return spec;
    };
    let Some(chart) = root.child("chart") else {
        return spec;
    };
    spec.font = env.text_props(&root).over(&spec.font);
    spec.rounded = root.flag("roundedCorners", true);
    spec.frame = env.shape(&root);
    spec.title = chart.child("title").map(|t| env.title(t));
    spec.auto_title_deleted = chart.flag("autoTitleDeleted", false);
    spec.blanks = match chart.val("dispBlanksAs") {
        Some("zero") => BlanksAs::Zero,
        Some("span") => BlanksAs::Span,
        _ => BlanksAs::Gap,
    };
    spec.legend = chart.child("legend").map(|l| ChartLegend {
        position: match l.val("legendPos") {
            Some("b") => LegendPosition::Bottom,
            Some("t") => LegendPosition::Top,
            Some("l") => LegendPosition::Left,
            Some("tr") => LegendPosition::TopRight,
            _ => LegendPosition::Right,
        },
        overlay: l.flag("overlay", false),
        font: env.text_props(l),
        hidden: l
            .children("legendEntry")
            .filter(|e| e.flag("delete", false))
            .filter_map(|e| e.index("idx"))
            .collect(),
        place: place(l),
    });
    let Some(area) = chart.child("plotArea") else {
        return spec;
    };
    spec.plot_area = env.shape(area);
    spec.plot_place = place(area);
    spec.data_table = area.child("dTable").map(|t| env.data_table(t));
    read_plots(&env, area, &mut spec);
    spec.cut_short = spec.is_drawn() && env.cut_short.get();
    spec
}

/// The axis `id` names in the plot area.
fn axis_named<'a>(area: &'a Node, id: Option<&&str>) -> Option<&'a Node> {
    let id = id?;
    let is_axis = |k: &&Node| matches!(k.name.as_str(), "catAx" | "dateAx" | "valAx");
    let mut axes = area.kids.iter().filter(is_axis);
    axes.find(|a| a.val("axId") == Some(*id))
}

/// The pair of axes the groups naming `ids` are drawn over. `points`: a
/// scatter chart's, whose first id is its x axis. Ids that lead nowhere mean
/// the axes in the order of the file, for the `first` pair alone.
fn axis_pair(env: &Env, area: &Node, ids: &[&str], points: bool, first: bool) -> AxisPair {
    let (cat, val) = if points {
        let all: Vec<&Node> = area.children("valAx").collect();
        let x = axis_named(area, ids.first()).or_else(|| all.first().copied().filter(|_| first));
        let other = |a: &&Node| !x.is_some_and(|x| std::ptr::eq(x, *a));
        let y = axis_named(area, ids.get(1)).filter(other);
        (
            x,
            y.or_else(|| all.into_iter().find(other).filter(|_| first)),
        )
    } else {
        let of = |names: &[&str]| {
            let named = |a: &&Node| names.contains(&a.name.as_str());
            let mut said = ids.iter().filter_map(|id| axis_named(area, Some(id)));
            said.find(named)
                .or_else(|| area.kids.iter().find(named).filter(|_| first))
        };
        (of(&["catAx", "dateAx"]), of(&["valAx"]))
    };
    let read = |a: Option<&Node>| match a {
        Some(a) => env.axis(a),
        None => ChartAxis {
            deleted: !first,
            ..ChartAxis::default()
        },
    };
    let mut pair = AxisPair {
        category: read(cat),
        value: read(val),
    };
    pair.category.on_ticks = points || val.is_some_and(|a| a.val("crossBetween") == Some("midCat"));
    pair
}

fn read_plots(env: &Env, area: &Node, spec: &mut ChartSpec) {
    /* The ids of the axes the groups are drawn over, the first group's
    first. */
    let mut pairs: Vec<Vec<&str>> = Vec::new();
    let mut plots: Vec<ChartPlot> = Vec::new();
    let mut kept = 0usize;
    for p in &area.kids {
        let kind = match p.name.as_str() {
            "barChart" | "bar3DChart" => PlotKind::Bar {
                horizontal: p.val("barDir") == Some("bar"),
                gap: p.number("gapWidth").unwrap_or(150.0).clamp(0.0, 500.0),
                overlap: p.number("overlap").unwrap_or(0.0).clamp(-100.0, 100.0),
            },
            "lineChart" | "line3DChart" => PlotKind::Line,
            "areaChart" | "area3DChart" => PlotKind::Area,
            "pieChart" | "pie3DChart" => PlotKind::Pie {
                first_slice: p.number("firstSliceAng").unwrap_or(0.0).rem_euclid(360.0),
            },
            "doughnutChart" => PlotKind::Doughnut {
                first_slice: p.number("firstSliceAng").unwrap_or(0.0).rem_euclid(360.0),
                hole: p.number("holeSize").unwrap_or(10.0).clamp(1.0, 90.0),
            },
            "scatterChart" => PlotKind::Scatter {
                lines: !matches!(p.val("scatterStyle"), Some("marker" | "none")),
            },
            other => match unread_kind(other, p) {
                Some(label) => {
                    spec.unread_kind = label.into();
                    return;
                }
                None => continue,
            },
        };
        let mut nodes: Vec<&Node> = p.children("ser").collect();
        engine::sort::by_key(&mut nodes, |s| s.index("order").unwrap_or(u32::MAX));
        let mut labels = p.child("dLbls").map(|l| env.labels(l)).unwrap_or_default();
        let copies = nodes.len().clamp(1, MAX_CHART_SERIES);
        let most = MAX_GROUP_LABELS / copies;
        let mut cut_short = labels.points.len() > most;
        labels.points.truncate(most);
        let mut series: Vec<ChartSeries> = Vec::new();
        for (i, s) in nodes.into_iter().enumerate() {
            if kept >= MAX_CHART_SERIES {
                cut_short = true;
                break;
            }
            kept += 1;
            series.push(env.series(s, i, &labels));
        }
        env.cut_short.set(env.cut_short.get() || cut_short);
        if !p.flag("marker", false) && matches!(kind, PlotKind::Line) {
            /* The plot shows no markers but the ones a series asks for. */
            for s in &mut series {
                if s.marker.symbol == MarkerSymbol::Auto {
                    s.marker.symbol = MarkerSymbol::None;
                }
            }
        }
        let ids: Vec<&str> = p.children("axId").filter_map(|a| a.attr("val")).collect();
        let same =
            |known: &Vec<&str>| known.len() == ids.len() && ids.iter().all(|i| known.contains(i));
        let pair = pairs.iter().position(same).unwrap_or(pairs.len());
        if pair == pairs.len() {
            pairs.push(ids);
        }
        if pair > 1 {
            spec.unread_kind = "Combination chart".into();
            return;
        }
        plots.push(ChartPlot {
            kind,
            grouping: match p.val("grouping") {
                Some("stacked") => ChartGrouping::Stacked,
                Some("percentStacked") => ChartGrouping::Percent,
                _ => ChartGrouping::Standard,
            },
            vary_colors: p.flag("varyColors", kind.is_round()),
            series,
            second: pair == 1,
        });
    }
    let scatter = |p: &ChartPlot| matches!(p.kind, PlotKind::Scatter { .. });
    let lying = |p: &ChartPlot| {
        matches!(
            p.kind,
            PlotKind::Bar {
                horizontal: true,
                ..
            }
        )
    };
    let mixed =
        |kind: &dyn Fn(&ChartPlot) -> bool| plots.iter().any(kind) && !plots.iter().all(kind);
    /* Points at x values and categories on one axis; bars that lie beside
    columns that stand; a pie among them: groups that share no plane. */
    let astray = [false, true].into_iter().any(|second| {
        let mut own = plots.iter().filter(|p| p.second == second);
        let first = own.next().map(scatter);
        own.any(|p| Some(scatter(p)) != first)
    });
    if astray || mixed(&lying) || mixed(&|p: &ChartPlot| p.kind.is_round()) {
        spec.unread_kind = "Combination chart".into();
        return;
    }
    /* A colour per point is for the only series of a chart. */
    if plots.iter().map(|p| p.series.len()).sum::<usize>() > 1 {
        for p in plots.iter_mut().filter(|p| !p.kind.is_round()) {
            p.vary_colors = false;
        }
    }
    let points = |second: bool| plots.iter().any(|p| p.second == second && scatter(p));
    if let Some(ids) = pairs.first() {
        let pair = axis_pair(env, area, ids, points(false), true);
        (spec.category_axis, spec.value_axis) = (pair.category, pair.value);
    }
    if let Some(ids) = pairs.get(1) {
        let mut pair = axis_pair(env, area, ids, points(true), false);
        /* Drawn once, with the first pair. */
        let shared = |id: &&str| {
            pairs[0].contains(id)
                && axis_named(area, Some(id)).is_some_and(|a| a.name != "valAx" || points(true))
        };
        pair.category.deleted |= ids.iter().any(shared);
        spec.second_axes = Some(Box::new(pair));
    }
    /* What lies over what, whatever the order in the file. */
    engine::sort::by_key(&mut plots, |p| (p.second, p.kind.layer()));
    spec.plots = plots;
}

/// The name of a chart kind this reader does not draw; `None` for anything
/// that is no series group (axes, layout, formatting).
fn unread_kind(element: &str, p: &Node) -> Option<&'static str> {
    Some(match element {
        "bubbleChart" => "Bubble chart",
        "radarChart" => "Radar chart",
        "stockChart" => "Stock chart",
        "surfaceChart" | "surface3DChart" => "Surface chart",
        "ofPieChart" => "Pie chart",
        /* `cx:plotAreaRegion/cx:series layoutId` (Office 2016 charts). */
        "plotAreaRegion" => match p.child("series").and_then(|s| s.attr("layoutId")) {
            Some("waterfall") => "Waterfall chart",
            Some("treemap") => "Treemap chart",
            Some("sunburst") => "Sunburst chart",
            Some("funnel") => "Funnel chart",
            Some("boxWhisker") => "Box and whisker chart",
            Some("clusteredColumn") => "Histogram chart",
            Some("regionMap") => "Map chart",
            _ => "Chart",
        },
        _ => return None,
    })
}

/// The charts of `parts`, read from a package's entries.
pub fn read_chart_table<'a>(
    parts: &BTreeSet<String>,
    entry: impl Fn(&str) -> Option<&'a [u8]>,
    theme: Option<&DocumentTheme>,
) -> Option<Arc<ChartTable>> {
    let table: ChartTable = parts
        .iter()
        .take(MAX_CHARTS)
        .filter_map(|p| Some((p.clone(), Arc::new(parse_chart_xml(entry(p)?, theme)))))
        .collect();
    (!table.is_empty()).then(|| Arc::new(table))
}

/// The relationship id of the chart a run-level object shows
/// (`<a:graphicData uri="…/chart"><c:chart r:id>`, `<cx:chart r:id>`).
pub(crate) fn chart_reference(object: &[u8]) -> Option<String> {
    let names_chart = |w: &[u8]| w.eq_ignore_ascii_case(b":chart") || w == b"<chart";
    if !object.windows(6).any(names_chart) {
        return None;
    }
    let mut reader = Reader::from_reader(object);
    let mut buf = Vec::new();
    let mut in_data = 0usize;
    loop {
        match reader.read_event_into(&mut buf).ok()? {
            Event::Start(e) | Event::Empty(e)
                if in_data > 0 && local(e.name().as_ref()) == b"chart" =>
            {
                return e.attributes().flatten().find_map(|a| {
                    let id = local(a.key.as_ref()) == b"id" && a.key.as_ref().contains(&b':');
                    id.then(|| a.unescape_value().ok().map(|v| v.into_owned()))?
                });
            }
            Event::Start(e) if local(e.name().as_ref()) == b"graphicData" => {
                in_data = 1;
            }
            Event::End(e) if local(e.name().as_ref()) == b"graphicData" => in_data = 0,
            Event::Eof => return None,
            _ => {}
        }
        buf.clear();
    }
}

/// Make every chart object of `blocks` (one part's; tables and text boxes
/// included) name its chart part: `resolve` turns the part-local
/// relationship id into an entry name. An object whose relationship leads
/// nowhere still becomes a chart — one no part describes.
pub(crate) fn stamp_chart_parts(blocks: &mut [Block], resolve: &dyn Fn(&str) -> Option<String>) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => {
                for io in &mut p.inline_objects {
                    match &mut io.kind {
                        InlineKind::Image {
                            rel_id, media_key, ..
                        } if rel_id.is_empty() => {
                            if let Some(rid) = io.source_xml.as_deref().and_then(chart_reference) {
                                let part = resolve(&rid);
                                *media_key = Some(part.unwrap_or_else(|| format!("chart:{rid}")));
                            }
                        }
                        InlineKind::TextBox { story, .. } => {
                            stamp_chart_parts(&mut story.body, resolve);
                        }
                        _ => {}
                    }
                }
            }
            Block::Table(t) => {
                for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    stamp_chart_parts(&mut cell.blocks, resolve);
                }
            }
        }
    }
}

/// [`stamp_chart_parts`] for the blocks of `source_part`, whose rels are
/// `rels`.
pub(crate) fn stamp_part_charts(
    blocks: &mut [Block],
    entries: &[(String, Vec<u8>)],
    source_part: &str,
    rels: &HashMap<String, String>,
) {
    stamp_chart_parts(blocks, &|rid| {
        let target = rels.get(rid)?;
        Some(crate::opc::archive::resolve_in_package(
            entries,
            source_part,
            target,
        ))
    });
}

/* ------------------------------ colours ------------------------------ */

fn rgb_hex(v: &str) -> Option<[u8; 3]> {
    let v = v.trim();
    if v.len() != 6 || !v.is_ascii() {
        return None;
    }
    let d = |i: usize| u8::from_str_radix(&v[i..i + 2], 16).ok();
    Some([d(0)?, d(2)?, d(4)?])
}

/// `ST_Percentage`: 1000ths of a percent, or `"12.5%"`.
fn percent(v: &str) -> Option<f64> {
    let n = finite(v)?;
    Some(if v.trim().ends_with('%') {
        n / 100.0
    } else {
        n / 100_000.0
    })
}

fn preset_color(name: &str) -> Option<[u8; 3]> {
    Some(match name {
        "black" => [0, 0, 0],
        "white" => [255, 255, 255],
        "red" => [255, 0, 0],
        "green" => [0, 128, 0],
        "lime" => [0, 255, 0],
        "blue" => [0, 0, 255],
        "yellow" => [255, 255, 0],
        "cyan" | "aqua" => [0, 255, 255],
        "magenta" | "fuchsia" => [255, 0, 255],
        "gray" | "grey" => [128, 128, 128],
        "ltGray" | "lightGray" => [211, 211, 211],
        "dkGray" | "darkGray" => [169, 169, 169],
        "orange" => [255, 165, 0],
        "purple" => [128, 0, 128],
        "navy" => [0, 0, 128],
        "maroon" => [128, 0, 0],
        "olive" => [128, 128, 0],
        "teal" => [0, 128, 128],
        "silver" => [192, 192, 192],
        _ => return None,
    })
}

fn srgb_from_linear(v: f64) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

fn linear_from_srgb(c: u8) -> f64 {
    let v = f64::from(c) / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn to_hsl(c: [u8; 3]) -> [f64; 3] {
    let [r, g, b] = c.map(|v| f64::from(v) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((max + min) / 2.0, max - min);
    if d <= 0.0 {
        return [0.0, 0.0, l];
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-9);
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h / 6.0, s, l]
}

fn from_hsl([h, s, l]: [f64; 3]) -> [u8; 3] {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let a = s * l.min(1.0 - l);
    let channel = |n: f64| {
        let k = (n + h.rem_euclid(1.0) * 12.0).rem_euclid(12.0);
        let v = l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
        (v * 255.0).round() as u8
    };
    [channel(0.0), channel(8.0), channel(4.0)]
}

/// `rgb` through the modifiers of its colour element, in document order
/// (§20.1.2.3).
fn modified(rgb: [u8; 3], c: &Node) -> [u8; 4] {
    let mut rgb = rgb;
    let mut alpha = 1.0f64;
    for m in c.kids.iter().take(32) {
        let Some(v) = m.attr("val").and_then(percent) else {
            continue;
        };
        let hsl = |rgb: [u8; 3], f: &dyn Fn(&mut [f64; 3])| {
            let mut x = to_hsl(rgb);
            f(&mut x);
            from_hsl(x)
        };
        rgb = match m.name.as_str() {
            "lumMod" => hsl(rgb, &|x| x[2] *= v),
            "lumOff" => hsl(rgb, &|x| x[2] += v),
            "lum" => hsl(rgb, &|x| x[2] = v),
            "satMod" => hsl(rgb, &|x| x[1] *= v),
            "satOff" => hsl(rgb, &|x| x[1] += v),
            "sat" => hsl(rgb, &|x| x[1] = v),
            /* Towards black / white in linear light. */
            "shade" => rgb.map(|ch| srgb_from_linear(linear_from_srgb(ch) * v)),
            "tint" => rgb.map(|ch| srgb_from_linear(linear_from_srgb(ch) * v + 1.0 - v)),
            "alpha" => {
                alpha = v;
                rgb
            }
            "alphaMod" => {
                alpha *= v;
                rgb
            }
            _ => rgb,
        };
    }
    [
        rgb[0],
        rgb[1],
        rgb[2],
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

#[cfg(test)]
#[path = "chart_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "chart_axes_tests.rs"]
mod axes_tests;
#[cfg(test)]
#[path = "chart_cut_short_tests.rs"]
mod cut_short_tests;
#[cfg(test)]
#[path = "chart_looks_tests.rs"]
mod looks_tests;
