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

use crate::border_line::BorderLine;
use crate::html::{color_to_hex, push_attr, twips_to_css_pt};
use crate::html_cell_text::CellText;
use crate::html_css::value_of;
use crate::html_grid::parse_border;
use crate::point_bounds::MAX_POINT_FIELD_TWIPS;
use crate::table_style::{
    CellFormat, TableFormat, TableStyles, fold_table_style, resolve_table_format,
};
use crate::table_style_props::{RowFormat, StyledRowProps, StyledTableProps, state_cell_margins};
use crate::text_ground::NO_COLOR;
use crate::{
    Alignment, Block, BorderStroke, BorderStyle, CellBorders, CellMargins, CellProperties,
    CellTextFlow, CellWidth, DocumentTheme, DocumentTree, GrabBag, ResolvedCellMargins, RowHeight,
    RowProperties, SpanStyle, Table, TableLayout, TableLook, TableProperties, VerticalAlign,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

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
pub(crate) fn entries(list: &str) -> impl Iterator<Item = (&str, &str)> {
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
pub(crate) fn border_css(stroke: &BorderStroke, word: bool) -> String {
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

/// The lines of a cell, or of the frame around cells that stand apart.
///
/// Issue #834 — the model's left and right edges are where the text of a row
/// begins and ends; CSS names the sides of the page. `rtl`: the columns of
/// the table run from the right. The lines across a cell (issue #988) are
/// the page's in both, and have no CSS: Word and Excel write and read their
/// two names.
pub(crate) fn push_lines_css(b: &CellBorders, rtl: bool, css: &mut String) {
    let (start, end) = if rtl {
        ("right", "left")
    } else {
        ("left", "right")
    };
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
    for (stroke, name) in [(&b.tl2br, "down"), (&b.tr2bl, "up")] {
        if let Some(stroke) = stroke {
            let own = border_css(stroke, true);
            css.push_str(&format!("mso-diagonal-{name}:{own};"));
        }
    }
}

/// What a cell looks like: the ONE writer of the clipboard's and the exported
/// file's cells. `p` is the cell as it paints, `room` what it keeps free
/// around its text, `rtl` as for its lines.
fn push_cell_css(p: &CellProperties, room: ResolvedCellMargins, rtl: bool, css: &mut String) {
    if let Some(shade) = p.shading.filter(|c| c[3] != 0) {
        css.push_str(&format!("background-color:{};", color_to_hex(shade)));
    }
    if let Some(b) = &p.borders {
        push_lines_css(b, rtl, css);
    }
    css.push_str(match p.v_align {
        VerticalAlign::Top => "vertical-align:top;",
        VerticalAlign::Center => "vertical-align:middle;",
        VerticalAlign::Bottom => "vertical-align:bottom;",
    });
    p.text.push_css(css);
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

/// Where a table stands, how wide it is and how its cells meet. `format`:
/// what it paints, its style's part included; `rtl`: its columns run from the
/// right; `around`: so does the text around it.
fn push_table_look(
    p: &TableProperties,
    format: Option<&TableFormat>,
    (rtl, around): (bool, bool),
    out: &mut String,
) {
    match (rtl, around) {
        (true, _) => out.push_str(" dir=\"rtl\""),
        (false, true) => out.push_str(" dir=\"ltr\""),
        (false, false) => {}
    }
    /* Cells that stand apart (issue #877) are what CSS calls separate; two of
    them have the space of both between them. */
    let apart = format.map_or(0, |f| f.spacing(0)).saturating_mul(2);
    let px = (apart + 14) / 15;
    /* What a cell says about its padding is all there is. */
    out.push_str(&format!(" cellspacing=\"{px}\" cellpadding=\"0\""));
    let shown = format.map_or_else(|| p.own_styled(), |f| f.props);
    if shown.alignment == Some(Alignment::Center) {
        out.push_str(" align=\"center\"");
    }
    /* Collapsed borders: cell borders abut without doubling, Word's
    default. */
    let mut css = if apart > 0 {
        let space = twips_to_css_pt(apart);
        format!("border-collapse:separate;border-spacing:{space};")
    } else {
        String::from("border-collapse:collapse;")
    };
    /* The cells' own lines carry the table's where they share them. */
    if let Some(format) = format.filter(|f| f.is_spaced()) {
        push_lines_css(&format.frame, rtl, &mut css);
    }
    match p.width {
        Some(CellWidth::Dxa(w)) => css.push_str(&format!("width:{};", twips_to_css_pt(w))),
        Some(CellWidth::Pct(w)) => css.push_str(&format!("width:{}%;", f32::from(w) / 50.0)),
        Some(CellWidth::Auto | CellWidth::Nil) | None => {}
    }
    if shown.layout == Some(TableLayout::Fixed) {
        css.push_str("table-layout:fixed;");
    }
    let (start, end) = if rtl {
        ("right", "left")
    } else {
        ("left", "right")
    };
    match (shown.alignment, shown.indent_twips.unwrap_or(0)) {
        (Some(Alignment::Center), _) => css.push_str("margin-left:auto;margin-right:auto;"),
        (Some(Alignment::End), _) => {
            css.push_str(&format!("margin-{start}:auto;margin-{end}:0;"));
        }
        (_, 0) => {}
        (_, indent) => {
            css.push_str(&format!("margin-{start}:{};", twips_to_css_pt(indent)));
        }
    }
    let room = shown.cell_margins.resolved();
    css.push_str(&format!("mso-padding-alt:{};", padding_css(room, rtl)));
    push_attr(out, "style", &css);
}

/// The leading rows a table repeats on every page, where HTML can say so: in
/// a `<thead>`, which no merged cell leaves. `spans` are the table's
/// ([`Table::row_spans`]).
fn header_rows(t: &Table, format: Option<&TableFormat>, spans: &[Vec<u32>]) -> usize {
    let own = || t.rows.iter().take_while(|row| row.props.header).count();
    let rows = format.map_or_else(own, TableFormat::header_rows);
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
    /// Its row and its cell in the table.
    pub at: (usize, usize),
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
///
/// A table in a cell comes back here, up to [`crate::MAX_TABLE_NESTING`]
/// times on the 1 MiB stack of the wasm worker: what the look of a table and
/// of a cell needs stands in functions of its own, never inlined, so that a
/// level costs only what is needed again behind its cells.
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
    let format = painted.as_ref().map(|p| &p.painted);
    open_table(t, how, format, rtl, out);
    let spans = t.row_spans();
    let headers = header_rows(t, format, &spans);
    if headers > 0 {
        out.push_str("<thead>");
    }
    for (r, (row, row_spans)) in t.rows.iter().zip(&spans).enumerate() {
        out.push_str("<tr");
        push_row_attrs(&row.props, format.map(|f| f.row(r)), how.lists, out);
        out.push('>');
        push_skipped_columns(row.props.grid_before, out);
        for (c, &rowspan) in row_spans.iter().enumerate().take(row.cells.len()) {
            if rowspan == 0 {
                continue;
            }
            let cell = open_cell(
                t,
                (r, c),
                rowspan,
                painted.as_deref(),
                (rtl, how.lists),
                out,
            );
            content(cell, out);
            out.push_str("</td>");
        }
        push_skipped_columns(row.props.grid_after, out);
        out.push_str("</tr>");
        if r + 1 == headers {
            out.push_str("</thead>");
        }
    }
    out.push_str("</table>");
}

/// The start tag of `t` and its column grid. Like [`open_cell`] a function of
/// its own: [`push_table`] is on the stack once for every table a table is in,
/// and holds nothing it does not need behind a cell.
#[inline(never)]
fn open_table(
    t: &Table,
    how: TableHtml<'_>,
    format: Option<&TableFormat>,
    rtl: bool,
    out: &mut String,
) {
    out.push_str("<table");
    push_table_look(&t.props, format, (rtl, how.around), out);
    if how.lists {
        push_table_list(&t.props, format, rtl, out);
    }
    out.push('>');
    /* A fixed grid that does not fit its cells is laid out by them (issue
    #924). */
    let fixed = format.map_or(t.props.layout == TableLayout::Fixed, TableFormat::is_fixed);
    let grid = if fixed {
        t.fixed_columns(crate::DEFAULT_A4_CONTENT_TWIPS)
    } else {
        Cow::Borrowed(&t.grid[..])
    };
    if !grid.is_empty() {
        out.push_str("<colgroup>");
        for tw in grid.iter() {
            out.push_str("<col");
            push_attr(out, "style", &format!("width:{}", twips_to_css_pt(*tw)));
            out.push('>');
        }
        out.push_str("</colgroup>");
    }
}

/// The start tag of the cell `(r, c)` of `t`, and what stands in it.
#[inline(never)]
fn open_cell<'t>(
    t: &'t Table,
    (r, c): (usize, usize),
    rowspan: u32,
    painted: Option<&PaintedTable>,
    (rtl, lists): (bool, bool),
    out: &mut String,
) -> CellContent<'t> {
    let cell = &t.rows[r].cells[c];
    out.push_str("<td");
    if cell.props.grid_span > 1 {
        out.push_str(&format!(" colspan=\"{}\"", cell.props.grid_span));
    }
    if rowspan > 1 {
        out.push_str(&format!(" rowspan=\"{rowspan}\""));
    }
    let (shown, list) = painted_cell(&cell.props, painted, (r, c));
    let own = || {
        let own = cell.props.cell_margins.unwrap_or_default();
        own.over(t.props.cell_margins).resolved()
    };
    let room = painted
        .and_then(|p| p.painted.cell(r, c))
        .map_or_else(own, |f| f.margins);
    let mut css = String::new();
    push_cell_css(&shown, room, rtl, &mut css);
    push_attr(out, "style", &css);
    if lists {
        list.write("data-nge-cell", out);
    }
    out.push('>');
    CellContent {
        blocks: &cell.blocks,
        at: (r, c),
        text: CellText::new(painted.and_then(|p| p.painted.layer(r, c)), t),
        rtl,
        shading: shown.shading.filter(|&[_, _, _, alpha]| alpha != 0),
    }
}

/// `style-…`: what only its style gives a table, a row or a cell. A paste
/// that inherits it again leaves it alone, any other states it.
const STYLED: &str = "style-";

pub(crate) fn align_token(a: Alignment) -> &'static str {
    match a {
        Alignment::Start => "start",
        Alignment::End => "end",
        Alignment::Center => "center",
        Alignment::Justify => "justify",
        Alignment::Distribute => "distribute",
        Alignment::LowKashida => "low-kashida",
        Alignment::MediumKashida => "medium-kashida",
        Alignment::HighKashida => "high-kashida",
    }
}

pub(crate) fn read_align(v: &str) -> Option<Alignment> {
    match v {
        "start" => Some(Alignment::Start),
        "end" => Some(Alignment::End),
        "center" => Some(Alignment::Center),
        "justify" => Some(Alignment::Justify),
        "distribute" => Some(Alignment::Distribute),
        "low-kashida" => Some(Alignment::LowKashida),
        "medium-kashida" => Some(Alignment::MediumKashida),
        "high-kashida" => Some(Alignment::HighKashida),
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

/// What the `<table>` tag says of `p` that CSS cannot.
fn push_table_list(p: &TableProperties, format: Option<&TableFormat>, rtl: bool, out: &mut String) {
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
    let own = p.own_styled();
    list.push_table("", &own);
    if let Some(format) = format {
        list.push_table(STYLED, &format.props.beside(own));
    }
    if p.bidi_visual_off && !rtl {
        /* The style comes back with the table; so must the override of
        its direction, or a left-to-right table pastes mirrored. */
        list.push("bidi", "off");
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

/// The attributes of a row's `<tr>` tag; `shown`: what the row has, its
/// table's style included.
#[inline(never)]
fn push_row_attrs(p: &RowProperties, shown: Option<RowFormat>, lists: bool, out: &mut String) {
    let own = p.own_styled();
    let shown = shown.unwrap_or_else(|| own.resolved());
    let mut css = String::new();
    if let Some(RowHeight::AtLeast { twips } | RowHeight::Exact { twips }) = shown.height {
        css.push_str(&format!("height:{};", twips_to_css_pt(twips)));
    }
    if shown.cant_split {
        css.push_str("page-break-inside:avoid;");
    }
    if !css.is_empty() {
        push_attr(out, "style", &css);
    }
    if !lists {
        return;
    }
    let mut list = List::default();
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
fn push_skipped_columns(columns: u8, out: &mut String) {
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

/// Whether a `<td>` with these declarations only stands for skipped columns.
pub(crate) fn is_skipped_columns(css: &str) -> bool {
    value_of(css, PLACEHOLDER).is_some_and(|v| v.eq_ignore_ascii_case("placeholder"))
}

/// What `t`'s cells paint in the document they are copied from.
struct PaintedTable {
    painted: TableFormat,
    /// The same without the document's DEFAULT table style, for a table
    /// that names none: another document's default is another style, so
    /// what only it paints is no inheritance a paste could rely on.
    unstyled: Option<TableFormat>,
    theme: Option<Arc<DocumentTheme>>,
}

impl PaintedTable {
    #[inline(never)]
    fn new(t: &Table, source: &DocumentTree) -> Box<Self> {
        Box::new(Self {
            painted: source.table_format(t),
            unstyled: t.props.table_style_id.is_none().then(|| {
                let styles = TableStyles {
                    by_id: &HashMap::new(),
                    theme: source.theme.as_deref(),
                };
                resolve_table_format(t, styles)
            }),
            theme: source.theme.clone(),
        })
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
    let theme = table.and_then(|t| t.theme.as_deref());
    let shade = p.own_shade(theme);
    if let Some((painted, inherits)) = table.and_then(|t| t.cell(row, cell)) {
        let own = p.borders.clone().unwrap_or_default().in_theme(theme);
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
        if borders != p.borders.clone().unwrap_or_default() {
            shown.to_mut().borders = Some(borders);
        }
        if p.shading != painted.shading {
            shown.to_mut().shading = painted.shading;
        }
        if shade.is_none() && painted.shading.is_some() && inherits.shading == painted.shading {
            inherited.push("shading");
        }
        let v_align = p.own_v_align();
        if v_align.is_none() && painted.v_align != VerticalAlign::Top {
            shown.to_mut().v_align = painted.v_align;
            inherited.push("valign");
        }
        if v_align == Some(VerticalAlign::Top) {
            list.push("valign", "top");
        }
        /* What a style says of a cell's text goes along as the cell's own. */
        if p.text != painted.text {
            shown.to_mut().text = painted.text;
        }
        if !painted.text.is_silent() {
            list.push("text", &painted.text.to_words());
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
    let is_off = |name: &&str| {
        let line = shown.borders.as_ref().and_then(|b| edge(b, name).as_ref());
        line.is_some_and(|s| s.style == BorderStyle::None)
    };
    let mut off: Vec<&str> = EDGES.into_iter().filter(is_off).collect();
    if shade.is_some_and(|s| s.rgba[3] == 0) {
        off.push("shading");
    }
    if !off.is_empty() {
        list.push("off", &off.join(" "));
    }
    if let Some(m) = &p.cell_margins {
        list.push_margins("", m);
    }
    if let Some(w) = p.width.filter(|w| !matches!(w, CellWidth::Dxa(_))) {
        list.push("width", &width_value(w));
    }
    (shown, list)
}

/* ---- reading ----------------------------------------------------------- */

/// Read a pasted table's own attributes (`style` what `target` calls the one
/// it names, `Some(None)` where it knows none; `list` its `data-nge-table`)
/// into `props`, which hold what its CSS says. `true` when the table inherits
/// in `target` what it inherited where it was copied: its style is defined
/// there, or it names none.
pub(crate) fn read_table_attrs(
    style: Option<Option<String>>,
    list: Option<&str>,
    target: Option<&DocumentTree>,
    props: &mut TableProperties,
) -> bool {
    let known = !matches!(style, Some(None));
    props.table_style_id = style.flatten();
    /* The CSS of our own table shows what it has, from whomever; the list
    tells its own values from its style's. */
    let mut own = match list {
        Some(_) => StyledTableProps::default(),
        None => props.own_styled(),
    };
    let mut borders = match list {
        Some(_) if known => CellBorders::default(),
        _ => props.borders.take().unwrap_or_default(),
    };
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
            _ => {
                if let Some(name) = key.strip_prefix("border-")
                    && TABLE_EDGES.contains(&name)
                {
                    *edge_mut(&mut borders, name) = parse_border(value).or_else(off);
                }
            }
        }
    }
    props.borders = (borders != CellBorders::default()).then_some(borders);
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

/// What the style of a table with `props` gives text in `target`, in one cell
/// or another.
pub(crate) fn text_given(
    props: &TableProperties,
    target: Option<&DocumentTree>,
) -> Rc<[SpanStyle]> {
    let name = props.table_style_id.as_deref();
    let style = target.and_then(|d| fold_table_style(&d.table_styles, name));
    let parts = style.into_iter().flat_map(|s| s.parts.into_values());
    let says = |run: &SpanStyle| *run != SpanStyle::default();
    parts.map(|part| part.run).filter(says).collect()
}

/// The room the cells of a pasted table have where they say nothing: its own
/// margins, else those of its style in `target`.
pub(crate) fn room_given(
    props: &TableProperties,
    target: Option<&DocumentTree>,
) -> ResolvedCellMargins {
    let style =
        target.and_then(|d| fold_table_style(&d.table_styles, props.table_style_id.as_deref()));
    let style = style.map(|s| s.props.cell_margins).unwrap_or_default();
    props.cell_margins.over(style).resolved()
}

/// An edge explicitly without a line (`w:val="nil"`).
pub(crate) fn off() -> Option<BorderStroke> {
    Some(BorderStroke {
        style: BorderStyle::None,
        ..BorderStroke::default()
    })
}

/// Read a pasted row's `data-nge-row` list; `inherits` as for a cell.
pub(crate) fn read_row_attrs(list: &str, inherits: bool) -> RowProperties {
    let mut props = RowProperties::default();
    let mut own = StyledRowProps::default();
    let mut styled = StyledRowProps::default();
    for (key, value) in entries(list) {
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
                    } else if name == "shading" && inherits {
                        props.shading = Some(NO_COLOR);
                    }
                }
            }
            "valign" => props.v_align_top = inherits,
            "text" => props.text = CellTextFlow::from_words(value),
            "margins" => margins = Some(read_margins(value)),
            "style-margins" if !inherits => styled = Some(read_margins(value)),
            "width" => props.width = read_width(value).or(props.width),
            _ => {}
        }
    }
    props.cell_margins = margins.or(styled);
    if borders != CellBorders::default() {
        props.borders = Some(borders);
    }
}
