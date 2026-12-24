//! Issue #617 — what a table IS beyond its grid, merges and cell text, on
//! the HTML clipboard: its style and look, its own borders, width,
//! alignment, indent, cell margins and direction, its rows' height and
//! flags. A table cut and pasted back is the table, not a grid of its
//! text.
//!
//! Two readers, two spellings:
//!
//! - other applications read CSS. Every cell therefore carries the borders
//!   and shading it PAINTS ([`crate::resolve_table_format`]: its own, else
//!   the table's `<w:tblBorders>` / style's), and the table its width.
//! - our own paste reads `data-nge-table-style`, `data-nge-table`,
//!   `data-nge-row` and `data-nge-cell` — `key:value;` lists of what CSS
//!   cannot say. A cell's list names the borders and the shading it only
//!   `inherited`: where the target has the table's style (or the table
//!   needs none) the paste drops them again, so nothing inherited turns
//!   into direct formatting; where it has not, the painted values stay on
//!   the cells and the table names no style (a dangling id formats
//!   nothing). What a style gives the table, its rows or a cell's margins
//!   (issue #726) travels the same way under `style-…` keys.
//!
//! The lists are clipboard text, so untrusted: every measure is held to
//! the model's bounds, a value that does not parse is ignored.

use crate::html::{border_css, extract_attr, parse_border_shorthand, push_attr, twips_to_css_pt};
use crate::point_bounds::MAX_POINT_FIELD_TWIPS;
use crate::table_style::{CellFormat, TableFormat, fold_table_style, resolve_table_format};
use crate::table_style_props::{StyledRowProps, StyledTableProps, state_cell_margins};
use crate::{
    Alignment, BorderStroke, BorderStyle, CellBorders, CellMargins, CellProperties, CellWidth,
    DocumentTree, GrabBag, RowHeight, RowProperties, Table, TableLayout, TableLook,
    TableProperties, VerticalAlign,
};
use std::borrow::Cow;
use std::collections::HashMap;

/// The lines a cell paints, by name: its four edges and (issue #988) the two
/// across it.
const EDGES: [&str; 6] = ["top", "left", "bottom", "right", "tl2br", "tr2bl"];
/// A table's own borders: its perimeter and the lines between its cells.
const TABLE_EDGES: [&str; 6] = ["top", "left", "bottom", "right", "inside-h", "inside-v"];

fn edge<'b>(b: &'b CellBorders, name: &str) -> &'b Option<BorderStroke> {
    match name {
        "top" => &b.top,
        "left" => &b.left,
        "bottom" => &b.bottom,
        "right" => &b.right,
        "tl2br" => &b.tl2br,
        "tr2bl" => &b.tr2bl,
        "inside-h" => &b.inside_h,
        _ => &b.inside_v,
    }
}

fn edge_mut<'b>(b: &'b mut CellBorders, name: &str) -> &'b mut Option<BorderStroke> {
    match name {
        "top" => &mut b.top,
        "left" => &mut b.left,
        "bottom" => &mut b.bottom,
        "right" => &mut b.right,
        "tl2br" => &mut b.tl2br,
        "tr2bl" => &mut b.tr2bl,
        "inside-h" => &mut b.inside_h,
        _ => &mut b.inside_v,
    }
}

/// A `key:value;…` attribute value being written.
#[derive(Default)]
struct List(String);

impl List {
    fn push(&mut self, key: &str, value: &str) {
        self.0.push_str(key);
        self.0.push(':');
        self.0.push_str(value);
        self.0.push(';');
    }

    /// The line styles of `b`'s edges CSS has no name for (`triple`,
    /// `wave`, …), by their `ST_Border` token.
    fn push_lines(&mut self, b: &CellBorders, edges: &[&str]) {
        for name in edges {
            if let Some(s) = edge(b, name)
                && let BorderStyle::Other(_) = s.style
                && s.style.token().bytes().all(|c| c.is_ascii_alphanumeric())
            {
                self.push(&format!("line-{name}"), s.style.token());
            }
        }
    }

