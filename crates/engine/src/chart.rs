//! Issue #859 — a chart of the document, read ONCE from its part
//! (`word/charts/chartN.xml`, ECMA-376 Part 1 §21.2) into a compact,
//! fully decided [`ChartSpec`]: colours and fonts are already resolved
//! through the document theme, category and series texts already formatted,
//! every list bounded.
//!
//! **Where it lives.** The inline object stays what the reader always built
//! for a drawing without a picture: [`InlineKind::Image`] with an EMPTY
//! `rel_id` and the source bytes in `InlineObject::source_xml`. What makes
//! it a chart is its `media_key`, which names the chart part
//! ([`InlineKind::chart_part`]); the specs sit in ONE table on the tree,
//! [`DocumentTree::charts`](crate::DocumentTree::charts), keyed by that part
//! name. The table is derived from the retained source package, so it is
//! never serialized: a restored snapshot rebuilds it from the package.
//!
//! **Round trip.** Nothing here is ever written: the chart part rides the
//! package byte for byte and the drawing is written from its own bytes. A
//! chart whose numbers are changed gets new bytes of its part, patched from
//! the old ones (`format_docx::chart_edit`), and is read again from them.

use crate::{Block, InlineKind};
use std::collections::HashMap;
use std::sync::Arc;

/// Series one chart keeps (Excel's own limit for a chart).
pub const MAX_CHART_SERIES: usize = 255;
/// Points one series keeps; the rest of a longer cache is not drawn.
pub const MAX_CHART_POINTS: usize = 4_096;
/// Characters of one text of a chart (a title, a category, a name).
pub const MAX_CHART_TEXT_CHARS: usize = 512;
/// Charts one document keeps; a later one paints as a labelled frame.
pub const MAX_CHARTS: usize = 2_048;

/// The accent colours a document without a theme draws its series in
/// (Office 2013+).
pub const DEFAULT_ACCENTS: [[u8; 3]; 6] = [
    [0x44, 0x72, 0xC4],
    [0xED, 0x7D, 0x31],
    [0xA5, 0xA5, 0xA5],
    [0xFF, 0xC0, 0x00],
    [0x5B, 0x9B, 0xD5],
    [0x70, 0xAD, 0x47],
];

/// The document's charts by part name (`word/charts/chart1.xml`).
pub type ChartTable = HashMap<String, Arc<ChartSpec>>;

/// How the series of a bar / line / area plot share the value axis
/// (`c:grouping`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChartGrouping {
    /// `clustered` (bars side by side) / `standard` (lines, areas).
    #[default]
    Standard,
    Stacked,
    /// Stacked, every category scaled to 100 %.
    Percent,
}

/// What one group of series is drawn as.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlotKind {
    /// `horizontal`: `c:barDir val="bar"`. Gap and overlap are percent of
    /// one bar's width.
    Bar {
        horizontal: bool,
        gap: f64,
        overlap: f64,
    },
    Line,
    /// Filled down to the axis, or to the series below it.
    Area,
    /// `first_slice`: degrees clockwise from 12 o'clock.
    Pie {
        first_slice: f64,
    },
    /// One ring per series, the first one innermost. `hole`: percent of the
    /// outer diameter.
    Doughnut {
        first_slice: f64,
        hole: f64,
    },
    /// Points at x / y values ([`ChartSeries::xs`]); `lines`: joined.
    Scatter {
        lines: bool,
    },
}

impl PlotKind {
    /// The kind in words, as Word names it ("Column chart").
    pub fn label(&self) -> &'static str {
        match self {
            PlotKind::Bar {
                horizontal: false, ..
            } => "Column chart",
            PlotKind::Bar { .. } => "Bar chart",
            PlotKind::Line => "Line chart",
            PlotKind::Area => "Area chart",
            PlotKind::Pie { .. } => "Pie chart",
            PlotKind::Doughnut { .. } => "Doughnut chart",
            PlotKind::Scatter { .. } => "Scatter chart",
        }
    }

    /// Does the chart show the parts of a whole (no axes)?
    /// What lies over what, and what a legend names first: areas, bars,
    /// lines, points.
    pub fn layer(&self) -> u8 {
        match self {
            PlotKind::Area => 0,
            PlotKind::Line => 2,
            PlotKind::Scatter { .. } => 3,
            _ => 1,
        }
    }

    pub fn is_round(&self) -> bool {
        matches!(self, PlotKind::Pie { .. } | PlotKind::Doughnut { .. })
    }
}

/// What a data label says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LabelParts {
    /// The cell a series' "Value From Cells" names for the point.
    pub cell: bool,
    pub series: bool,
    pub category: bool,
    pub value: bool,
    pub percent: bool,
}

impl LabelParts {
    pub fn is_empty(&self) -> bool {
        *self == LabelParts::default()
    }
}

/// `c:dLblPos`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LabelPosition {
    /// Where Word puts the labels of the chart's kind.
    #[default]
    Auto,
    Centre,
    InsideEnd,
    InsideBase,
    OutsideEnd,
    Above,
    Below,
    Left,
    Right,
}

