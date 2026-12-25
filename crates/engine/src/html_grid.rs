//! The tables of pasted HTML and of a `.html` file: a `<table>` while it is
//! read ([`TableBuild`]), its cells placed on the grid the HTML table model
//! describes (issue #716), and what the CSS of a table, a row and a cell says
//! about borders, shading, sizes and padding.
//!
//! A `colspan` cell spans grid columns, a `rowspan` cell starts a vertical
//! merge, and the rows below it get a covered cell at its grid column, where
//! HTML writes none. Columns a row skips ([`RowBuild::skip`]) are no cells.
//! Spans are held to Word's 63 columns and to the rows there are; the cells
//! the markup does not write are bounded ([`Fill`]).

use crate::html::{HtmlTarget, css_background_color, css_color_value, css_length_to_twips};
use crate::html_css::{declarations, value_of};
use crate::html_para::{CssAlign, Dir, ParaLook};
use crate::html_reader::Look;
use crate::html_tags::{attr, raw_attr};
use crate::point_bounds::MAX_POINT_FIELD_TWIPS;
use crate::{
    Alignment, Block, BorderStroke, BorderStyle, CellBorders, CellMargins, CellProperties,
    CellTextFlow, CellWidth, DocumentTree, Paragraph, ResolvedCellMargins, RowHeight,
    RowProperties, SpanStyle, Table, TableCell, TableLayout, TableProperties, TableRow,
    TextDirection, VMergeRole, VerticalAlign, html_table,
};
use std::cell::Cell;
use std::rc::Rc;

const MAX_COLS: usize = crate::MAX_TABLE_COLS as usize;
/// Cells that only stand under a merge or fill a gap, in one paste and the
/// notes it brings: a few bytes of markup ask for a row of them.
const MAX_FILLED: usize = 1 << 16;
const WHITE: [u8; 4] = [255; 4];

/// How many cells the tables of one paste may still add on their own.
#[derive(Clone)]
pub(crate) struct Fill(Rc<Cell<usize>>);

impl Default for Fill {
    fn default() -> Self {
        Fill(Rc::new(Cell::new(MAX_FILLED)))
    }
}

impl Fill {
    fn take(&self) -> bool {
        let left = self.0.get();
        self.0.set(left.saturating_sub(1));
        left > 0
    }
}

/// A width a column, a cell or a table asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Width {
    Twips(i32),
    /// Of the table's.
    Percent(f32),
}

impl Width {
    fn parse(v: &str) -> Option<Self> {
        let v = v.trim();
        if let Some(part) = v.strip_suffix('%') {
            let part = part.trim().parse::<f32>().ok()?;
            return (part.is_finite() && part > 0.0).then(|| Width::Percent(part.min(100.0)));
        }
        css_length_to_twips(v)
            .filter(|tw| *tw > 0)
            .map(Width::Twips)
    }

    /// CSS `width`, else the attribute.
    fn declared(body: &str, css: &str) -> Option<Self> {
        value_of(css, "width")
            .and_then(Self::parse)
            .or_else(|| raw_attr(body, "width").and_then(Self::parse))
    }

    fn model(self) -> CellWidth {
        match self {
            Width::Twips(tw) => CellWidth::Dxa(tw),
            Width::Percent(part) => CellWidth::Pct((part * 50.0).round() as u16),
        }
    }

    fn twips_of(self, whole: i32) -> i32 {
        match self {
            Width::Twips(tw) => tw,
            Width::Percent(part) => (whole as f32 * part / 100.0).round() as i32,
        }
    }
}

/// A merge started by a `rowspan` cell, still covering rows below.
struct OpenRowSpan {
    /// Rows still to cover (`usize::MAX`: `rowspan="0"`, to the end).
    rows_left: usize,
    /// Grid columns the merge is wide.
    span: u8,
    /// The merge's first cell's properties, for the cells it covers.
    props: CellProperties,
}

/// The cell whose content is being read.
struct CellBuild {
    props: CellProperties,
    colspan: usize,
    rowspan: usize,
    /// Past Word's last column: its content joins the row's last cell.
    past: bool,
    /// No cell: it stands for columns the row skips.
    skips: bool,
}