    fn push_margins(&mut self, prefix: &str, m: &CellMargins) {
        let side = |v: Option<i32>| v.map_or("-".to_string(), |v| v.to_string());
        self.push(
            &format!("{prefix}margins"),
            &[m.top_twips, m.left_twips, m.bottom_twips, m.right_twips]
                .map(side)
                .join(" "),
        );
    }

    fn write(self, attr: &str, out: &mut String) {
        if !self.0.is_empty() {
            push_attr(out, attr, &self.0);
        }
    }
}

/// The `(key, value)` pairs of a list attribute.
fn entries(list: &str) -> impl Iterator<Item = (&str, &str)> {
    list.split(';')
        .filter_map(|e| e.split_once(':'))
        .map(|(k, v)| (k.trim(), v.trim()))
}

fn width_value(w: CellWidth) -> String {
    match w {
        CellWidth::Dxa(t) => format!("dxa {t}"),
        CellWidth::Pct(p) => format!("pct {p}"),
        CellWidth::Auto => "auto".into(),
        CellWidth::Nil => "nil".into(),
    }
}

fn twips(v: &str) -> Option<i32> {
    Some(
        v.trim()
            .parse::<i32>()
            .ok()?
            .clamp(0, MAX_POINT_FIELD_TWIPS),
    )
}

fn read_width(v: &str) -> Option<CellWidth> {
    match v.split_once(' ') {
        Some(("dxa", t)) => twips(t).map(CellWidth::Dxa),
        Some(("pct", p)) => p.trim().parse().ok().map(CellWidth::Pct),
        None if v == "auto" => Some(CellWidth::Auto),
        None if v == "nil" => Some(CellWidth::Nil),
        _ => None,
    }
}

fn read_margins(v: &str) -> CellMargins {
    let mut sides = v.split_ascii_whitespace().map(twips);
    let mut next = || sides.next().flatten();
    CellMargins {
        top_twips: next(),
        left_twips: next(),
        bottom_twips: next(),
        right_twips: next(),
    }
}

/// `line-<edge>:<token>` — put the line style CSS could not name back on
/// the stroke the CSS gave that edge.
fn read_line(b: &mut CellBorders, key: &str, token: &str) {
    if let Some(name) = key.strip_prefix("line-")
        && (TABLE_EDGES.contains(&name) || EDGES.contains(&name))
        && let Some(stroke) = edge_mut(b, name)
    {
        stroke.style = BorderStyle::from_token(token);
    }
}

/* ---- writing ----------------------------------------------------------- */

/// How the lines of a table's cells meet: they abut without doubling,
/// Word's default. Cells that stand `spacing` twips apart (issue #877,
/// [`TableFormat::spacing`]) are what CSS calls separate; two of them have
/// the space of both between them.
pub fn table_lines_css(spacing: i32) -> String {
    if spacing > 0 {
        format!(
            "border-collapse:separate;border-spacing:{};",
            twips_to_css_pt(spacing.saturating_mul(2))
        )
    } else {
        String::from("border-collapse:collapse;")
    }
}

/// `style-…`: what only its style gives a table, a row or a cell. A paste
/// that inherits it again leaves it alone, any other states it.
const STYLED: &str = "style-";

fn align_token(a: Alignment) -> &'static str {
    match a {
        Alignment::Start => "start",
        Alignment::End => "end",
        Alignment::Center => "center",
        Alignment::Justify => "justify",
    }
}

fn read_align(v: &str) -> Option<Alignment> {
    match v {
        "start" => Some(Alignment::Start),
        "end" => Some(Alignment::End),
        "center" => Some(Alignment::Center),
        "justify" => Some(Alignment::Justify),
        _ => None,
    }
}

fn layout_token(l: TableLayout) -> &'static str {
    match l {
        TableLayout::Fixed => "fixed",
        TableLayout::Autofit => "autofit",
    }
}

fn read_layout(v: &str) -> Option<TableLayout> {
    match v {
        "fixed" => Some(TableLayout::Fixed),
        "autofit" => Some(TableLayout::Autofit),
        _ => None,
    }
}

