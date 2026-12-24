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

use crate::border_line::BorderLine;
use crate::html::{color_to_hex, push_attr, twips_to_css_pt};
use crate::html_cell_text::CellText;
use crate::html_grid::parse_border;
use crate::point_bounds::MAX_POINT_FIELD_TWIPS;
use crate::table_style::{CellFormat, TableFormat, resolve_table_format};
use crate::{
    Alignment, Block, BorderStroke, BorderStyle, CellBorders, CellMargins, CellProperties,
    CellWidth, DocumentTree, GrabBag, ResolvedCellMargins, RowHeight, RowProperties, Table,
    TableLayout, TableLook, TableProperties, VerticalAlign,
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

/* ---- the look of a cell, in CSS ---------------------------------------- */

/// The CSS name of a line; what CSS has no name for is the nearest it has.
fn css_line(style: &BorderStyle) -> &'static str {
    match style.line() {
        BorderLine::None => "none",
        BorderLine::Double
        | BorderLine::Triple
        | BorderLine::ThinThick(_)
        | BorderLine::ThickThin(_)
        | BorderLine::ThinThickThin(_)
        | BorderLine::DoubleWave => "double",
        BorderLine::Dotted => "dotted",
        BorderLine::Dashed
        | BorderLine::DashSmallGap
        | BorderLine::DotDash
        | BorderLine::DotDotDash
        | BorderLine::DashDotStroked => "dashed",
        BorderLine::ThreeDEmboss => "ridge",
        BorderLine::ThreeDEngrave => "groove",
        BorderLine::Outset => "outset",
        BorderLine::Inset => "inset",
        BorderLine::Single | BorderLine::Thick | BorderLine::Wave | BorderLine::Art => "solid",
    }
}

/// Word's CSS name of a line only Word has: `thin-thick-small-gap`.
fn word_line(style: &BorderStyle) -> Option<String> {
    let BorderStyle::Other(token) = style else {
        return None;
    };
    let token = BorderLine::canonical_token(token)?;
    let mut name = String::with_capacity(token.len() + 4);
    for c in token.chars() {
        if c.is_ascii_uppercase() {
            name.push('-');
        }
        name.push(c.to_ascii_lowercase());
    }
    Some(name)
}

/// The line a CSS or a Word name stands for; `None`: it is no such name.
pub(crate) fn line_named(name: &str) -> Option<BorderStyle> {
    let name = name.to_ascii_lowercase();
    let token = match name.as_str() {
        "solid" => return Some(BorderStyle::Single),
        "none" | "hidden" => return Some(BorderStyle::None),
        "ridge" => "threeDEmboss".into(),
        "groove" => "threeDEngrave".into(),
        _ => name.replace('-', ""),
    };
    BorderLine::canonical_token(&token).map(BorderStyle::from_token)
}

/// A stroke as the value of a CSS border, `word`: with Word's name for its
/// line where it has one. Read back by [`parse_border`].
fn border_css(stroke: &BorderStroke, word: bool) -> String {
    let own = word.then(|| word_line(&stroke.style)).flatten();
    let line = own.as_deref().unwrap_or(css_line(&stroke.style));
    if line == "none" {
        return line.to_owned();
    }
    /* A sixth of a pixel is an eighth of a point. */
    let px = f32::from(stroke.size_eighth_pt) / 6.0;
    let color = color_to_hex(stroke.color.unwrap_or([0, 0, 0, 255]));
    format!("{px}px {line} {color}")
}

/// What a cell looks like: the ONE writer of the clipboard's and the exported
/// file's cells. `p` is the cell as it paints, `margins` its table's.
///
/// Issue #834 — the model's left and right edges are where the text of a row
/// begins and ends; CSS names the sides of the page. `rtl`: the columns of
/// the table run from the right.
fn push_cell_css(p: &CellProperties, margins: &CellMargins, rtl: bool, css: &mut String) {
    if let Some(shade) = p.shading {
        css.push_str(&format!("background-color:{};", color_to_hex(shade)));
    }
    let (start, end) = if rtl {
        ("right", "left")
    } else {
        ("left", "right")
    };
    if let Some(b) = &p.borders {
        for (stroke, side) in [
            (&b.top, "top"),
            (&b.left, start),
            (&b.bottom, "bottom"),
            (&b.right, end),
        ] {
            let Some(stroke) = stroke else { continue };
            css.push_str(&format!("border-{side}:{};", border_css(stroke, false)));
            if word_line(&stroke.style).is_some() {
                let own = border_css(stroke, true);
                css.push_str(&format!("mso-border-{side}-alt:{own};"));
            }
        }
    }
    css.push_str(match p.v_align {
        VerticalAlign::Top => "vertical-align:top;",
        VerticalAlign::Center => "vertical-align:middle;",
        VerticalAlign::Bottom => "vertical-align:bottom;",
    });
    let room = CellMargins::resolve_edges(p.cell_margins.as_ref(), margins);
    css.push_str(&format!("padding:{};", padding_css(room, rtl)));
    if let Some(CellWidth::Dxa(tw)) = p.width {
        css.push_str(&format!("width:{};", twips_to_css_pt(tw)));
    }
}