struct RowBuild {
    props: RowProperties,
    cells: Vec<TableCell>,
    /// What a cell the markup does not write holds.
    blank: Rc<Paragraph>,
    /// The grid column the next cell starts in.
    at: usize,
    /// Columns skipped behind the last cell so far.
    skipped: usize,
    looks: (Rc<Look>, Rc<ParaLook>),
    shade: Option<[u8; 4]>,
    v_align: Option<VerticalAlign>,
    /// Word's last row, for browsers: no height, only the widths of the
    /// columns.
    measures: bool,
}

impl RowBuild {
    /// A cell the markup does not write.
    fn covered(&self, props: CellProperties) -> TableCell {
        TableCell {
            props,
            blocks: vec![Block::Paragraph(Paragraph::clone(&self.blank))],
            source_markup: None,
        }
    }

    /// Put a cell where the row is.
    fn push(&mut self, cell: TableCell, columns: usize) {
        if self.skipped > 0 {
            /* A row skips columns at its ends only: these are a cell. */
            self.cells.push(self.covered(CellProperties {
                grid_span: self.skipped as u8,
                ..CellProperties::default()
            }));
            self.skipped = 0;
        }
        self.cells.push(cell);
        self.at += columns;
    }

    /// Issue #986 — the row has no cell in the next `columns` columns.
    fn skip(&mut self, columns: usize) {
        if self.cells.is_empty() {
            self.props.grid_before += columns as u8;
        } else {
            self.skipped += columns;
        }
        self.at += columns;
    }
}

/// A `<table>` while it is read.
pub(crate) struct TableBuild {
    props: TableProperties,
    /// The table inherits in the target what it inherited where it was
    /// copied ([`html_table::read_table_attrs`]).
    inherits: bool,
    /// The room its cells have when they say nothing.
    given: ResolvedCellMargins,
    /// [`html_table::text_given`].
    text: Rc<[SpanStyle]>,
    looks: (Rc<Look>, Rc<ParaLook>),
    /// The rows being read are in a `<thead>`.
    pub in_head: bool,
    shade: Option<[u8; 4]>,
    /// `border="1"`: a cell that says nothing about its borders has them.
    ruled: bool,
    /// What the `<col>`s ask for, and what the cells of one column do.
    columns: Vec<Option<Width>>,
    /// Columns of the open `<colgroup>`: its own `<col>`s say it better.
    grouped: usize,
    asked: Vec<Option<Width>>,
    rows: Vec<TableRow>,
    row: Option<RowBuild>,
    /// An empty paragraph as the target's styles make it (issue #629).
    blank: Rc<Paragraph>,
    spans: Vec<Option<OpenRowSpan>>,
    /// Grid columns of the widest row.
    wide: usize,
    cell: Option<CellBuild>,
    fill: Fill,
    /// What a table that says no width divides.
    room: i32,
}