/// One piece of a label an author has written: typed text, or something of
/// its point (`a:fld`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LabelPiece {
    Text(String),
    Cell,
    Series,
    Category,
    Value,
    /// The x value of a scatter point.
    X,
    Percent,
}

/// `c:dLbl`: the label of one point where it differs from the others'.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PointLabel {
    /// The point's index.
    pub at: u32,
    /// Empty (and no own `text`) = no label.
    pub parts: LabelParts,
    /// The author's own words, in place of the parts.
    pub text: Vec<LabelPiece>,
    pub position: Option<LabelPosition>,
    pub format: Option<String>,
    pub font: ChartFont,
    /// How far it was dragged, in shares of the chart's size.
    pub offset: Option<(f32, f32)>,
}

/// The data labels of a series (`c:dLbls`, its own or its group's).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartLabels {
    pub parts: LabelParts,
    /// Points labelled on their own, in the points' order.
    pub points: Vec<PointLabel>,
    /// `c:showLeaderLines`: a line to a pie's label that was dragged away.
    pub leaders: Option<ChartLine>,
    pub position: LabelPosition,
    pub separator: Option<String>,
    /// `c:numFmt` when it is not linked to the source.
    pub format: Option<String>,
    pub font: ChartFont,
}

impl ChartLabels {
    /// The label point `i` has of its own.
    pub fn own(&self, i: usize) -> Option<&PointLabel> {
        let found = self.points.binary_search_by(|p| (p.at as usize).cmp(&i));
        Some(&self.points[found.ok()?])
    }

    /// What the label of point `i` says.
    pub fn at(&self, i: usize) -> LabelParts {
        self.own(i).map_or(self.parts, |p| p.parts)
    }

    pub fn position_at(&self, i: usize) -> LabelPosition {
        let own = self.own(i).and_then(|p| p.position);
        own.unwrap_or(self.position)
    }

    /// How far the label of point `i` was dragged.
    pub fn offset_at(&self, i: usize) -> (f32, f32) {
        self.own(i).and_then(|p| p.offset).unwrap_or_default()
    }
}

/// One coordinate of a [`ChartPlace`], in shares of the chart's size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ChartOffset {
    /// From the chart's left / upper edge.
    Edge(f32),
    /// From where the element stands without it.
    Moved(f32),
}

impl ChartOffset {
    /// The coordinate, `auto` being the element's own one and `size` the
    /// chart's.
    pub fn over(self, auto: f32, size: f32) -> f32 {
        match self {
            ChartOffset::Edge(v) => v * size,
            ChartOffset::Moved(v) => auto + v * size,
        }
    }
}

/// Where an author has put an element (`c:manualLayout`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChartPlace {
    pub x: Option<ChartOffset>,
    pub y: Option<ChartOffset>,
    /// Shares of the chart's width and height.
    pub w: Option<f32>,
    pub h: Option<f32>,
    /// `c:layoutTarget val="inner"`: the place of a plot WITHOUT the labels
    /// of its axes.
    pub inner: bool,
}

impl ChartPlace {
    /// The upper left corner, `auto` being the element's own one and `size`
    /// the chart's.
    pub fn corner(&self, auto: (f32, f32), size: (f32, f32)) -> (f32, f32) {
        let over = |o: Option<ChartOffset>, auto, size| o.map_or(auto, |o| o.over(auto, size));
        (over(self.x, auto.0, size.0), over(self.y, auto.1, size.1))
    }
}

/// A fill or a line's paint: what the file says, `Auto` when it says
/// nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChartPaint {
    #[default]
    Auto,
    None,
    Solid([u8; 4]),
}

impl ChartPaint {
    /// The colour painted, `auto` when the file says nothing.
    pub fn or(self, auto: [u8; 4]) -> Option<[u8; 4]> {
        match self {
            ChartPaint::Auto => Some(auto),
            ChartPaint::None => None,
            ChartPaint::Solid(c) => Some(c),
        }
    }
}

/// `a:ln`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChartLine {
    pub paint: ChartPaint,
    pub width_pt: Option<f32>,
    /// `a:prstDash` as (on, off) multiples of the line width; `None` =
    /// solid.
    pub dash: Option<(f32, f32)>,
}

/// `c:spPr`: fill and outline.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChartShape {
    pub fill: ChartPaint,
    pub line: ChartLine,
}

/// The text formatting a level of the chart gives (`c:txPr` / `a:rPr`);
/// `None` = the level below decides.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartFont {
    pub latin: Option<String>,
    pub complex: Option<String>,
    pub size_pt: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub color: Option<[u8; 4]>,
}

impl ChartFont {
    /// This level over `base`.
    pub fn over(&self, base: &ChartFont) -> ChartFont {
        ChartFont {
            latin: self.latin.clone().or_else(|| base.latin.clone()),
            complex: self.complex.clone().or_else(|| base.complex.clone()),
            size_pt: self.size_pt.or(base.size_pt),
            bold: self.bold.or(base.bold),
            italic: self.italic.or(base.italic),
            color: self.color.or(base.color),
        }
    }
}