fn read_indent(v: &str) -> Option<i32> {
    let twips = v.parse::<i32>().ok()?;
    Some(twips.clamp(-MAX_POINT_FIELD_TWIPS, MAX_POINT_FIELD_TWIPS))
}

fn height_token(h: RowHeight) -> String {
    match h {
        RowHeight::Auto => "auto 0".into(),
        RowHeight::AtLeast { twips } => format!("atLeast {twips}"),
        RowHeight::Exact { twips } => format!("exact {twips}"),
    }
}

fn read_height(v: &str) -> Option<RowHeight> {
    let (rule, tw) = v.split_once(' ')?;
    let twips = twips(tw)?;
    match rule {
        "auto" => Some(RowHeight::Auto),
        "atLeast" => Some(RowHeight::AtLeast { twips }),
        "exact" => Some(RowHeight::Exact { twips }),
        _ => None,
    }
}

impl List {
    /// What a table states (`prefix` empty) or its style gives it.
    fn push_table(&mut self, prefix: &str, p: &StyledTableProps) {
        let mut push = |key: &str, value: Option<String>| {
            if let Some(v) = value {
                self.push(&format!("{prefix}{key}"), &v);
            }
        };
        push("align", p.alignment.map(|a| align_token(a).to_owned()));
        push("indent", p.indent_twips.map(|t| t.to_string()));
        push("layout", p.layout.map(|l| layout_token(l).to_owned()));
        push("spacing", p.cell_spacing.map(width_value));
        if p.cell_margins != CellMargins::default() {
            self.push_margins(prefix, &p.cell_margins);
        }
    }

    fn push_row(&mut self, prefix: &str, p: &StyledRowProps) {
        let mut push = |key: &str, value: Option<String>| {
            if let Some(v) = value {
                self.push(&format!("{prefix}{key}"), &v);
            }
        };
        let flag = |on: bool| u8::from(on).to_string();
        push("height", p.height.map(height_token));
        push("header", p.header.map(flag));
        push("cant-split", p.cant_split.map(flag));
    }
}

/// Read one entry of [`List::push_table`]; `false` when it is another one.
fn read_table_entry(p: &mut StyledTableProps, key: &str, value: &str) -> bool {
    match key {
        "align" => p.alignment = read_align(value),
        "indent" => p.indent_twips = read_indent(value),
        "layout" => p.layout = read_layout(value),
        "spacing" => p.cell_spacing = read_width(value),
        "margins" => p.cell_margins = read_margins(value),
        _ => return false,
    }
    true
}

/// Read one entry of [`List::push_row`].
fn read_row_entry(p: &mut StyledRowProps, key: &str, value: &str) {
    match key {
        "height" => p.height = read_height(value),
        "header" => p.header = Some(value == "1"),
        "cant-split" => p.cant_split = Some(value == "1"),
        _ => {}
    }
}