impl TableBuild {
    /// The table of the tag `body`, its declarations `css`. `looks` is what
    /// its cells start with, `side` where the markup around it puts it.
    pub(crate) fn new(
        body: &str,
        css: &str,
        looks: (Look, ParaLook),
        side: Option<CssAlign>,
        target: &mut HtmlTarget<'_>,
    ) -> Self {
        let style = attr(body, "data-nge-table-style").map(|id| target.table_style(&id));
        let target = &*target;
        let rtl = looks.1.dir == Some(Dir::To(TextDirection::Rtl));
        let mut props = TableProperties {
            bidi_visual: rtl,
            width: Width::declared(body, css).map(Width::model),
            alignment: declared_side(body, css, side, rtl),
            ..TableProperties::default()
        };
        if value_of(css, "table-layout").is_some_and(|v| v.eq_ignore_ascii_case("fixed")) {
            props.layout = TableLayout::Fixed;
        }
        let mut frame = Edges::read(css);
        frame.swap_sides(rtl);
        props.borders = frame.strokes();
        /* Issue #617 — the table's own formatting, when our clipboard wrote
        it, and whether it inherits its style's here. */
        let list = attr(body, "data-nge-table");
        let inherits =
            html_table::read_table_attrs(style, list.as_deref(), target.styles(), &mut props);
        if list.is_none() {
            let word = value_of(css, "mso-padding-alt").map(|v| lengths(four(v)));
            let web = raw_attr(body, "cellpadding").and_then(css_length_to_twips);
            let mut padding = word.unwrap_or([web; 4]);
            if rtl {
                padding.swap(1, 3);
            }
            let margins = cell_margins(padding);
            if !same_room(margins, html_table::room_given(&props, target.styles())) {
                props.cell_margins = margins.over(props.cell_margins);
            }
            props.indent_twips = declared_indent(css, rtl);
        }
        let given = html_table::room_given(&props, target.styles());
        let ruled = raw_attr(body, "border")
            .is_some_and(|v| v.is_empty() || css_length_to_twips(v).is_some_and(|tw| tw > 0));
        TableBuild {
            text: html_table::text_given(&props, target.styles()),
            props,
            inherits,
            given,
            looks: (Rc::new(looks.0), Rc::new(looks.1)),
            in_head: false,
            shade: declared_shade(body, css),
            ruled,
            columns: Vec::new(),
            grouped: 0,
            asked: Vec::new(),
            rows: Vec::new(),
            row: None,
            blank: Rc::new(
                target
                    .styles()
                    .map_or_else(Paragraph::default, DocumentTree::new_paragraph),
            ),
            spans: Vec::new(),
            wide: 0,
            cell: None,
            fill: target.fill.clone(),
            room: target.text_width(),
        }
    }

    /// Whether the table gets here what its style gave it where it was copied.
    pub(crate) fn inherits(&self) -> bool {
        self.inherits
    }

    /// What its style gives text here, in one cell or another.
    pub(crate) fn text(&self) -> Rc<[SpanStyle]> {
        Rc::clone(&self.text)
    }

    /// What the rows start with.
    pub(crate) fn looks(&self) -> (Rc<Look>, Rc<ParaLook>) {
        (Rc::clone(&self.looks.0), Rc::clone(&self.looks.1))
    }

    /// What the cells of the open row start with; the markup may have
    /// written none.
    pub(crate) fn row_looks(&mut self) -> (Rc<Look>, Rc<ParaLook>) {
        if self.row.is_none() {
            self.start_row("", "", self.looks());
        }
        let looks = self.row.as_ref().map_or(&self.looks, |row| &row.looks);
        (Rc::clone(&looks.0), Rc::clone(&looks.1))
    }

    /// A `<col>`, or a `<colgroup>`: that is one where it has a width
    /// (LibreOffice writes one per column).
    pub(crate) fn add_column(&mut self, body: &str, css: &str, group: bool) {
        let width = Width::declared(body, css);
        if !group {
            self.columns
                .truncate(self.columns.len().saturating_sub(self.grouped));
        }
        self.grouped = 0;
        if group && width.is_none() {
            return;
        }
        let free = (MAX_COLS + 1).saturating_sub(self.columns.len());
        let span = span_of(body, "span").clamp(1, MAX_COLS).min(free);
        self.columns.extend(std::iter::repeat_n(width, span));
        if group {
            self.grouped = span;
        }
    }

    pub(crate) fn end_columns(&mut self) {
        self.grouped = 0;
    }

    pub(crate) fn start_row(&mut self, body: &str, css: &str, looks: (Rc<Look>, Rc<ParaLook>)) {
        let props = match attr(body, "data-nge-row") {
            Some(list) => html_table::read_row_attrs(&list, self.inherits),
            None => RowProperties {
                height: declared_height(body, css),
                cant_split: value_of(css, "page-break-inside")
                    .is_some_and(|v| v.eq_ignore_ascii_case("avoid")),
                header: self.in_head && self.rows.iter().all(|row| row.props.header),
                ..RowProperties::default()
            },
        };
        self.row = Some(RowBuild {
            props,
            cells: Vec::new(),
            blank: Rc::clone(&self.blank),
            at: 0,
            skipped: 0,
            looks,
            shade: declared_shade(body, css),
            v_align: declared_v_align(body, css),
            measures: raw_attr(body, "height").is_some_and(|v| v.trim() == "0"),
        });
    }