/// A title: its paragraphs joined with U+2028. Empty `text` = Word's
/// automatic title.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartText {
    pub text: String,
    pub font: ChartFont,
    /// `c:overlay`: drawn over the plot, takes no room.
    pub overlay: bool,
    pub place: Option<ChartPlace>,
}

/// `c:marker/c:symbol`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkerSymbol {
    /// The symbol Word gives the series by its index.
    #[default]
    Auto,
    None,
    Circle,
    Square,
    Diamond,
    Triangle,
    X,
    Plus,
    Star,
    Dash,
    Dot,
}

/// The marker of a series' points.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChartMarker {
    pub symbol: MarkerSymbol,
    pub size_pt: Option<f32>,
    pub shape: ChartShape,
}

/// `c:trendlineType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrendKind {
    #[default]
    Linear,
    Exponential,
    Logarithmic,
    Power,
    /// Of this order.
    Polynomial(u8),
    /// Over so many points.
    MovingAverage(u16),
}

/// `c:trendline`: a curve worked out from a series' values.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Trendline {
    /// The author's own name; empty = [`Trendline::title`]'s.
    pub name: String,
    pub kind: TrendKind,
    /// How far it goes on past the last value / starts before the first.
    pub forward: f64,
    pub backward: f64,
    /// Where it has to cut the value axis.
    pub intercept: Option<f64>,
    pub line: ChartLine,
    pub shows_equation: bool,
    pub shows_r_squared: bool,
    /// The number format and font of what it shows, and where that stands.
    pub format: Option<String>,
    pub font: ChartFont,
    pub place: Option<ChartPlace>,
}

impl Trendline {
    /// What the legend calls it.
    pub fn title(&self, series: &str) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        let kind = match self.kind {
            TrendKind::Linear => "Linear".to_string(),
            TrendKind::Exponential => "Expon.".to_string(),
            TrendKind::Logarithmic => "Log.".to_string(),
            TrendKind::Power => "Power".to_string(),
            TrendKind::Polynomial(_) => "Poly.".to_string(),
            TrendKind::MovingAverage(n) => format!("{n} per. Mov. Avg."),
        };
        format!("{kind} ({series})")
    }
}

/// One `c:ser`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartSeries {
    /// `c:idx`: which automatic colour / marker the series takes.
    pub idx: u32,
    pub name: String,
    /// The category texts, formatted.
    pub categories: Vec<String>,
    /// `None` = no value at that category.
    pub values: Vec<Option<f64>>,
    /// The x values of a scatter chart; empty = 1, 2, 3, …
    pub xs: Vec<Option<f64>>,
    pub labels: ChartLabels,
    /// What "Value From Cells" shows at each point.
    pub cells: Vec<String>,
    /// The number format of the values (`c:numCache/c:formatCode`).
    pub format: String,
    pub shape: ChartShape,
    /// `c:dPt`: points formatted on their own, by index.
    pub points: Vec<(u32, ChartShape)>,
    pub marker: ChartMarker,
    pub smooth: bool,
    pub trendlines: Vec<Trendline>,
    /// `c:explosion`: how far the slices of a pie stand out, in percent of
    /// its radius: all of them, and single ones.
    pub exploded: f32,
    pub exploded_points: Vec<(u32, f32)>,
}

impl ChartSeries {
    /// How far slice `i` stands out, in shares of the radius.
    pub fn explosion(&self, i: usize) -> f32 {
        let own = self
            .exploded_points
            .iter()
            .find(|(at, _)| *at as usize == i);
        own.map_or(self.exploded, |(_, by)| *by) / 100.0
    }
}

/// One group of series drawn the same way (`c:barChart`, `c:lineChart`, …).
#[derive(Debug, Clone, PartialEq)]
pub struct ChartPlot {
    pub kind: PlotKind,
    pub grouping: ChartGrouping,
    /// `c:varyColors`: every point of the only series takes its own colour.
    pub vary_colors: bool,
    pub series: Vec<ChartSeries>,
    /// Drawn over the second pair of axes ([`ChartSpec::second_axes`]).
    pub second: bool,
}

impl ChartPlot {
    /// Are its trend lines drawn? Stacked series have none.
    pub fn has_trends(&self) -> bool {
        self.grouping == ChartGrouping::Standard && !self.kind.is_round()
    }

    pub fn is_bars(&self) -> bool {
        matches!(self.kind, PlotKind::Bar { .. })
    }
}

/// `c:majorTickMark`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TickMark {
    None,
    In,
    #[default]
    Out,
    Cross,
}

/// `c:tickLblPos`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TickLabels {
    #[default]
    NextToAxis,
    Low,
    High,
    None,
}