/// The attributes of `t`'s `<table>` tag, `dir` first: the direction the
/// table HAS in `source`, its style's included (issue #786).
pub(crate) fn push_table_attrs(
    t: &Table,
    source: Option<&DocumentTree>,
    painted: Option<&PaintedTable>,
    out: &mut String,
) {
    let p = &t.props;
    let rtl = source.map_or(p.bidi_visual, |d| d.table_is_bidi_visual(t));
    if rtl {
        out.push_str(" dir=\"rtl\"");
    }
    let format = painted.map(|t| &t.painted);
    /* What only the style gives the table. */
    let own = p.own_styled();
    let styled = format.map_or_else(StyledTableProps::default, |f| f.props.beside(own));
    let mut css = table_lines_css(format.map_or(0, |f| f.spacing(0)));
    /* The cells' own lines carry the table's where they share them. */
    if let Some(format) = format.filter(|f| f.is_spaced()) {
        for name in ["top", "left", "bottom", "right"] {
            if let Some(stroke) = edge(&format.frame, name) {
                css.push_str(&format!("border-{name}:{};", border_css(stroke)));
            }
        }
    }
    match p.width {
        Some(CellWidth::Dxa(w)) => css.push_str(&format!("width:{};", twips_to_css_pt(w))),
        Some(CellWidth::Pct(w)) => css.push_str(&format!("width:{}%;", f32::from(w) / 50.0)),
        Some(CellWidth::Auto | CellWidth::Nil) | None => {}
    }
    let shown = own.over(styled);
    if shown.layout == Some(TableLayout::Fixed) {
        css.push_str("table-layout:fixed;");
    }
    if shown.alignment == Some(Alignment::Center) {
        css.push_str("margin-left:auto;margin-right:auto;");
    }
    push_attr(out, "style", &css);

    if let Some(id) = &p.table_style_id {
        push_attr(out, "data-nge-table-style", id);
    }
    let mut list = List::default();
    if let Some(look) = p.look {
        list.push("look", &format!("{:04x}", look.to_bits()));
    }
    if let Some(w) = p.width {
        list.push("width", &width_value(w));
    }
    list.push_table("", &own);
    list.push_table(STYLED, &styled);
    if p.bidi_visual_off && !rtl {
        /* The style comes back with the table; so must the override of
        its direction, or a left-to-right table pastes mirrored. */
        list.push("bidi", "off");
    }
    if let Some(b) = &p.borders {
        for name in TABLE_EDGES {
            if let Some(stroke) = edge(b, name) {
                list.push(&format!("border-{name}"), &border_css(stroke));
            }
        }
        list.push_lines(b, &TABLE_EDGES);
    }
    list.write("data-nge-table", out);
}

/// The attributes of the `<tr>` tag of the table's row `row`.
pub(crate) fn push_row_attrs(
    p: &RowProperties,
    table: Option<&PaintedTable>,
    row: usize,
    out: &mut String,
) {
    let mut list = List::default();
    let own = p.own_styled();
    let shown = table.map_or_else(|| own.resolved(), |t| t.painted.row(row));
    if let Some(RowHeight::AtLeast { twips } | RowHeight::Exact { twips }) = shown.height {
        push_attr(out, "style", &format!("height:{};", twips_to_css_pt(twips)));
    }
    list.push_row("", &own);
    list.push_row(STYLED, &shown.beside(own));
    if let Some(s) = p.cell_spacing {
        list.push("spacing", &width_value(s));
    }
    list.write("data-nge-row", out);
}

/// Issue #986 — the columns a row skips. HTML has no such thing: a reader
/// that counts cells needs one there, so it is an empty cell without lines,
/// marked as Word's own HTML marks it. The paste reads the mark back
/// ([`is_skipped_columns`]).
pub fn push_skipped_columns(columns: u8, out: &mut String) {
    if columns == 0 {
        return;
    }
    out.push_str("<td");
    if columns > 1 {
        push_attr(out, "colspan", &columns.to_string());
    }
    push_attr(
        out,
        "style",
        &format!("border:none;{PLACEHOLDER}:placeholder"),
    );
    out.push_str("></td>");
}

const PLACEHOLDER: &str = "mso-cell-special";

/// Whether a `<td>` with these attributes only stands for skipped columns.
pub(crate) fn is_skipped_columns(tag_body: &str) -> bool {
    extract_attr(tag_body, "style").is_some_and(|css| {
        css.split(';')
            .filter_map(|d| d.split_once(':'))
            .any(|(k, v)| {
                k.trim().eq_ignore_ascii_case(PLACEHOLDER)
                    && v.trim().eq_ignore_ascii_case("placeholder")
            })
    })
}

/// What `t`'s cells paint in the document they are copied from.
pub(crate) struct PaintedTable {
    painted: TableFormat,
    /// The same without the document's DEFAULT table style, for a table
    /// that names none: another document's default is another style, so
    /// what only it paints is no inheritance a paste could rely on.
    unstyled: Option<TableFormat>,
}

impl PaintedTable {
    pub(crate) fn new(t: &Table, source: &DocumentTree) -> Self {
        Self {
            painted: source.table_format(t),
            unstyled: t
                .props
                .table_style_id
                .is_none()
                .then(|| resolve_table_format(t, &HashMap::new())),
        }
    }