    /// The open row is over; one without cells is none.
    pub(crate) fn end_row(&mut self) {
        let Some(mut row) = self.row.take() else {
            return;
        };
        if row.measures && row.cells.iter().all(is_blank) && !self.rows.is_empty() {
            return;
        }
        /* Merges reaching past the row's last cell: fill the gap with
        plain cells, then cover them. Where no cell may be added any more
        the merges end, or this would find the same one for ever (#1145). */
        while let Some(next) = (row.at..self.spans.len()).find(|&c| self.spans[c].is_some()) {
            while row.at < next {
                if !self.fill.take() {
                    self.spans.clear();
                    break;
                }
                row.push(row.covered(CellProperties::default()), 1);
            }
            self.cover(&mut row);
        }
        if row.cells.is_empty() {
            return;
        }
        row.props.grid_after = row.skipped as u8;
        self.wide = self.wide.max(row.at);
        self.rows.push(TableRow {
            props: row.props,
            cells: row.cells,
            source_markup: None,
        });
    }

    /// Cover the grid columns a merge from above still holds, from `row.at`
    /// on: a `Continue` cell as wide as its merge.
    fn cover(&mut self, row: &mut RowBuild) {
        while let Some(Some(merge)) = self.spans.get_mut(row.at) {
            if !self.fill.take() {
                self.spans.clear();
                return;
            }
            let mut props = merge.props.clone();
            props.v_merge = VMergeRole::Continue;
            let span = usize::from(merge.span);
            merge.rows_left = merge.rows_left.saturating_sub(1);
            if merge.rows_left == 0 {
                self.spans[row.at] = None;
            }
            row.push(row.covered(props), span);
        }
    }

    pub(crate) fn start_cell(&mut self, body: &str, css: &str) {
        if self.row.is_none() {
            self.start_row("", "", self.looks());
        }
        let Some(mut row) = self.row.take() else {
            return;
        };
        self.cover(&mut row);
        let room = MAX_COLS.saturating_sub(row.at);
        let colspan = span_of(body, "colspan").clamp(1, room.max(1));
        let rowspan = span_of(body, "rowspan");
        let mut props = self.cell_props(body, css, &row);
        props.grid_span = colspan as u8;
        if colspan == 1
            && let Some(width) = Width::declared(body, css)
        {
            if self.asked.len() <= row.at {
                self.asked.resize(row.at + 1, None);
            }
            let asked = &mut self.asked[row.at];
            if asked.is_none() || row.measures {
                *asked = Some(width);
            }
        }
        self.cell = Some(CellBuild {
            props,
            colspan,
            rowspan,
            past: room == 0,
            skips: rowspan == 1 && html_table::is_skipped_columns(css),
        });
        self.row = Some(row);
    }

    fn cell_props(&self, body: &str, css: &str, row: &RowBuild) -> CellProperties {
        let rtl = self.props.bidi_visual;
        let mut edges = Edges::read(css);
        if self.ruled && !edges.said {
            edges = Edges::thin();
        }
        edges.swap_sides(rtl);
        let around = row.shade.or(self.shade).filter(|c| *c != WHITE);
        let mut props = CellProperties {
            borders: edges.strokes(),
            shading: declared_shade(body, css).or(around),
            v_align: declared_v_align(body, css)
                .or(row.v_align)
                .unwrap_or_default(),
            width: Width::declared(body, css).map(Width::model),
            text: CellTextFlow::from_css(
                |name| value_of(css, name).map(str::to_string),
                raw_attr(body, "nowrap").is_some(),
            ),
            ..CellProperties::default()
        };
        if let Some(list) = attr(body, "data-nge-cell") {
            html_table::read_cell_attrs(&list, self.inherits, &mut props);
        } else {
            let mut padding = declared_padding(css);
            if rtl {
                padding.swap(1, 3);
            }
            let margins = cell_margins(padding);
            if !same_room(margins, self.given) {
                props.cell_margins = Some(margins);
            }
        }
        props
    }