/// Where an axis crosses the other one of its pair (`c:crosses`,
/// `c:crossesAt`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum AxisCrossing {
    /// At zero, or as close to it as the other axis comes; at the first
    /// category.
    #[default]
    Zero,
    Min,
    Max,
    /// At a value; in front of a category by its number, the first one is 1.
    At(f64),
}

/// An axis (`c:catAx` / `c:dateAx` / `c:valAx`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartAxis {
    /// `c:delete`: the axis is not drawn (its scale still counts).
    pub deleted: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub major_unit: Option<f64>,
    /// `c:orientation val="maxMin"`.
    pub reversed: bool,
    pub gridlines: Option<ChartLine>,
    pub title: Option<ChartText>,
    /// `c:numFmt` when it is not linked to the source.
    pub format: Option<String>,
    pub ticks: TickMark,
    pub labels: TickLabels,
    pub line: ChartLine,
    pub font: ChartFont,
    /// How far the labels are turned, in degrees clockwise (`None`: as far
    /// as they need to be).
    pub label_turn: Option<f32>,
    /// `c:tickLblSkip`.
    pub label_skip: Option<u32>,
    /// `c:crossBetween val="midCat"` of the crossing value axis: the points
    /// stand ON the tick marks.
    pub on_ticks: bool,
    /// Where this axis stands on the other one.
    pub crosses: AxisCrossing,
}

/// A category axis (the x axis of a scatter chart) and the value axis that
/// goes with it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AxisPair {
    pub category: ChartAxis,
    pub value: ChartAxis,
}

/// `c:dTable`: the numbers under the plot, in place of the category labels.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DataTable {
    pub rows: bool,
    pub columns: bool,
    pub outline: bool,
    /// The legend's keys in front of the names.
    pub keys: bool,
    pub line: ChartLine,
    pub font: ChartFont,
}

/// `c:legendPos`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LegendPosition {
    #[default]
    Right,
    Bottom,
    Top,
    Left,
    TopRight,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartLegend {
    pub position: LegendPosition,
    pub overlay: bool,
    pub font: ChartFont,
    /// `c:legendEntry/c:delete`: entries left out, by index.
    pub hidden: Vec<u32>,
    pub place: Option<ChartPlace>,
}

/// `c:dispBlanksAs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlanksAs {
    #[default]
    Gap,
    Zero,
    Span,
}

/// One chart (see the module docs).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartSpec {
    /// Hash of everything the spec was read from (the part's bytes and the
    /// theme): the layout caches' key for it.
    pub key: u64,
    /// The series groups, in document order. EMPTY = the chart is not
    /// understood and paints as a frame naming it ([`Self::label`]).
    pub plots: Vec<ChartPlot>,
    /// What an unread chart is, in words ("Area chart"); empty when even
    /// that is unknown.
    pub unread_kind: String,
    pub title: Option<ChartText>,
    pub auto_title_deleted: bool,
    pub legend: Option<ChartLegend>,
    pub category_axis: ChartAxis,
    pub value_axis: ChartAxis,
    /// The axes of the plots that are [`ChartPlot::second`]: values of
    /// another size, shown on the other side of the plot. A category axis the
    /// file hides, or shares with the first pair, is `deleted` there.
    pub second_axes: Option<Box<AxisPair>>,
    pub data_table: Option<DataTable>,
    pub frame: ChartShape,
    pub plot_area: ChartShape,
    /// Where the author has put the plot.
    pub plot_place: Option<ChartPlace>,
    pub rounded: bool,
    pub blanks: BlanksAs,
    /// `c:chartSpace/c:txPr` over the theme's body font.
    pub font: ChartFont,
    pub accents: [[u8; 3]; 6],
    /// The file has more series, points or labels than are drawn of a chart
    /// ([`MAX_CHART_SERIES`], …): whoever opened it is told.
    pub cut_short: bool,
}

impl ChartSpec {
    /// Can the chart be drawn from its data?
    pub fn is_drawn(&self) -> bool {
        self.plots.iter().any(|p| !p.series.is_empty())
    }

    /// Every series, in drawing order.
    pub fn series(&self) -> impl Iterator<Item = &ChartSeries> {
        self.plots.iter().flat_map(|p| &p.series)
    }

    /// The title as painted: the file's own text; else — the title not
    /// deleted — the only series' name (Word's automatic title), or Word's
    /// "Chart Title" for a title element of a chart with several series.
    pub fn title_text(&self) -> Option<String> {
        if let Some(t) = &self.title
            && !t.text.trim().is_empty()
        {
            return Some(t.text.clone());
        }
        if self.auto_title_deleted {
            return None;
        }
        let mut series = self.series();
        match (series.next(), series.next()) {
            (Some(only), None) if !only.name.trim().is_empty() => Some(only.name.clone()),
            (Some(_), _) => self.title.as_ref().map(|_| "Chart Title".to_string()),
            _ => None,
        }
    }