    fn cell(&self, row: usize, cell: usize) -> Option<(&CellFormat, &CellFormat)> {
        let painted = self.painted.cell(row, cell)?;
        let inherits = match &self.unstyled {
            Some(t) => t.cell(row, cell)?,
            None => painted,
        };
        Some((painted, inherits))
    }
}

/// `p` as the cell at `(row, cell)` paints — for the CSS — and the
/// `data-nge-cell` list telling its own values from the inherited ones.
pub(crate) fn painted_cell<'p>(
    p: &'p CellProperties,
    table: Option<&PaintedTable>,
    (row, cell): (usize, usize),
) -> (Cow<'p, CellProperties>, CellList) {
    let mut shown = Cow::Borrowed(p);
    let mut list = List::default();
    if let Some((painted, inherits)) = table.and_then(|t| t.cell(row, cell)) {
        let own = p.borders.clone().unwrap_or_default();
        let mut borders = own.clone();
        let mut inherited: Vec<&str> = Vec::new();
        for name in EDGES {
            if edge(&own, name).is_some() {
                continue;
            }
            let stroke = edge(&painted.borders, name);
            if stroke
                .as_ref()
                .is_some_and(|s| s.style != BorderStyle::None)
            {
                *edge_mut(&mut borders, name) = stroke.clone();
                if edge(&inherits.borders, name) == stroke {
                    inherited.push(name);
                }
            }
        }
        if borders != own {
            shown.to_mut().borders = Some(borders);
        }
        if p.shading.is_none() && painted.shading.is_some() {
            shown.to_mut().shading = painted.shading;
            if inherits.shading == painted.shading {
                inherited.push("shading");
            }
        }
        let v_align = p.own_v_align();
        if v_align.is_none() && painted.v_align != VerticalAlign::Top {
            shown.to_mut().v_align = painted.v_align;
            inherited.push("valign");
        }
        if v_align == Some(VerticalAlign::Top) {
            list.push("valign", "top");
        }
        if !inherited.is_empty() {
            list.push("inherited", &inherited.join(" "));
        }
        /* What the style says of these cells, not of the table. */
        let own = p.cell_margins.unwrap_or_default();
        let of_table =
            own.over(table.map_or_else(CellMargins::default, |t| t.painted.props.cell_margins));
        if painted.margins != of_table.resolved() {
            list.push_margins(STYLED, &painted.margins.into());
        }
    }
    if let Some(b) = &shown.borders {
        let off: Vec<&str> = EDGES
            .into_iter()
            .filter(|name| {
                edge(b, name)
                    .as_ref()
                    .is_some_and(|s| s.style == BorderStyle::None)
            })
            .collect();
        if !off.is_empty() {
            list.push("off", &off.join(" "));
        }
        list.push_lines(b, &EDGES);
    }
    if let Some(m) = &p.cell_margins {
        list.push_margins("", m);
    }
    if let Some(w) = p.width.filter(|w| !matches!(w, CellWidth::Dxa(_))) {
        list.push("width", &width_value(w));
    }
    (shown, CellList(list))
}

/// A cell's `data-nge-cell` list, written after its other attributes.
pub(crate) struct CellList(List);

impl CellList {
    pub(crate) fn write(self, out: &mut String) {
        self.0.write("data-nge-cell", out);
    }
}

/* ---- reading ----------------------------------------------------------- */