    /// The open cell is over; `blocks` is what it holds.
    pub(crate) fn end_cell(&mut self, blocks: Vec<Block>) {
        let (Some(cell), Some(row)) = (self.cell.take(), self.row.as_mut()) else {
            return;
        };
        let content = TableCell {
            props: cell.props,
            blocks,
            source_markup: None,
        };
        if cell.past {
            if let Some(last) = row.cells.last_mut().filter(|_| !is_blank(&content)) {
                last.blocks.extend(content.blocks);
            }
            return;
        }
        if cell.skips {
            row.skip(cell.colspan);
            return;
        }
        let mut content = content;
        if cell.rowspan != 1 {
            content.props.v_merge = VMergeRole::Restart;
            if self.spans.len() <= row.at {
                self.spans.resize_with(row.at + 1, || None);
            }
            self.spans[row.at] = Some(OpenRowSpan {
                /* `rowspan="0"` goes to the end. */
                rows_left: cell.rowspan.checked_sub(1).unwrap_or(usize::MAX),
                span: cell.colspan as u8,
                props: content.props.clone(),
            });
        }
        row.push(content, cell.colspan);
    }

    /// The table is over; `None`: it had no cell.
    pub(crate) fn finish(mut self) -> Option<Table> {
        self.end_row();
        if self.rows.is_empty() {
            return None;
        }
        let grid = self.grid();
        for row in &mut self.rows {
            row.restate_gap_widths(&grid);
        }
        Some(Table {
            grid,
            props: self.props,
            rows: self.rows.into(),
            /* Pasted tables are engine-synthesised — no source bytes. */
            dirty: true,
            source_xml: None,
            body_xml: None,
            source_markup: None,
        })
    }

    /// The columns' widths: the `<col>`s' where they describe this grid, else
    /// what its cells ask for; what neither says is an even share of the rest.
    fn grid(&mut self) -> Vec<i32> {
        let whole = match self.props.width {
            Some(CellWidth::Dxa(tw)) if tw > 0 => tw,
            Some(CellWidth::Pct(part)) if part > 0 => {
                (f64::from(self.room) * f64::from(part) / 5000.0) as i32
            }
            _ => self.room,
        };
        let mut asked = std::mem::take(&mut self.asked);
        asked.resize(self.wide, None);
        let said = |columns: &[Option<Width>]| columns.iter().any(Option::is_some);
        if self.columns.len() == self.wide && said(&self.columns) {
            asked = std::mem::take(&mut self.columns);
        }
        let known: Vec<Option<i32>> = asked.iter().map(|w| w.map(|w| w.twips_of(whole))).collect();
        let missing = known.iter().filter(|w| w.is_none()).count() as i32;
        let taken: i64 = known.iter().flatten().map(|w| i64::from(*w)).sum();
        let rest = i64::from(whole) - taken;
        let share = |of: i64, n: i32| (of / i64::from(n.max(1))) as i32;
        let least = 720;
        let even = if rest > 0 && missing > 0 {
            share(rest, missing)
        } else {
            share(i64::from(whole), self.wide as i32)
        }
        .max(least);
        known.into_iter().map(|w| w.unwrap_or(even)).collect()
    }
}

fn is_blank(cell: &TableCell) -> bool {
    matches!(cell.blocks.as_slice(), [Block::Paragraph(p)] if p.text.is_empty())
}

/// `colspan`, `rowspan` or `span`: 1 when it does not say.
fn span_of(body: &str, name: &str) -> usize {
    raw_attr(body, name)
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(1)
}

/// The colour behind a table, a row or a cell: CSS, else `bgcolor`.
fn declared_shade(body: &str, css: &str) -> Option<[u8; 4]> {
    crate::html_para::declared_background(css)
        .or_else(|| attr(body, "bgcolor").and_then(|v| css_background_color(&v)))
}