    /// The kind of the chart in words ("Column chart"); a combination reads
    /// as "Combination chart", an unread one as what its part names.
    pub fn kind_label(&self) -> &str {
        let mut kinds = self.plots.iter().map(|p| p.kind.label());
        match kinds.next() {
            Some(first) if kinds.all(|k| k == first) => first,
            Some(_) => "Combination chart",
            None if !self.unread_kind.is_empty() => &self.unread_kind,
            None => "Chart",
        }
    }

    /// What a reader who cannot see the chart is told: kind and title
    /// ("Column chart: Sales by quarter").
    pub fn description(&self) -> String {
        match self.title_text() {
            Some(t) => format!("{}: {}", self.kind_label(), one_line(&t)),
            None => self.kind_label().to_string(),
        }
    }

    /// The text a chart that is not drawn shows in its frame.
    pub fn label(&self) -> String {
        match self.title_text() {
            Some(t) => format!("Chart: {}", one_line(&t)),
            None => "Chart".to_string(),
        }
    }
}

fn one_line(t: &str) -> String {
    t.split(|c: char| c == '\u{2028}' || c.is_control())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

impl InlineKind {
    /// Issue #859 — the chart part this object shows
    /// (`word/charts/chart1.xml`), when it is a chart: an object without a
    /// picture relationship whose media key names a part.
    pub fn chart_part(&self) -> Option<&str> {
        match self {
            InlineKind::Image {
                rel_id,
                media_key: Some(part),
                ..
            } if rel_id.is_empty() => Some(part),
            _ => None,
        }
    }
}

/// Every chart part `blocks` show, tables and text boxes included.
fn collect_chart_parts<'a>(
    blocks: impl Iterator<Item = &'a Block>,
    out: &mut std::collections::BTreeSet<String>,
) {
    let mut open: Vec<&Block> = blocks.collect();
    while let Some(b) = open.pop() {
        match b {
            Block::Paragraph(p) => {
                for io in &p.inline_objects {
                    match &io.kind {
                        InlineKind::TextBox { story, .. } => open.extend(&story.body),
                        kind => out.extend(kind.chart_part().map(str::to_string)),
                    }
                }
            }
            Block::Table(t) => {
                open.extend(t.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.blocks));
            }
        }
    }
}

impl crate::DocumentTree {
    /// Issue #859 — the chart parts the document's objects name, in every
    /// story (what a restored snapshot reads back from its package).
    pub fn chart_parts(&self, out: &mut std::collections::BTreeSet<String>) {
        collect_chart_parts(self.blocks.iter(), out);
        for blocks in self.headers.values().chain(self.footers.values()) {
            collect_chart_parts(blocks.iter(), out);
        }
        let notes = self.footnote_stories.values();
        for story in notes.chain(self.endnote_stories.values()) {
            collect_chart_parts(story.body.iter(), out);
        }
    }

    /// Issue #859 — the chart an object shows; `None` for anything else and
    /// for a chart whose part the package does not hold.
    pub fn chart_of(&self, kind: &InlineKind) -> Option<&ChartSpec> {
        let part = kind.chart_part()?;
        self.charts.as_deref()?.get(part).map(Arc::as_ref)
    }
}

/// `value` in the number format `format` (ECMA-376 Part 1 §18.8.31, the
/// subset charts use: sections, `0` `#` `?` digits, grouping, scaling
/// commas, `%`, quoted and escaped text, scientific notation, dates as
/// serial numbers). An empty format, `General` and one this reader does not
/// understand print the shortest plain number.
pub fn format_number(format: &str, value: f64) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let sections = split_sections(format);
    let (section, magnitude) = match sections.len() {
        0 => return general(value),
        1 => (sections[0], value),
        /* Two sections: positive and zero; negative (its own sign). */
        2 if value < 0.0 => (sections[1], -value),
        2 => (sections[0], value),
        _ if value < 0.0 => (sections[1], -value),
        _ if value == 0.0 => (sections[2], value),
        _ => (sections[0], value),
    };
    let tokens = tokenize(section);
    if tokens.iter().any(|t| matches!(t, Tok::Date(..))) {
        return date_text(&tokens, magnitude).unwrap_or_else(|| general(value));
    }
    number_text(&tokens, magnitude).unwrap_or_else(|| general(value))
}

/// The shortest plain spelling ("General"): at most ten significant digits,
/// no trailing zeros, scientific where Word switches to it.
fn general(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    if !(1e-9..1e11).contains(&a) {
        let s = format!("{v:.5E}");
        let (m, e) = s.split_once('E').unwrap_or((&s, "0"));
        let m = trim_zeros(m);
        let e: i32 = e.parse().unwrap_or(0);
        return format!("{m}E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs());
    }
    let int_digits = a.log10().floor() as i32 + 1;
    let decimals = (10 - int_digits).clamp(0, 15) as usize;
    trim_zeros(&format!("{v:.decimals$}")).to_string()
}

fn trim_zeros(s: &str) -> &str {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        s
    }
}