/// Read a pasted table's own attributes (`style` its
/// `data-nge-table-style`, `list` its `data-nge-table`) into `props`.
/// `true` when the table inherits in `target` what it inherited where it
/// was copied: its style is defined there, or it names none.
pub(crate) fn read_table_attrs(
    style: Option<String>,
    list: Option<&str>,
    target: Option<&DocumentTree>,
    props: &mut TableProperties,
) -> bool {
    let known = style
        .as_ref()
        .is_none_or(|id| target.is_some_and(|d| d.table_styles.contains_key(id)));
    if known {
        props.table_style_id = style;
    }
    let mut borders = CellBorders::default();
    let mut own = StyledTableProps::default();
    let mut styled = StyledTableProps::default();
    for (key, value) in entries(list.unwrap_or_default()) {
        if read_table_entry(&mut own, key, value) {
            continue;
        }
        if let Some(key) = key.strip_prefix(STYLED) {
            read_table_entry(&mut styled, key, value);
            continue;
        }
        match key {
            "look" => {
                if let Ok(bits) = u16::from_str_radix(value, 16) {
                    let look = TableLook::from_bits(bits);
                    props.look = Some(look);
                    /* `<w:tblLook>` is written from the grab bag. */
                    GrabBag::push_into(&mut props.grab_bag, look.to_ooxml());
                }
            }
            "width" => props.width = read_width(value),
            "bidi" if value == "off" => props.bidi_visual_off = !props.bidi_visual,
            _ => match key.strip_prefix("border-") {
                Some(name) if TABLE_EDGES.contains(&name) => {
                    *edge_mut(&mut borders, name) = parse_border_shorthand(value).or_else(off);
                }
                _ => read_line(&mut borders, key, value),
            },
        }
    }
    if borders != CellBorders::default() {
        props.borders = Some(borders);
    }
    /* A table that names no style here (it named none, or one this document
    does not define) goes on looking as it did: what it had from a style it
    states where the document's default table style says otherwise. */
    let no_styles = HashMap::new();
    let styles = target.map_or(&no_styles, |d| &d.table_styles);
    if props.table_style_id.is_none() {
        let here = fold_table_style(styles, None).map(|s| s.props);
        own = own.over(styled.unlike(here.unwrap_or_default()));
    }
    props.state(own);
    if styled.cell_margins == CellMargins::default() {
        /* Nothing says what its cells kept free: a table made here. */
        state_cell_margins(props, styles);
    }
    known
}

/// An edge explicitly without a line (`w:val="nil"`).
fn off() -> Option<BorderStroke> {
    Some(BorderStroke {
        style: BorderStyle::None,
        ..BorderStroke::default()
    })
}

/// Read a pasted row's `data-nge-row` list; `inherits` as for a cell.
pub(crate) fn read_row_attrs(list: Option<&str>, inherits: bool) -> RowProperties {
    let mut props = RowProperties::default();
    let mut own = StyledRowProps::default();
    let mut styled = StyledRowProps::default();
    for (key, value) in entries(list.unwrap_or_default()) {
        match key.strip_prefix(STYLED) {
            Some(key) => read_row_entry(&mut styled, key, value),
            None if key == "spacing" => props.cell_spacing = read_width(value),
            None => read_row_entry(&mut own, key, value),
        }
    }
    props.state(if inherits { own } else { own.over(styled) });
    props
}

/// Read a pasted cell's `data-nge-cell` list over the `props` its CSS
/// gave. `inherits` is [`read_table_attrs`]'s answer: the values the cell
/// only inherited are dropped where the table inherits them again.
pub(crate) fn read_cell_attrs(list: &str, inherits: bool, props: &mut CellProperties) {
    let mut borders = props.borders.take().unwrap_or_default();
    let (mut margins, mut styled) = (None, None);
    for (key, value) in entries(list) {
        match key {
            "inherited" if inherits => {
                for name in value.split_ascii_whitespace() {
                    if name == "shading" {
                        props.shading = None;
                    } else if name == "valign" {
                        props.v_align = VerticalAlign::Top;
                    } else if EDGES.contains(&name) {
                        *edge_mut(&mut borders, name) = None;
                    }
                }
            }
            "off" => {
                for name in value.split_ascii_whitespace() {
                    if EDGES.contains(&name) {
                        *edge_mut(&mut borders, name) = off();
                    }
                }
            }
            "valign" => props.v_align_top = inherits,
            "margins" => margins = Some(read_margins(value)),
            "style-margins" if !inherits => styled = Some(read_margins(value)),
            "width" => props.width = read_width(value).or(props.width),
            _ => read_line(&mut borders, key, value),
        }
    }
    props.cell_margins = margins.or(styled);
    if borders != CellBorders::default() {
        props.borders = Some(borders);
    }
}