/// CSS `vertical-align`, else `valign`.
fn declared_v_align(body: &str, css: &str) -> Option<VerticalAlign> {
    let parse = |v: &str| match v.trim().to_ascii_lowercase().as_str() {
        "top" | "baseline" => Some(VerticalAlign::Top),
        "middle" | "center" => Some(VerticalAlign::Center),
        "bottom" => Some(VerticalAlign::Bottom),
        _ => None,
    };
    value_of(css, "vertical-align")
        .and_then(parse)
        .or_else(|| raw_attr(body, "valign").and_then(parse))
}

/// The least height of a row, or its exact one.
fn declared_height(body: &str, css: &str) -> Option<RowHeight> {
    let twips = value_of(css, "height")
        .and_then(css_length_to_twips)
        .or_else(|| raw_attr(body, "height").and_then(css_length_to_twips))
        .filter(|tw| *tw > 0)?
        .min(MAX_POINT_FIELD_TWIPS);
    let exact = value_of(css, "mso-height-rule").is_some_and(|v| v.eq_ignore_ascii_case("exactly"));
    Some(if exact {
        RowHeight::Exact { twips }
    } else {
        RowHeight::AtLeast { twips }
    })
}

/// Where a table stands: its own `align`, automatic margins, or the
/// `<div align="…">` around it. `None`: at its leading edge.
fn declared_side(body: &str, css: &str, around: Option<CssAlign>, rtl: bool) -> Option<Alignment> {
    let auto = |v: &str| v.eq_ignore_ascii_case("auto");
    let (mut left, mut right) = (false, false);
    for (name, v) in declarations(css) {
        match name.as_ref() {
            "margin" => {
                let [_, r, _, l] = four(v);
                (left, right) = (l.is_some_and(auto), r.is_some_and(auto));
            }
            "margin-left" => left = auto(v),
            "margin-right" => right = auto(v),
            _ => {}
        }
    }
    let margins = match (left, right) {
        (true, true) => Some(CssAlign::Center),
        (true, false) => Some(CssAlign::Right),
        (false, true) => Some(CssAlign::Left),
        (false, false) => None,
    };
    let own = raw_attr(body, "align").and_then(CssAlign::parse);
    match own.or(margins).or(around)? {
        CssAlign::Center => Some(Alignment::Center),
        CssAlign::Left if rtl => Some(Alignment::End),
        CssAlign::Right if !rtl => Some(Alignment::End),
        _ => None,
    }
}

/// CSS `padding` in twips: top, right, bottom, left.
fn declared_padding(css: &str) -> [Option<i32>; 4] {
    let mut sides = [None; 4];
    for (name, v) in declarations(css) {
        match name.as_ref() {
            "padding" => sides = lengths(four(v)),
            "padding-top" => sides[0] = css_length_to_twips(v),
            "padding-right" => sides[1] = css_length_to_twips(v),
            "padding-bottom" => sides[2] = css_length_to_twips(v),
            "padding-left" => sides[3] = css_length_to_twips(v),
            /* Excel: the padding is for browsers. */
            "mso-ignore" if v.contains("padding") => return [None; 4],
            _ => {}
        }
    }
    sides.map(|side| side.map(|tw| tw.min(MAX_POINT_FIELD_TWIPS)))
}

fn lengths(sides: [Option<&str>; 4]) -> [Option<i32>; 4] {
    sides.map(|v| v.and_then(css_length_to_twips))
}

/// Whether a cell with `margins` has the room it is `given` anyway, to a
/// twip: CSS rounds.
fn same_room(margins: CellMargins, given: ResolvedCellMargins) -> bool {
    let own = margins.over(given.into()).resolved();
    let near = |a: i32, b: i32| (a - b).abs() <= 1;
    near(own.top_twips, given.top_twips)
        && near(own.left_twips, given.left_twips)
        && near(own.bottom_twips, given.bottom_twips)
        && near(own.right_twips, given.right_twips)
}