/// The `;`-separated sections of a format (quotes and escapes respected).
fn split_sections(format: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut quoted, mut escaped) = (0usize, false, false);
    for (i, c) in format.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '"' {
            quoted = !quoted;
        } else if c == ';' && !quoted {
            out.push(&format[start..i]);
            start = i + 1;
        }
    }
    if !format[start..].trim().is_empty() || !out.is_empty() {
        out.push(&format[start..]);
    }
    if out.len() == 1 && out[0].trim().eq_ignore_ascii_case("general") {
        return Vec::new();
    }
    out
}

#[derive(Debug, PartialEq)]
enum Tok {
    Digit(char),
    Point,
    Comma,
    Percent,
    /// `E+` / `E-` (does a positive exponent show its sign?).
    Exp(bool),
    Text(String),
    /// A date letter and how often it repeats; `a` is the half of the day,
    /// 2 for `A/P` and 4 for `AM/PM`.
    Date(char, usize),
}

fn tokenize(section: &str) -> Vec<Tok> {
    let mut out: Vec<Tok> = Vec::new();
    let text = |s: &str, out: &mut Vec<Tok>| match out.last_mut() {
        Some(Tok::Text(t)) => t.push_str(s),
        _ => out.push(Tok::Text(s.to_string())),
    };
    let mut it = section.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '0' | '#' | '?' => out.push(Tok::Digit(c)),
            '.' => out.push(Tok::Point),
            ',' => out.push(Tok::Comma),
            '%' => out.push(Tok::Percent),
            '"' => {
                let mut s = String::new();
                for q in it.by_ref() {
                    if q == '"' {
                        break;
                    }
                    s.push(q);
                }
                text(&s, &mut out);
            }
            '\\' => {
                if let Some(q) = it.next() {
                    text(&q.to_string(), &mut out);
                }
            }
            /* `_x`: the width of `x`; `*x`: fill — a space / nothing here. */
            '_' => {
                it.next();
                text(" ", &mut out);
            }
            '*' => {
                it.next();
            }
            /* `[Red]`, `[>100]`, `[$€-407]`: only the currency shows. */
            '[' => {
                let mut s = String::new();
                for q in it.by_ref() {
                    if q == ']' {
                        break;
                    }
                    s.push(q);
                }
                if let Some(cur) = s.strip_prefix('$') {
                    text(cur.split('-').next().unwrap_or(""), &mut out);
                }
            }
            'E' | 'e' if matches!(it.peek(), Some('+' | '-')) => {
                out.push(Tok::Exp(it.next() == Some('+')));
            }
            'A' | 'a' => {
                let rest: String = it.clone().take(4).collect();
                let more = if rest.eq_ignore_ascii_case("M/PM") {
                    4
                } else if rest.get(..2).is_some_and(|r| r.eq_ignore_ascii_case("/P")) {
                    2
                } else {
                    text(&c.to_string(), &mut out);
                    continue;
                };
                it.nth(more - 1);
                out.push(Tok::Date('a', more));
            }
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => {
                let l = c.to_ascii_lowercase();
                match out.last_mut() {
                    Some(Tok::Date(p, n)) if *p == l => *n += 1,
                    _ => out.push(Tok::Date(l, 1)),
                }
            }
            c => text(&c.to_string(), &mut out),
        }
    }
    out
}