/// `top right bottom left`.
fn padding_css(room: ResolvedCellMargins, rtl: bool) -> String {
    let (mut right, mut left) = (room.right_twips, room.left_twips);
    if rtl {
        std::mem::swap(&mut right, &mut left);
    }
    [room.top_twips, right, room.bottom_twips, left]
        .map(|tw| twips_to_css_pt(tw.max(0)))
        .join(" ")
}

/// Where a table stands, and how wide it is. `rtl`: its columns run from the
/// right; `around`: so does the text around it.
fn push_table_look(p: &TableProperties, rtl: bool, around: bool, out: &mut String) {
    match (rtl, around) {
        (true, _) => out.push_str(" dir=\"rtl\""),
        (false, true) => out.push_str(" dir=\"ltr\""),
        (false, false) => {}
    }
    /* What a cell says about its padding is all there is. */
    out.push_str(" cellspacing=\"0\" cellpadding=\"0\"");
    if p.alignment == Some(Alignment::Center) {
        out.push_str(" align=\"center\"");
    }
    /* Collapsed borders: cell borders abut without doubling, Word's
    default. */
    let mut css = String::from("border-collapse:collapse;");
    match p.width {
        Some(CellWidth::Dxa(w)) => css.push_str(&format!("width:{};", twips_to_css_pt(w))),
        Some(CellWidth::Pct(w)) => css.push_str(&format!("width:{}%;", f32::from(w) / 50.0)),
        Some(CellWidth::Auto | CellWidth::Nil) | None => {}
    }
    if p.layout == TableLayout::Fixed {
        css.push_str("table-layout:fixed;");
    }
    let (start, end) = if rtl {
        ("right", "left")
    } else {
        ("left", "right")
    };
    match p.alignment {
        Some(Alignment::Center) => css.push_str("margin-left:auto;margin-right:auto;"),
        Some(Alignment::End) => css.push_str(&format!("margin-{start}:auto;margin-{end}:0;")),
        _ if p.indent_twips != 0 => {
            css.push_str(&format!(
                "margin-{start}:{};",
                twips_to_css_pt(p.indent_twips)
            ));
        }
        _ => {}
    }
    let room = CellMargins::resolve_edges(None, &p.cell_margins);
    css.push_str(&format!("mso-padding-alt:{};", padding_css(room, rtl)));
    push_attr(out, "style", &css);
}

/// The leading rows a table repeats on every page, where HTML can say so: in
/// a `<thead>`, which no merged cell leaves. `spans` are the table's
/// ([`Table::row_spans`]).
fn header_rows(t: &Table, spans: &[Vec<u32>]) -> usize {
    let rows = t.rows.iter().take_while(|row| row.props.header).count();
    let inside = |r: usize| spans[r].iter().all(|&n| r + n as usize <= rows);
    if rows < t.rows.len() && (0..rows).all(inside) {
        rows
    } else {
        0
    }
}

/* ---- writing ----------------------------------------------------------- */

/// How a table is written ([`push_table`]).
#[derive(Clone, Copy)]
pub struct TableHtml<'d> {
    /// The document it is in: a cell looks as its styles say.
    pub doc: Option<&'d DocumentTree>,
    /// The text around it runs from the right.
    pub around: bool,
    /// With what only our own paste reads.
    pub lists: bool,
}

/// What stands in a cell.
pub struct CellContent<'t> {
    pub blocks: &'t [Block],
    /// What the table's style gives its text (issue #836).
    pub text: Option<CellText>,
    /// The columns run from the right.
    pub rtl: bool,
    /// The colour behind it, where the cell has one.
    pub shading: Option<[u8; 4]>,
}