/// How far from its leading edge a table stands.
fn declared_indent(css: &str, rtl: bool) -> i32 {
    let side = if rtl { "margin-right" } else { "margin-left" };
    let mut indent = 0;
    for (name, v) in declarations(css) {
        let v = match name.as_ref() {
            "margin" => four(v)[if rtl { 1 } else { 3 }],
            n if n == side => Some(v),
            _ => continue,
        };
        indent = v.and_then(css_length_to_twips).unwrap_or(0);
    }
    indent.clamp(-MAX_POINT_FIELD_TWIPS, MAX_POINT_FIELD_TWIPS)
}

fn cell_margins([top, right, bottom, left]: [Option<i32>; 4]) -> CellMargins {
    CellMargins {
        top_twips: top,
        left_twips: left,
        bottom_twips: bottom,
        right_twips: right,
    }
}

/// The values of a CSS shorthand for the four sides: top, right, bottom,
/// left.
pub(crate) fn four(v: &str) -> [Option<&str>; 4] {
    let mut words = crate::html::css_tokens(v);
    let top = words.next();
    let right = words.next().or(top);
    let bottom = words.next().or(top);
    let left = words.next().or(right);
    [top, right, bottom, left]
}

/* ---- borders ------------------------------------------------------------ */

/// One edge while its declarations are read.
#[derive(Clone, Debug, Default)]
struct Edge {
    style: Option<BorderStyle>,
    /// In eighths of a point.
    width: Option<f32>,
    color: Option<[u8; 4]>,
    /// `hidden`: no line here whatever the table around it has.
    hidden: bool,
}

/// What CSS declares for the borders of a table or a cell: top, right,
/// bottom, left.
#[derive(Clone, Debug, Default)]
struct Edges {
    edges: [Edge; 4],
    /// The border Word writes for itself (`mso-border-alt`): the web's width
    /// is rounded up to what a browser can draw.
    word: [Option<Edge>; 4],
    /// Issue #988 — the lines across a cell, down and up from the left: CSS
    /// has none, Word and Excel write their own.
    across: [Option<Edge>; 2],
    said: bool,
}

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

impl Edges {
    /// What `border="1"` draws around a cell.
    fn thin() -> Self {
        let edge = Edge {
            style: Some(BorderStyle::Single),
            width: Some(6.0),
            ..Edge::default()
        };
        Edges {
            edges: std::array::from_fn(|_| edge.clone()),
            said: true,
            ..Edges::default()
        }
    }

    fn read(css: &str) -> Self {
        let mut out = Edges::default();
        for (name, v) in declarations(css) {
            if let Some(way) = name.strip_prefix("mso-diagonal-") {
                match way {
                    "down" => out.across[0] = Some(Edge::shorthand(v)),
                    "up" => out.across[1] = Some(Edge::shorthand(v)),
                    _ => {}
                }
                continue;
            }
            let (word, rest) = match name.strip_prefix("mso-border") {
                Some(rest) => match rest.strip_suffix("-alt") {
                    Some(side) => (true, side),
                    None => continue,
                },
                None => match name.strip_prefix("border") {
                    Some(rest) => (false, rest),
                    None => continue,
                },
            };
            let rest = rest.strip_prefix('-').unwrap_or(rest);
            let (side, part) = match rest.split_once('-') {
                Some((side, part)) => (side, part),
                None if SIDES.contains(&rest) => (rest, ""),
                None => ("", rest),
            };
            let at = SIDES.iter().position(|s| *s == side);
            if word {
                if part.is_empty() {
                    let edge = Edge::shorthand(v);
                    match at {
                        Some(at) => out.word[at] = Some(edge),
                        /* A side of its own says more than all of them. */
                        None => out
                            .word
                            .iter_mut()
                            .filter(|w| w.is_none())
                            .for_each(|w| *w = Some(edge.clone())),
                    }
                }
                continue;
            }
            if !side.is_empty() && at.is_none() {
                continue;
            }
            match part {
                "" => {
                    let edge = Edge::shorthand(v);
                    match at {
                        Some(at) => out.edges[at] = edge,
                        None => out.edges = std::array::from_fn(|_| edge.clone()),
                    }
                }
                "style" | "width" | "color" => {
                    let values = match at {
                        Some(at) => std::array::from_fn(|i| (i == at).then_some(v)),
                        None => four(v),
                    };
                    for (edge, v) in out.edges.iter_mut().zip(values) {
                        if let Some(v) = v {
                            edge.set(v);
                        }
                    }
                }
                _ => continue,
            }
            out.said = true;
        }
        out
    }