fn number_text(tokens: &[Tok], value: f64) -> Option<String> {
    let last_digit = tokens.iter().rposition(|t| matches!(t, Tok::Digit(_)));
    let Some(last_digit) = last_digit else {
        /* Text only ("n/a"), or nothing at all. */
        let s: String = tokens
            .iter()
            .filter_map(|t| match t {
                Tok::Text(t) => Some(t.as_str()),
                Tok::Percent => Some("%"),
                _ => None,
            })
            .collect();
        return Some(s);
    };
    let exp = tokens.iter().position(|t| matches!(t, Tok::Exp(_)));
    let mantissa_end = exp.unwrap_or(tokens.len());
    /* A point behind the exponent is not the number's. */
    let point = tokens[..mantissa_end].iter().position(|t| *t == Tok::Point);
    let is_digit = |t: &Tok| matches!(t, Tok::Digit(_));
    let int_end = point.unwrap_or(mantissa_end);
    let min_int = tokens[..int_end]
        .iter()
        .filter(|t| **t == Tok::Digit('0'))
        .count();
    let frac = |f: &dyn Fn(&Tok) -> bool| {
        point.map_or(0, |p| {
            tokens[p..mantissa_end].iter().filter(|t| f(t)).count()
        })
    };
    let max_dec = frac(&|t| is_digit(t)).min(15);
    let min_dec = frac(&|t| *t == Tok::Digit('0')).min(15);
    /* A comma between digits groups; commas after the last digit scale. */
    let grouped = tokens[..int_end].iter().enumerate().any(|(i, t)| {
        *t == Tok::Comma
            && tokens[..i].iter().any(is_digit)
            && tokens[i..int_end].iter().any(is_digit)
    });
    let scale_commas = tokens[last_digit..]
        .iter()
        .skip(1)
        .take_while(|t| **t == Tok::Comma)
        .count()
        + point.map_or(0, |p| {
            tokens[..p]
                .iter()
                .rev()
                .take_while(|t| **t == Tok::Comma)
                .count()
        });
    let percents = tokens.iter().filter(|t| **t == Tok::Percent).count() as i32;
    let mut v = value.abs() * 100f64.powi(percents) / 1000f64.powi(scale_commas.min(6) as i32);
    let mut exponent = 0i32;
    if exp.is_some() && v > 0.0 {
        exponent = v.log10().floor() as i32;
        v /= 10f64.powi(exponent);
    }
    if !v.is_finite() || v >= 1e15 {
        return None;
    }
    /* Half rounds away from zero, as a spreadsheet does; the nudge covers a
    value whose binary form sits just under the half (1.005). */
    let unit = 10f64.powi(max_dec as i32);
    if v * unit < 1e15 {
        v = (v * unit + 0.5 + 1e-9).floor() / unit;
    }
    let fixed = format!("{v:.max_dec$}");
    let (int, dec) = fixed.split_once('.').unwrap_or((&fixed, ""));
    let mut dec = dec.to_string();
    while dec.len() > min_dec && dec.ends_with('0') {
        dec.pop();
    }
    let mut int = if int == "0" {
        String::new()
    } else {
        int.into()
    };
    while int.len() < min_int {
        int.insert(0, '0');
    }
    if grouped {
        let digits: Vec<char> = int.chars().collect();
        int = digits
            .iter()
            .enumerate()
            .flat_map(|(i, c)| {
                let sep = i > 0 && (digits.len() - i) % 3 == 0;
                sep.then_some(',').into_iter().chain([*c])
            })
            .collect();
    }
    let zero = int.chars().chain(dec.chars()).all(|c| c == '0' || c == ',');
    let mut out = String::new();
    if value < 0.0 && !zero {
        out.push('-');
    }
    let mut number_written = false;
    for t in tokens {
        match t {
            Tok::Digit(_) | Tok::Point if !number_written => {
                number_written = true;
                out.push_str(&int);
                if point.is_some() {
                    out.push('.');
                    out.push_str(&dec);
                }
                if let Some(Tok::Exp(plus)) = exp.map(|e| &tokens[e]) {
                    out.push('E');
                    if exponent < 0 {
                        out.push('-');
                    } else if *plus {
                        out.push('+');
                    }
                    let digits = tokens[mantissa_end..]
                        .iter()
                        .filter(|t| is_digit(t))
                        .count();
                    out.push_str(&format!(
                        "{:0digits$}",
                        exponent.abs(),
                        digits = digits.min(4)
                    ));
                }
            }
            Tok::Percent => out.push('%'),
            Tok::Text(t) => out.push_str(t),
            _ => {}
        }
    }
    Some(out)
}