/// Write `t`: the ONE table writer of the clipboard and of an exported file.
///
/// Issue #716 — its column grid (`<colgroup>`, exact widths) and every merge
/// (`colspan` from `gridSpan`, `rowspan` from a vertical merge:
/// [`Table::row_spans`]; the cells a merge covers are not written, as HTML
/// wants). Issue #617 — each cell carries the borders and shading it PAINTS.
/// `content` writes what is in a cell.
pub fn push_table(
    t: &Table,
    how: TableHtml<'_>,
    content: &mut dyn FnMut(CellContent<'_>, &mut String),
    out: &mut String,
) {
    let rtl = how
        .doc
        .map_or(t.props.bidi_visual, |d| d.table_is_bidi_visual(t));
    let painted = how.doc.map(|d| PaintedTable::new(t, d));
    out.push_str("<table");
    push_table_look(&t.props, rtl, how.around, out);
    if how.lists {
        push_table_list(&t.props, rtl, out);
    }
    out.push('>');
    if !t.grid.is_empty() {
        out.push_str("<colgroup>");
        for tw in &t.grid {
            out.push_str("<col");
            push_attr(out, "style", &format!("width:{}", twips_to_css_pt(*tw)));
            out.push('>');
        }
        out.push_str("</colgroup>");
    }
    let spans = t.row_spans();
    let headers = header_rows(t, &spans);
    if headers > 0 {
        out.push_str("<thead>");
    }
    for (r, (row, row_spans)) in t.rows.iter().zip(&spans).enumerate() {
        out.push_str("<tr");
        push_row_attrs(&row.props, how.lists, out);
        out.push('>');
        for (c, (cell, &rowspan)) in row.cells.iter().zip(row_spans).enumerate() {
            if rowspan == 0 {
                continue;
            }
            out.push_str("<td");
            if cell.props.grid_span > 1 {
                out.push_str(&format!(" colspan=\"{}\"", cell.props.grid_span));
            }
            if rowspan > 1 {
                out.push_str(&format!(" rowspan=\"{rowspan}\""));
            }
            let (shown, list) = painted_cell(&cell.props, painted.as_ref(), (r, c));
            let mut css = String::new();
            push_cell_css(&shown, &t.props.cell_margins, rtl, &mut css);
            push_attr(out, "style", &css);
            if how.lists {
                list.write("data-nge-cell", out);
            }
            out.push('>');
            let inside = CellContent {
                blocks: &cell.blocks,
                text: CellText::new(painted.as_ref().and_then(|p| p.painted.layer(r, c)), t),
                rtl,
                shading: shown.shading.filter(|&[_, _, _, alpha]| alpha != 0),
            };
            content(inside, out);
            out.push_str("</td>");
        }
        out.push_str("</tr>");
        if r + 1 == headers {
            out.push_str("</thead>");
        }
    }
    out.push_str("</table>");
}

/// What the `<table>` tag says of `p` that CSS cannot.
fn push_table_list(p: &TableProperties, rtl: bool, out: &mut String) {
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
    if let Some(b) = &p.borders {
        for name in TABLE_EDGES {
            if let Some(stroke) = edge(b, name) {
                list.push(&format!("border-{name}"), &border_css(stroke, true));
            }
        }
    }
    list.write("data-nge-table", out);
}

/// The attributes of a row's `<tr>` tag.
fn push_row_attrs(p: &RowProperties, lists: bool, out: &mut String) {
    let mut list = List::default();
    let mut css = String::new();
    if let Some(h) = p.height {
        let (rule, tw) = match h {
            RowHeight::Auto => ("auto", None),
            RowHeight::AtLeast { twips } => ("atLeast", Some(twips)),
            RowHeight::Exact { twips } => ("exact", Some(twips)),
        };
        if let Some(tw) = tw {
            css.push_str(&format!("height:{};", twips_to_css_pt(tw)));
        }
        list.push("height", &format!("{rule} {}", tw.unwrap_or(0)));
    }
    if p.header {
        list.push("header", "1");
    }
    if p.cant_split {
        css.push_str("page-break-inside:avoid;");
        list.push("cant-split", "1");
    }
    if !css.is_empty() {
        push_attr(out, "style", &css);
    }
    if lists {
        list.write("data-nge-row", out);
    }
}

/// What `t`'s cells paint in the document they are copied from.
struct PaintedTable {
    painted: TableFormat,
    /// The same without the document's DEFAULT table style, for a table
    /// that names none: another document's default is another style, so
    /// what only it paints is no inheritance a paste could rely on.
    unstyled: Option<TableFormat>,
}

impl PaintedTable {
    fn new(t: &Table, source: &DocumentTree) -> Self {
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
fn painted_cell<'p>(
    p: &'p CellProperties,
    table: Option<&PaintedTable>,
    (row, cell): (usize, usize),
) -> (Cow<'p, CellProperties>, List) {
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
    }
    if let Some(m) = &p.cell_margins {
        list.push_margins(m);
    }
    if let Some(w) = p.width.filter(|w| !matches!(w, CellWidth::Dxa(_))) {
        list.push("width", &width_value(w));
    }
    (shown, list)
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
            _ => {
                if let Some(name) = key.strip_prefix("border-")
                    && TABLE_EDGES.contains(&name)
                {
                    *edge_mut(&mut borders, name) = parse_border(value).or_else(off);
                }
            }
        }
    }
    if borders != CellBorders::default() {
        props.borders = Some(borders);
    }
    known
}

/// An edge explicitly without a line (`w:val="nil"`).
pub(crate) fn off() -> Option<BorderStroke> {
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
            _ => {}
        }
    }
    if borders != CellBorders::default() {
        props.borders = Some(borders);
    }
}