    /// Issue #834 — the model's `left` edge of a table is the one its text
    /// begins at, the right one in a right-to-left table.
    fn swap_sides(&mut self, rtl: bool) {
        if rtl {
            self.edges.swap(1, 3);
            self.word.swap(1, 3);
        }
    }

    fn strokes(self) -> Option<CellBorders> {
        let [tl2br, tr2bl] = self.across.map(|edge| edge.and_then(Edge::stroke));
        let mut strokes = self
            .edges
            .into_iter()
            .zip(self.word)
            .map(|(web, word)| word.unwrap_or(web).stroke());
        let mut next = || strokes.next().flatten();
        let (top, right, bottom, left) = (next(), next(), next(), next());
        let borders = CellBorders {
            top,
            right,
            bottom,
            left,
            tl2br,
            tr2bl,
            ..CellBorders::default()
        };
        (borders != CellBorders::default()).then_some(borders)
    }
}

impl Edge {
    /// `solid windowtext 1.0pt`, in any order.
    fn shorthand(v: &str) -> Self {
        let mut edge = Edge::default();
        for word in crate::html::css_tokens(v) {
            edge.set(word);
        }
        edge
    }

    /// One word of a value: a width, a colour or a line.
    fn set(&mut self, word: &str) {
        let lower = word.to_ascii_lowercase();
        let named = match lower.as_str() {
            "thin" => Some(6.0),
            "medium" => Some(18.0),
            "thick" => Some(30.0),
            "0" => Some(0.0),
            _ => css_length_eighths(&lower),
        };
        if let Some(width) = named {
            self.width = Some(width);
        } else if let Some(style) = html_table::line_named(&lower) {
            self.hidden = lower == "hidden";
            self.style = Some(style);
        } else if let Some(color) = css_color_value(word) {
            /* `transparent` / `windowtext` are colours too (issue #781). */
            self.color = color.or(self.color);
        }
    }

    fn stroke(self) -> Option<BorderStroke> {
        if self.hidden {
            return html_table::off();
        }
        let style = self.style.filter(|s| *s != BorderStyle::None)?;
        /* `medium` is what a border without a width has. */
        let eighths = self.width.unwrap_or(18.0);
        if eighths <= 0.0 {
            return None;
        }
        Some(BorderStroke {
            size_eighth_pt: crate::clamp_border_eighth_pt(&style, eighths.round() as u16),
            style,
            color: self.color,
            ..BorderStroke::default()
        })
    }
}

/// Issue #1085 — the lines the declarations `css` draw around a paragraph, on
/// the sides of the page; `None`: they say nothing about any.
pub(crate) fn declared_borders(css: &str) -> Option<CellBorders> {
    let edges = Edges {
        across: [None, None],
        ..Edges::read(css)
    };
    let says = edges.said || edges.word.iter().any(Option::is_some);
    says.then(|| edges.strokes().unwrap_or_default())
}

/// A CSS `border` value as a stroke; `None`: it draws no line.
pub(crate) fn parse_border(v: &str) -> Option<BorderStroke> {
    Edge::shorthand(v).stroke()
}

/// A CSS length with a unit in eighths of a point (`w:sz`).
fn css_length_eighths(v: &str) -> Option<f32> {
    let per_unit = [
        ("px", 6.0),
        ("pt", 8.0),
        ("pc", 96.0),
        ("in", 576.0),
        ("cm", 576.0 / 2.54),
        ("mm", 57.6 / 2.54),
    ];
    let (number, per) = per_unit
        .iter()
        .find_map(|(unit, per)| Some((v.strip_suffix(unit)?, per)))?;
    let n = number.trim().parse::<f32>().ok()? * per;
    (n.is_finite() && n >= 0.0).then(|| n.min(f32::from(u16::MAX)))
}
