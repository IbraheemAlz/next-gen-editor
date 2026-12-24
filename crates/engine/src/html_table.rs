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
//!   nothing).
//!
//! The lists are clipboard text, so untrusted: every measure is held to
//! the model's bounds, a value that does not parse is ignored.

use crate::html::{border_css, extract_attr, parse_border_shorthand, push_attr, twips_to_css_pt};
use crate::point_bounds::MAX_POINT_FIELD_TWIPS;
use crate::table_style::{CellFormat, TableFormat, resolve_table_format};
use crate::{
    Alignment, BorderStroke, BorderStyle, CellBorders, CellMargins, CellProperties, CellWidth,
    DocumentTree, GrabBag, RowHeight, RowProperties, Table, TableLayout, TableLook,
    TableProperties,
};
use std::borrow::Cow;
use std::collections::HashMap;

/// The four edges a cell paints, by name.
const EDGES: [&str; 4] = ["top", "left", "bottom", "right"];
/// A table's own borders: its perimeter and the lines between its cells.
const TABLE_EDGES: [&str; 6] = ["top", "left", "bottom", "right", "inside-h", "inside-v"];

fn edge<'b>(b: &'b CellBorders, name: &str) -> &'b Option<BorderStroke> {
    match name {
        "top" => &b.top,
        "left" => &b.left,
        "bottom" => &b.bottom,
        "right" => &b.right,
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

    fn push_margins(&mut self, m: &CellMargins) {
        let side = |v: Option<i32>| v.map_or("-".to_string(), |v| v.to_string());
        self.push(
            "margins",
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
        && TABLE_EDGES.contains(&name)
        && let Some(stroke) = edge_mut(b, name)
    {
        stroke.style = BorderStyle::from_token(token);
    }
}

/* ---- writing ----------------------------------------------------------- */

/// How the lines of a table's cells meet: they abut without doubling,
/// Word's default. Cells that stand apart (issue #877) are what CSS calls
/// separate; two of them have the space of both between them.
pub fn table_lines_css(p: &TableProperties) -> String {
    match p.cell_spacing {
        Some(CellWidth::Dxa(s)) if s > 0 => format!(
            "border-collapse:separate;border-spacing:{};",
            twips_to_css_pt(s.saturating_mul(2))
        ),
        _ => String::from("border-collapse:collapse;"),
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
    let mut css = table_lines_css(p);
    /* The cells' own lines carry the table's where they share them. */
    if let Some(format) = painted.map(|t| &t.painted).filter(|f| f.is_spaced()) {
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
    if p.layout == TableLayout::Fixed {
        css.push_str("table-layout:fixed;");
    }
    if p.alignment == Some(Alignment::Center) {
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
    if let Some(a) = p.alignment {
        list.push(
            "align",
            match a {
                Alignment::Start => "start",
                Alignment::End => "end",
                Alignment::Center => "center",
                Alignment::Justify => "justify",
            },
        );
    }
    if p.indent_twips != 0 {
        list.push("indent", &p.indent_twips.to_string());
    }
    if p.layout == TableLayout::Fixed {
        list.push("layout", "fixed");
    }
    if p.bidi_visual_off && !rtl {
        /* The style comes back with the table; so must the override of
        its direction, or a left-to-right table pastes mirrored. */
        list.push("bidi", "off");
    }
    if p.cell_margins != CellMargins::default() {
        list.push_margins(&p.cell_margins);
    }
    if let Some(s) = p.cell_spacing {
        list.push("spacing", &width_value(s));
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

/// The attributes of a row's `<tr>` tag.
pub(crate) fn push_row_attrs(p: &RowProperties, out: &mut String) {
    let mut list = List::default();
    if let Some(h) = p.height {
        let (rule, tw) = match h {
            RowHeight::Auto => ("auto", None),
            RowHeight::AtLeast { twips } => ("atLeast", Some(twips)),
            RowHeight::Exact { twips } => ("exact", Some(twips)),
        };
        if let Some(tw) = tw {
            push_attr(out, "style", &format!("height:{};", twips_to_css_pt(tw)));
        }
        list.push("height", &format!("{rule} {}", tw.unwrap_or(0)));
    }
    if p.header {
        list.push("header", "1");
    }
    if p.cant_split {
        list.push("cant-split", "1");
    }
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
        if !inherited.is_empty() {
            list.push("inherited", &inherited.join(" "));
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
        list.push_margins(m);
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
    for (key, value) in entries(list.unwrap_or_default()) {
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
            "align" => {
                props.alignment = match value {
                    "start" => Some(Alignment::Start),
                    "end" => Some(Alignment::End),
                    "center" => Some(Alignment::Center),
                    "justify" => Some(Alignment::Justify),
                    _ => None,
                }
            }
            "indent" => {
                props.indent_twips = value
                    .parse::<i32>()
                    .unwrap_or(0)
                    .clamp(-MAX_POINT_FIELD_TWIPS, MAX_POINT_FIELD_TWIPS);
            }
            "layout" if value == "fixed" => props.layout = TableLayout::Fixed,
            "bidi" if value == "off" => props.bidi_visual_off = !props.bidi_visual,
            "margins" => props.cell_margins = read_margins(value),
            "spacing" => props.cell_spacing = read_width(value),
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
    known
}

/// An edge explicitly without a line (`w:val="nil"`).
fn off() -> Option<BorderStroke> {
    Some(BorderStroke {
        style: BorderStyle::None,
        ..BorderStroke::default()
    })
}

/// Read a pasted row's `data-nge-row` list.
pub(crate) fn read_row_attrs(list: Option<&str>) -> RowProperties {
    let mut props = RowProperties::default();
    for (key, value) in entries(list.unwrap_or_default()) {
        match key {
            "height" => {
                props.height = value.split_once(' ').and_then(|(rule, tw)| {
                    let twips = twips(tw)?;
                    match rule {
                        "auto" => Some(RowHeight::Auto),
                        "atLeast" => Some(RowHeight::AtLeast { twips }),
                        "exact" => Some(RowHeight::Exact { twips }),
                        _ => None,
                    }
                });
            }
            "header" => props.header = value == "1",
            "cant-split" => props.cant_split = value == "1",
            "spacing" => props.cell_spacing = read_width(value),
            _ => {}
        }
    }
    props
}

/// Read a pasted cell's `data-nge-cell` list over the `props` its CSS
/// gave. `inherits` is [`read_table_attrs`]'s answer: the values the cell
/// only inherited are dropped where the table inherits them again.
pub(crate) fn read_cell_attrs(list: &str, inherits: bool, props: &mut CellProperties) {
    let mut borders = props.borders.take().unwrap_or_default();
    for (key, value) in entries(list) {
        match key {
            "inherited" if inherits => {
                for name in value.split_ascii_whitespace() {
                    if name == "shading" {
                        props.shading = None;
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
            "margins" => props.cell_margins = Some(read_margins(value)),
            "width" => props.width = read_width(value).or(props.width),
            _ => read_line(&mut borders, key, value),
        }
    }
    if borders != CellBorders::default() {
        props.borders = Some(borders);
    }
}