/// `serial` (days since 1899-12-30) through a date format.
fn date_text(tokens: &[Tok], serial: f64) -> Option<String> {
    if !(0.0..=2_958_465.99).contains(&serial) {
        return None;
    }
    let days = serial.floor() as i64;
    let secs = ((serial - serial.floor()) * 86_400.0).round() as i64;
    /* Civil date from days since 1970-01-01 (Hinnant's algorithm). */
    let z = days - 25_569 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const DAYS: [&str; 7] = [
        "Saturday",
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
    ];
    let name = MONTHS[(month as usize - 1).min(11)];
    let weekday = DAYS[days.rem_euclid(7) as usize];
    let half = if secs / 3_600 % 24 < 12 { "AM" } else { "PM" };
    let hour = if tokens.iter().any(|t| matches!(t, Tok::Date('a', _))) {
        (secs / 3_600 + 11) % 12 + 1
    } else {
        secs / 3_600
    };
    let mut out = String::new();
    let mut after_hour = false;
    for t in tokens {
        match t {
            Tok::Date(c, n) => {
                let (c, n) = (*c, *n);
                match (c, n) {
                    ('y', 1 | 2) => out.push_str(&format!("{:02}", year.rem_euclid(100))),
                    ('y', _) => out.push_str(&format!("{year:04}")),
                    ('m', 1) if after_hour => out.push_str(&format!("{}", secs / 60 % 60)),
                    ('m', 2) if after_hour => out.push_str(&format!("{:02}", secs / 60 % 60)),
                    ('m', 1) => out.push_str(&month.to_string()),
                    ('m', 2) => out.push_str(&format!("{month:02}")),
                    ('m', 3) => out.push_str(&name[..3]),
                    ('m', 5) => out.push_str(&name[..1]),
                    ('m', _) => out.push_str(name),
                    ('d', 1) => out.push_str(&day.to_string()),
                    ('d', 2) => out.push_str(&format!("{day:02}")),
                    ('d', 3) => out.push_str(&weekday[..3]),
                    ('d', _) => out.push_str(weekday),
                    ('h', 1) => out.push_str(&hour.to_string()),
                    ('h', _) => out.push_str(&format!("{hour:02}")),
                    ('a', 4) => out.push_str(half),
                    ('a', _) => out.push_str(&half[..1]),
                    ('s', 1) => out.push_str(&(secs % 60).to_string()),
                    ('s', _) => out.push_str(&format!("{:02}", secs % 60)),
                    _ => {}
                }
                after_hour = c == 'h';
            }
            Tok::Text(t) => out.push_str(t),
            Tok::Point => out.push('.'),
            Tok::Comma => out.push(','),
            Tok::Digit(_) | Tok::Percent | Tok::Exp(_) => {}
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_follow_the_format_code() {
        for (format, value, want) in [
            ("General", 4.5, "4.5"),
            ("", 1200.0, "1200"),
            ("General", 0.1 + 0.2, "0.3"),
            ("General", -3.0, "-3"),
            ("General", 2.5e13, "2.5E+13"),
            ("0", 4.6, "5"),
            ("0.00", 4.5, "4.50"),
            ("0.0#", 4.5, "4.5"),
            ("#,##0", 1234567.0, "1,234,567"),
            ("#,##0", 12.0, "12"),
            ("#,##0.00", -1234.5, "-1,234.50"),
            ("0%", 0.25, "25%"),
            ("0.0%", 1.0, "100.0%"),
            ("\"$\"#,##0", 1500.0, "$1,500"),
            ("[$€-407] #,##0", 1500.0, "€ 1,500"),
            ("#,##0;(#,##0)", -1500.0, "(1,500)"),
            ("0;-0;\"none\"", 0.0, "none"),
            ("0,\"K\"", 2500.0, "3K"),
            ("0.00E+00", 12345.0, "1.23E+04"),
            ("#,##0_);(#,##0)", 7.0, "7 "),
            ("#", 0.0, ""),
            ("m/d/yyyy", 45_000.0, "3/15/2023"),
            ("mmm yy", 45_000.0, "Mar 23"),
            ("d-mmm", 1.0, "31-Dec"),
            ("h:mm", 0.5, "12:00"),
            ("[$-409]h:mm AM/PM;@", 0.5625, "1:30 PM"),
            ("hh:mm am/pm", 0.0, "12:00 AM"),
            ("h A/P", 0.5, "12 P"),
            ("d mmm h:mm AM/PM", 45_000.375, "15 Mar 9:00 AM"),
        ] {
            assert_eq!(format_number(format, value), want, "{format} of {value}");
        }
        assert_eq!(format_number("0", f64::NAN), "");
        assert_eq!(format_number("m/d/yyyy", -5.0), "-5");
        /* A hostile format ends in some text, never in a panic. */
        for f in [
            "\\", "\"", "[", "_", "*", ";;;;", "E+", "0E+", ".", ",,,", "%%%%%", "0E+0.0", "E-.",
            "A", "A/", "AM/P",
        ] {
            let _ = format_number(f, 12.5);
        }
    }

    fn series(name: &str) -> ChartSeries {
        ChartSeries {
            name: name.into(),
            ..ChartSeries::default()
        }
    }

    #[test]
    fn a_title_is_the_files_or_the_only_series_name() {
        let plot = |names: &[&str]| ChartPlot {
            kind: PlotKind::Line,
            grouping: ChartGrouping::Standard,
            vary_colors: false,
            series: names.iter().map(|n| series(n)).collect(),
            second: false,
        };
        let mut spec = ChartSpec {
            plots: vec![plot(&["Sales"])],
            ..ChartSpec::default()
        };
        assert_eq!(spec.title_text().as_deref(), Some("Sales"));
        assert_eq!(spec.description(), "Line chart: Sales");
        spec.auto_title_deleted = true;
        assert_eq!(spec.title_text(), None);
        assert_eq!(spec.description(), "Line chart");
        spec.auto_title_deleted = false;
        spec.plots = vec![plot(&["Sales", "Costs"])];
        assert_eq!(spec.title_text(), None, "no title element, two series");
        spec.title = Some(ChartText::default());
        assert_eq!(spec.title_text().as_deref(), Some("Chart Title"));
        spec.title = Some(ChartText {
            text: "By\u{2028}quarter".into(),
            ..ChartText::default()
        });
        assert_eq!(spec.label(), "Chart: By quarter");
        assert_eq!(ChartSpec::default().label(), "Chart");
        assert_eq!(ChartSpec::default().description(), "Chart");
    }

    #[test]
    fn only_an_object_without_a_picture_relationship_is_a_chart() {
        let image = |rel: &str, key: Option<&str>| InlineKind::Image {
            rel_id: rel.into(),
            width_emu: 1,
            height_emu: 1,
            media_key: key.map(str::to_string),
            framing: Default::default(),
        };
        let part = "word/charts/chart1.xml";
        assert_eq!(image("", Some(part)).chart_part(), Some(part));
        assert_eq!(
            image("rId5", Some("word/media/image1.png")).chart_part(),
            None
        );
        assert_eq!(image("", None).chart_part(), None, "a shape");
    }
}
