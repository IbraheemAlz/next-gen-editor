//! Issue #503 (item 2) - Word's bounds for the page / paragraph point
//! fields.
//!
//! The #407 finiteness guard only refuses `NaN` / infinity, so
//! `SetPageMargins` took `1e33` pt for a margin, `SetParagraphIndent` an
//! indent of `f32::MAX`, `SetColumns` a gutter wider than the universe and
//! `SetTabStops` a stop at `-1e30`: finite, absurd, and a page with no
//! text area (or a line wrapped in zero width) for the layout to survive.
//! This is the model's side of the bound, ONE module beside
//! `font_size_bounds` / `emu_bounds`, shared by every door that sets one
//! of these fields:
//!
//! - the command path (engine-wasm `point_guard`, and the section-aware
//!   margin check in `do_set_page_setup`) REFUSES a value outside the
//!   bound with `ErrorKind::OutOfRange`, naming the command and the field;
//! - the `.docx` reader CLAMPS: per attribute `schema::measure`
//!   (`TWIPS` / `SIGNED_TWIPS` / `PAGE_SIZE` = +-22 in, a page at least
//!   0.1 in) already does it for every twips attribute the model holds
//!   (`w:pgSz`, `w:pgMar`, `w:ind`, `w:spacing`, `w:tab`, `w:cols
//!   w:space`); what no single attribute can see - four margins that
//!   together swallow the page - [`fit_margins_to_text_area`] repairs
//!   (reported as `DocxWarning::MeasureClamped`);
//! - HTML paste reads none of these properties (no indent / margin /
//!   spacing / tab CSS is imported), so it has no door to bound.
//!
//! Word's limits: a page side 0.1 in ..= 22 in; margins non-negative and
//! at most 22 in, the pair on one axis leaving at least 0.1 in of text
//! area; indents, spacing and tab positions at most 22 in (1584 pt).

use crate::{
    Block, CellMargins, CellProperties, CellWidth, DocumentTree, Indent, LineHeight, PageGeometry,
    ParaProperties, Paragraph, RowHeight, RowProperties, SectionProps, Table, TableProperties,
    TableStyle, TrackedProps,
};

/// Word's longest page side, indent, paragraph spacing, margin, tab
/// position and column gutter: 22 in = 1584 pt (31 680 twips).
pub const MAX_POINT_FIELD_PT: f32 = 1584.0;

/// The same bound in twips - what the model stores for indents, spacing
/// and line heights (`schema::measure::MAX_TWIPS` spells the same number).
pub const MAX_POINT_FIELD_TWIPS: i32 = 31_680;

/// Word's longest tab-stop list: 64 stops per paragraph.
pub const MAX_TAB_STOPS: usize = 64;

/// Word's shortest page side, in points: 0.1 in (`PAGE_SIZE` min 144 twips).
pub const MIN_PAGE_SIDE_PT: f32 = 7.2;

/// The least text area (per axis) a page's margins may leave: 0.1 in.
pub const MIN_TEXT_AREA_PT: f32 = 7.2;

/// Word's "Multiple" line spacing: 0.06 ..= 132 lines (132 x 12 pt = 1584 pt).
/// `SetLineSpacing` / `ModifyStyle` take a multiplier at or below 0 to
/// clear the override; anything positive must sit in this range.
pub const MIN_LINE_SPACING_MULTIPLE: f32 = 0.06;
pub const MAX_LINE_SPACING_MULTIPLE: f32 = 132.0;

/// A page margin the command path accepts: `0 ..= 1584` pt.
pub fn margin_in_bound(pt: f32) -> bool {
    (0.0..=MAX_POINT_FIELD_PT).contains(&pt)
}

/// A side of a page the command path accepts: `7.2 ..= 1584` pt.
pub fn page_side_in_bound(pt: f32) -> bool {
    (MIN_PAGE_SIDE_PT..=MAX_POINT_FIELD_PT).contains(&pt)
}

/// An indent (start / end / first line, hanging as a negative first line)
/// the command path accepts: `|pt| <= 1584`. An outdent past the margin is
/// legal (negative `w:start`), so the lower bound is symmetric.
pub fn indent_in_bound(pt: f32) -> bool {
    (-MAX_POINT_FIELD_PT..=MAX_POINT_FIELD_PT).contains(&pt)
}

/// A tab-stop position the command path accepts: `|pt| <= 1584`.
pub fn tab_position_in_bound(pt: f32) -> bool {
    (-MAX_POINT_FIELD_PT..=MAX_POINT_FIELD_PT).contains(&pt)
}

/// A column measure the model may hold (`SetColumns.gutter_pt`, the space
/// after an explicit column, and its width as the reader reads it) or a
/// page's binding gutter (issue #610): `0 ..= 1584` pt.
pub fn column_gutter_in_bound(pt: f32) -> bool {
    (0.0..=MAX_POINT_FIELD_PT).contains(&pt)
}

/// Issue #815 — a paragraph's space before / after the command path
/// accepts: `0 ..= 1584` pt.
pub fn paragraph_spacing_in_bound(pt: f32) -> bool {
    (0.0..=MAX_POINT_FIELD_PT).contains(&pt)
}

/// Issue #705 — an explicit column width the command path accepts: above 0
/// (a column of no width holds nothing), at most 1584 pt.
pub fn column_width_in_bound(pt: f32) -> bool {
    pt > 0.0 && column_gutter_in_bound(pt)
}

/// A "Multiple" line-spacing multiplier the command path accepts: at or
/// below `0` (the documented "clear the override" sentinel) or inside
/// [`MIN_LINE_SPACING_MULTIPLE`]`..=`[`MAX_LINE_SPACING_MULTIPLE`].
pub fn line_spacing_multiple_in_bound(multiplier: f32) -> bool {
    multiplier <= 0.0
        || (MIN_LINE_SPACING_MULTIPLE..=MAX_LINE_SPACING_MULTIPLE).contains(&multiplier)
}

/// The lowest line an "Exactly" / "At least" spacing takes, Word's.
pub const MIN_LINE_HEIGHT_PT: f32 = 0.7;

/// A line height in points the command path accepts.
pub fn line_height_in_bound(pt: f32) -> bool {
    (MIN_LINE_HEIGHT_PT..=MAX_POINT_FIELD_PT).contains(&pt)
}

/// The axis on which a set of margins swallows the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAreaAxis {
    /// `left + right` leaves less than [`MIN_TEXT_AREA_PT`] of width.
    Horizontal,
    /// `top + bottom` leaves less than [`MIN_TEXT_AREA_PT`] of height.
    Vertical,
}

impl TextAreaAxis {
    /// The two margin fields this axis sums, for an error message.
    pub fn fields(self) -> &'static str {
        match self {
            TextAreaAxis::Horizontal => "left_pt + right_pt",
            TextAreaAxis::Vertical => "top_pt + bottom_pt",
        }
    }
}

/// `Ok` when margins `top` / `right` / `bottom` / `left` leave at least
/// [`MIN_TEXT_AREA_PT`] of text area on a `width` x `height` page, on both
/// axes. A negative top / bottom margin is an exact one and takes its
/// magnitude (issue #872, `PageGeometry::exact_margins`); a negative left /
/// right one counts as 0: it never *adds* room.
/// Summed in `f64`: the check sits exactly on the boundary for the stock
/// margins and must not flip with `f32` rounding.
pub fn margins_leave_text_area(
    width: f32,
    height: f32,
    top: f32,
    right: f32,
    bottom: f32,
    left: f32,
) -> Result<(), TextAreaAxis> {
    let leaves = |page: f32, a: f32, b: f32| {
        f64::from(a) + f64::from(b) <= f64::from(page) - f64::from(MIN_TEXT_AREA_PT) + 1e-4
    };
    if !leaves(width, left.max(0.0), right.max(0.0)) {
        return Err(TextAreaAxis::Horizontal);
    }
    if !leaves(height, top.abs(), bottom.abs()) {
        return Err(TextAreaAxis::Vertical);
    }
    Ok(())
}

/// The reader's repair for margins that together swallow the page: on an
/// axis whose margins leave less than [`MIN_TEXT_AREA_PT`], both are scaled
/// by one factor until they leave exactly that much. A negative top / bottom
/// margin takes part with its magnitude and keeps its sign (issue #872), a
/// negative left / right one is left alone, as in
/// [`margins_leave_text_area`]. A NaN or infinite margin cannot reach here
/// (`measure` refuses it); a non-finite page side is not this function's
/// business. Returns `true` when anything moved.
pub fn fit_margins_to_text_area(g: &mut PageGeometry) -> bool {
    /* `takes`: how much of the page a margin takes. */
    fn fit(page: f32, a: &mut f32, b: &mut f32, takes: fn(f32) -> f32) -> bool {
        let room = (page - MIN_TEXT_AREA_PT).max(0.0);
        let sum = f64::from(takes(*a)) + f64::from(takes(*b));
        if sum <= f64::from(room) + 1e-4 {
            return false;
        }
        /* Aim a hair under the room so `f32` rounding of the scaled
        margins can never leave the pair a hair over it again. */
        let k = ((f64::from(room) - 0.01).max(0.0) / sum) as f32;
        for margin in [a, b] {
            if takes(*margin) > 0.0 {
                *margin *= k;
            }
        }
        true
    }
    let (w, h) = (g.width, g.height);
    let horizontal = fit(w, &mut g.margin_left, &mut g.margin_right, |m| m.max(0.0));
    let vertical = fit(h, &mut g.margin_top, &mut g.margin_bottom, f32::abs);
    horizontal || vertical
}

/// Text boxes nest at most this deep before the scan stops.
const MAX_SCAN_DEPTH: u32 = 32;

fn twips_in_bound(t: i32) -> bool {
    (-MAX_POINT_FIELD_TWIPS..=MAX_POINT_FIELD_TWIPS).contains(&t)
}

fn unsigned_twips_in_bound(t: i32) -> bool {
    (0..=MAX_POINT_FIELD_TWIPS).contains(&t)
}

/// An indent's start / end (signed) and first line / hanging (unsigned)
/// within 22 in; `what` names it (`indent`, `resolved_list_indent`, a
/// list level).
fn scan_indent(what: &str, i: &Indent) -> Option<String> {
    for (name, t) in [("start_twips", i.start_twips), ("end_twips", i.end_twips)] {
        if !twips_in_bound(t) {
            return Some(format!(
                "{what}.{name} {t} is outside +-{MAX_POINT_FIELD_TWIPS}"
            ));
        }
    }
    for (name, t) in [
        ("first_line_twips", i.first_line_twips),
        ("hanging_twips", i.hanging_twips),
    ] {
        if !unsigned_twips_in_bound(t) {
            return Some(format!(
                "{what}.{name} {t} is outside 0..={MAX_POINT_FIELD_TWIPS}"
            ));
        }
    }
    None
}

fn scan_props(p: &ParaProperties) -> Option<String> {
    if let Some(why) = scan_indent("indent", &p.indent) {
        return Some(why);
    }
    for (name, t) in [
        ("spacing.before_twips", p.spacing.before_twips),
        ("spacing.after_twips", p.spacing.after_twips),
    ] {
        if !unsigned_twips_in_bound(t) {
            return Some(format!("{name} {t} is outside 0..={MAX_POINT_FIELD_TWIPS}"));
        }
    }
    if let Some(lh) = p.line_height {
        let (LineHeight::Auto { twips }
        | LineHeight::Exact { twips }
        | LineHeight::AtLeast { twips }) = lh;
        if !twips_in_bound(twips) {
            return Some(format!(
                "line_height {twips} twips is outside +-{MAX_POINT_FIELD_TWIPS}"
            ));
        }
    }
    scan_tab_stops(&p.tab_stops)
}

fn scan_tab_stops(stops: &[crate::TabStop]) -> Option<String> {
    if stops.len() > MAX_TAB_STOPS {
        return Some(format!(
            "{} tab stops, more than Word's {MAX_TAB_STOPS}",
            stops.len()
        ));
    }
    for stop in stops {
        if !tab_position_in_bound(stop.position_pt) {
            return Some(format!(
                "tab stop at {} pt is outside +-{MAX_POINT_FIELD_PT}",
                stop.position_pt
            ));
        }
    }
    None
}

fn scan_section(s: &SectionProps) -> Option<String> {
    scan_section_props(s).or_else(|| {
        /* Issue #967 — rejecting the change makes these live. */
        let why = scan_section_props(&s.change.as_deref()?.before)?;
        Some(format!("tracked section change: {why}"))
    })
}

fn scan_section_props(s: &SectionProps) -> Option<String> {
    let g = &s.geometry;
    for (name, v) in [("width", g.width), ("height", g.height)] {
        if !page_side_in_bound(v) {
            return Some(format!(
                "page {name} {v} is outside {MIN_PAGE_SIDE_PT}..={MAX_POINT_FIELD_PT}"
            ));
        }
    }
    /* Reader-read top / bottom margins are signed (a negative one is
    legal in a file); the command path only writes non-negative ones. */
    for (name, v) in [
        ("margin_left", g.margin_left),
        ("margin_right", g.margin_right),
        ("margin_top", g.margin_top),
        ("margin_bottom", g.margin_bottom),
    ] {
        if !(-MAX_POINT_FIELD_PT..=MAX_POINT_FIELD_PT).contains(&v) {
            return Some(format!("{name} {v} is outside +-{MAX_POINT_FIELD_PT}"));
        }
    }
    for (name, v) in [
        ("header_offset", g.header_offset),
        ("footer_offset", g.footer_offset),
    ] {
        if !(-MAX_POINT_FIELD_PT..=MAX_POINT_FIELD_PT).contains(&v) {
            return Some(format!("{name} {v} is outside +-{MAX_POINT_FIELD_PT}"));
        }
    }
    /* Issue #610 — the binding gutter (`w:gutter`, `TWIPS`). */
    if !column_gutter_in_bound(g.gutter) {
        return Some(format!(
            "page gutter {} is outside 0..={MAX_POINT_FIELD_PT}",
            g.gutter
        ));
    }
    if let Err(axis) = margins_leave_text_area(
        g.width,
        g.height,
        g.margin_top,
        g.margin_right,
        g.margin_bottom,
        g.margin_left,
    ) {
        return Some(format!(
            "margins {} leave less than {MIN_TEXT_AREA_PT} pt of text area on a {} x {} page",
            axis.fields(),
            g.width,
            g.height
        ));
    }
    if !column_gutter_in_bound(s.columns.gutter_pt) {
        return Some(format!(
            "column gutter {} is outside 0..={MAX_POINT_FIELD_PT}",
            s.columns.gutter_pt
        ));
    }
    /* Issue #460 — every explicit `<w:col>` width and space is a column
    measure like the gutter (Word: 0 ..= 22 in). */
    for (i, c) in s.columns.cols.iter().enumerate() {
        for (name, v) in [("width", c.width_pt), ("space", c.space_pt)] {
            if !column_gutter_in_bound(v) {
                return Some(format!(
                    "column {i} {name} {v} is outside 0..={MAX_POINT_FIELD_PT}"
                ));
            }
        }
    }
    /* Issue #729 — Word's column limit, equal-width count and explicit
    list alike. */
    if s.columns.cols.len() > crate::MAX_COLUMNS {
        return Some(format!(
            "{} explicit columns exceed {}",
            s.columns.cols.len(),
            crate::MAX_COLUMNS
        ));
    }
    if !crate::column_count_in_bound(usize::from(s.columns.count)) {
        return Some(format!(
            "column count {} is outside 1..={}",
            s.columns.count,
            crate::MAX_COLUMNS
        ));
    }
    /* Issue #679 — the line-number distance (the reader's `w:distance`
    is `TWIPS`; `None` is automatic). */
    if let Some(d) = s.line_numbering.and_then(|n| n.distance_pt)
        && !(0.0..=MAX_POINT_FIELD_PT).contains(&d)
    {
        return Some(format!(
            "line-number distance {d} is outside 0..={MAX_POINT_FIELD_PT}"
        ));
    }
    None
}

fn scan_cell_margins(what: &str, m: &CellMargins) -> Option<String> {
    [
        ("top", m.top_twips),
        ("left", m.left_twips),
        ("bottom", m.bottom_twips),
        ("right", m.right_twips),
    ]
    .into_iter()
    .find_map(|(edge, t)| {
        t.filter(|t| !unsigned_twips_in_bound(*t)).map(|t| {
            format!("{what} margin {edge} {t} twips is outside 0..={MAX_POINT_FIELD_TWIPS}")
        })
    })
}

fn scan_width(what: &str, w: Option<CellWidth>) -> Option<String> {
    match w {
        Some(CellWidth::Dxa(t)) if !unsigned_twips_in_bound(t) => Some(format!(
            "{what} width {t} twips is outside 0..={MAX_POINT_FIELD_TWIPS}"
        )),
        _ => None,
    }
}

/// Issue #679 — one table's own measures: grid columns, preferred
/// widths, cell margins and row heights unsigned, the indent signed, all
/// within 22 in (the `.docx` reader's `TWIPS` / `SIGNED_TWIPS`).
fn scan_table(t: &Table) -> Option<String> {
    let table = scan_grid(&t.grid).or_else(|| scan_with_change(&t.props, scan_table_props));
    table.or_else(|| {
        t.rows.iter().find_map(|row| {
            let of_row = scan_with_change(&row.props, scan_row_props);
            let mut cells = row.cells.iter();
            of_row.or_else(|| cells.find_map(|c| scan_with_change(&c.props, scan_cell_props)))
        })
    })
}

fn scan_grid(grid: &[i32]) -> Option<String> {
    let column = grid.iter().find(|w| !unsigned_twips_in_bound(**w))?;
    Some(format!(
        "table grid column {column} twips is outside 0..={MAX_POINT_FIELD_TWIPS}"
    ))
}

/// Issue #660 — `scan` of the properties and, since rejecting a change makes
/// them live, of the recorded ones.
fn scan_with_change<T: TrackedProps>(props: &T, scan: fn(&T) -> Option<String>) -> Option<String> {
    scan(props).or_else(|| {
        let change = props.change()?;
        let why = scan_grid(&change.grid).or_else(|| scan(&change.before))?;
        Some(format!("tracked table change: {why}"))
    })
}

fn scan_table_props(props: &TableProperties) -> Option<String> {
    if !twips_in_bound(props.indent_twips) {
        return Some(format!(
            "table indent {} twips is outside +-{MAX_POINT_FIELD_TWIPS}",
            props.indent_twips
        ));
    }
    scan_width("table", props.width)
        .or_else(|| scan_cell_margins("table cell", &props.cell_margins))
        .or_else(|| scan_width("table cell spacing", props.cell_spacing))
}

fn scan_row_props(props: &RowProperties) -> Option<String> {
    scan_width("row cell spacing", props.cell_spacing).or_else(|| scan_row_height(props.height))
}

fn scan_cell_props(props: &CellProperties) -> Option<String> {
    let margins = props.cell_margins.as_ref();
    scan_width("cell", props.width).or_else(|| margins.and_then(|m| scan_cell_margins("cell", m)))
}

fn scan_row_height(height: Option<RowHeight>) -> Option<String> {
    match height {
        Some(RowHeight::AtLeast { twips } | RowHeight::Exact { twips })
            if !unsigned_twips_in_bound(twips) =>
        {
            Some(format!(
                "row height {twips} twips is outside 0..={MAX_POINT_FIELD_TWIPS}"
            ))
        }
        _ => None,
    }
}

/// Issue #726 — a table style's measures, bounded like a table's own.
fn scan_table_style(style: &TableStyle) -> Option<String> {
    let props = &style.props;
    if let Some(indent) = props.indent_twips.filter(|&t| !twips_in_bound(t)) {
        return Some(format!(
            "table indent {indent} twips is outside +-{MAX_POINT_FIELD_TWIPS}"
        ));
    }
    scan_cell_margins("table cell", &props.cell_margins)
        .or_else(|| scan_width("table cell spacing", props.cell_spacing))
        .or_else(|| {
            style.parts.values().find_map(|p| {
                scan_props(&p.para)
                    .or_else(|| scan_row_height(p.row.height))
                    .or_else(|| {
                        let margins = p.cell_margins.as_ref()?;
                        scan_cell_margins("cell", margins)
                    })
            })
        })
}

/// [`scan_table`] over every table reachable from `roots` (cells and text
/// boxes at any depth; an explicit worklist).
fn scan_tables<'a>(roots: impl IntoIterator<Item = &'a Block>) -> Option<String> {
    let mut stack: Vec<&Block> = roots.into_iter().collect();
    while let Some(block) = stack.pop() {
        match block {
            Block::Paragraph(p) => {
                for story in p.inline_objects.iter().flat_map(|io| io.stories()) {
                    stack.extend(story.body.iter());
                }
            }
            Block::Table(t) => {
                if let Some(why) = scan_table(t) {
                    return Some(why);
                }
                for row in &t.rows {
                    for cell in &row.cells {
                        stack.extend(cell.blocks.iter());
                    }
                }
            }
        }
    }
    None
}

fn scan_paragraph(para: &Paragraph, depth: u32) -> Option<String> {
    if let Some(why) = scan_props(&para.props) {
        return Some(why);
    }
    if let Some(why) = scan_props(&para.direct_overrides) {
        return Some(format!("direct override: {why}"));
    }
    /* Issue #382 — rejecting a property change makes these live. */
    if let Some(c) = para.props_change()
        && let Some(why) = scan_props(&c.props)
    {
        return Some(format!("tracked property change: {why}"));
    }
    if let Some(section) = &para.section_end
        && let Some(why) = scan_section(section)
    {
        return Some(format!("section break: {why}"));
    }
    if let Some(why) = para
        .resolved_list_indent
        .as_ref()
        .and_then(|i| scan_indent("resolved_list_indent", i))
    {
        return Some(why);
    }
    for story in para.inline_objects.iter().flat_map(|io| io.stories()) {
        if depth < MAX_SCAN_DEPTH
            && let Some(why) = scan_blocks(story.body.iter(), depth + 1)
        {
            return Some(why);
        }
    }
    None
}

fn scan_blocks<'a>(blocks: impl IntoIterator<Item = &'a Block>, depth: u32) -> Option<String> {
    let mut found = None;
    crate::for_each_paragraph_nested(blocks, &mut |path, para| {
        if found.is_none() {
            found = scan_paragraph(para, depth).map(|why| format!("{path:?}: {why}"));
        }
    });
    found
}

/// The first page / paragraph point field in `doc` outside its Word bound,
/// described for a failure message; `None` when every one is inside. The
/// executable form of the rule for the `rpc_command` fuzz target: no
/// command may leave a page size, margin, column gutter, indent, spacing,
/// line height or tab stop Word cannot hold. Walks the body (tables at
/// every depth, text boxes), header / footer / note stories, every
/// section's geometry and the style table. Issue #679 — also every table
/// measure (grid, indent, preferred widths, cell margins, row heights),
/// the line-number distance and the list indents (numbering levels and
/// the ones stamped on paragraphs): what `repair_bounds` repairs. Issue
/// #639 — and the document's automatic tab grid.
pub fn first_point_field_beyond_bound(doc: &DocumentTree) -> Option<String> {
    if let Some(why) = scan_section(&doc.body_section) {
        return Some(format!("body section: {why}"));
    }
    if let Some(why) = scan_props(&doc.style_defaults) {
        return Some(format!("document defaults: {why}"));
    }
    /* Issue #639 — the distance between automatic tab stops. */
    if let Some(grid) = doc.settings.default_tab_stop
        && grid > MAX_POINT_FIELD_TWIPS as u32
    {
        return Some(format!(
            "default tab stop {grid} twips is outside 0..={MAX_POINT_FIELD_TWIPS}"
        ));
    }
    let mut style_ids: Vec<&String> = doc.styles.keys().collect();
    crate::sort::natural(&mut style_ids);
    for id in style_ids {
        if let Some(why) = doc.styles.get(id).and_then(|s| scan_props(&s.para)) {
            return Some(format!("style {id}: {why}"));
        }
    }
    /* Issue #356 - every table-style part's paragraph properties. */
    let mut table_ids: Vec<&String> = doc.table_styles.keys().collect();
    crate::sort::natural(&mut table_ids);
    for id in table_ids {
        if let Some(why) = scan_table_style(&doc.table_styles[id]) {
            return Some(format!("table style {id}: {why}"));
        }
    }
    if let Some(why) = scan_blocks(doc.blocks.iter(), 0) {
        return Some(why);
    }
    if let Some(why) = scan_tables(doc.blocks.iter()) {
        return Some(format!("body: {why}"));
    }
    let mut stories: Vec<(&String, &Vec<Block>)> =
        doc.headers.iter().chain(doc.footers.iter()).collect();
    crate::sort::by(&mut stories, |a, b| a.0.cmp(b.0));
    for (id, blocks) in stories {
        if let Some(why) = scan_blocks(blocks.iter(), 0).or_else(|| scan_tables(blocks.iter())) {
            return Some(format!("story {id}: {why}"));
        }
    }
    /* Issue #679 — a list level's indent is what the marker resolver
    stamps on its paragraphs; issue #885 — its tab stops are theirs too. */
    if let Some(why) = doc.numbering.levels().find_map(|l| {
        scan_indent("list level indent", &l.indent)
            .or_else(|| scan_tab_stops(&l.tab_stops).map(|why| format!("list level: {why}")))
    }) {
        return Some(why);
    }
    let mut notes: Vec<_> = doc
        .footnote_stories
        .iter()
        .chain(doc.endnote_stories.iter())
        .collect();
    crate::sort::by_key(&mut notes, |(id, _)| **id);
    for (id, note) in notes {
        if let Some(why) =
            scan_blocks(note.body.iter(), 0).or_else(|| scan_tables(note.body.iter()))
        {
            return Some(format!("note {id}: {why}"));
        }
    }
    /* Issue #503 (residue) - a border stroke's width is a paragraph / page
    measure in Word's eyes too; its scan lives in `border_bounds`. */
    crate::first_border_beyond_bound(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bounds_are_words() {
        assert_eq!(MAX_POINT_FIELD_PT, 1584.0);
        assert_eq!((MAX_POINT_FIELD_PT * 20.0) as i32, MAX_POINT_FIELD_TWIPS);
        assert_eq!((MIN_PAGE_SIDE_PT * 20.0).round() as i32, 144);
        assert_eq!(
            MAX_LINE_SPACING_MULTIPLE * 240.0,
            MAX_POINT_FIELD_TWIPS as f32
        );
    }

    #[test]
    fn membership_agrees_at_the_edges() {
        // (value, accepted as an unsigned field, accepted as a signed one)
        for (pt, unsigned, signed) in [
            (0.0, true, true),
            (-1.0, false, true),
            (-1584.0, false, true),
            (-1585.0, false, false),
            (1584.0, true, true),
            (1585.0, false, false),
            (1e33, false, false),
            (f32::MAX, false, false),
            (f32::MIN, false, false),
            (f32::NAN, false, false),
            (f32::INFINITY, false, false),
            (f32::NEG_INFINITY, false, false),
        ] {
            assert_eq!(margin_in_bound(pt), unsigned, "margin {pt}");
            assert_eq!(column_gutter_in_bound(pt), unsigned, "gutter {pt}");
            assert_eq!(indent_in_bound(pt), signed, "indent {pt}");
            assert_eq!(tab_position_in_bound(pt), signed, "tab {pt}");
        }
    }

    #[test]
    fn the_multiplier_clears_at_or_below_zero_and_is_bounded_above() {
        for (m, ok) in [
            (-5.0, true),
            (0.0, true),
            (0.01, false),
            (0.059, false),
            (0.06, true),
            (1.0, true),
            (132.0, true),
            (132.5, false),
            (1e33, false),
            (f32::MAX, false),
            (f32::NAN, false),
        ] {
            assert_eq!(line_spacing_multiple_in_bound(m), ok, "{m}");
        }
    }

    #[test]
    fn margins_must_leave_a_tenth_of_an_inch() {
        // US Letter, the stock 1 in margins.
        assert!(margins_leave_text_area(612.0, 792.0, 72.0, 72.0, 72.0, 72.0).is_ok());
        // Exactly 0.1 in left on the horizontal axis.
        assert!(margins_leave_text_area(612.0, 792.0, 0.0, 302.4, 0.0, 302.4).is_ok());
        // One point under that.
        assert_eq!(
            margins_leave_text_area(612.0, 792.0, 0.0, 303.0, 0.0, 303.0),
            Err(TextAreaAxis::Horizontal)
        );
        assert_eq!(
            margins_leave_text_area(612.0, 792.0, 400.0, 0.0, 400.0, 0.0),
            Err(TextAreaAxis::Vertical)
        );
        // A negative margin never adds room.
        assert_eq!(
            margins_leave_text_area(612.0, 792.0, 0.0, -50.0, 0.0, 700.0),
            Err(TextAreaAxis::Horizontal)
        );
        // An exact top or bottom margin takes its distance (issue #872).
        assert_eq!(
            margins_leave_text_area(612.0, 792.0, -400.0, 0.0, 400.0, 0.0),
            Err(TextAreaAxis::Vertical)
        );
        assert_eq!(
            margins_leave_text_area(612.0, 792.0, -72.0, 72.0, -72.0, 72.0),
            Ok(())
        );
    }

    #[test]
    fn the_reader_repair_leaves_a_tenth_of_an_inch_and_only_then() {
        let mut stock = PageGeometry::a4();
        assert!(!fit_margins_to_text_area(&mut stock));
        assert_eq!(stock, PageGeometry::a4());

        let mut g = PageGeometry::letter();
        g.margin_left = 1584.0;
        g.margin_right = 1584.0;
        g.margin_top = -36.0;
        g.margin_bottom = 1584.0;
        assert!(fit_margins_to_text_area(&mut g));
        assert!(
            margins_leave_text_area(
                g.width,
                g.height,
                g.margin_top,
                g.margin_right,
                g.margin_bottom,
                g.margin_left
            )
            .is_ok(),
            "{g:?}"
        );
        assert!(
            g.margin_top < 0.0 && g.margin_top > -36.0,
            "an exact margin gives way like the other one and stays exact: {g:?}"
        );
        assert!(g.margin_left > 0.0 && g.margin_left == g.margin_right);
        // Idempotent: a repaired geometry needs no second repair.
        assert!(!fit_margins_to_text_area(&mut g));
    }

    #[test]
    fn the_scan_finds_a_paragraph_a_section_and_a_style_outside_the_bound() {
        let doc = DocumentTree::from_text("hello");
        assert_eq!(first_point_field_beyond_bound(&doc), None);

        let mut indent = DocumentTree::from_text("hello");
        indent.blocks[0]
            .as_paragraph_mut()
            .expect("paragraph")
            .props
            .indent
            .start_twips = MAX_POINT_FIELD_TWIPS + 1;
        let why = first_point_field_beyond_bound(&indent).expect("indent");
        assert!(why.contains("indent.start_twips"), "{why}");

        let mut tab = DocumentTree::from_text("hello");
        tab.blocks[0]
            .as_paragraph_mut()
            .expect("paragraph")
            .props
            .tab_stops
            .push(crate::TabStop {
                position_pt: 1e30,
                kind: crate::TabKind::Left,
                leader: crate::TabLeader::None,
            });
        assert!(first_point_field_beyond_bound(&tab).is_some());

        let mut section = DocumentTree::from_text("hello");
        section.body_section.geometry.margin_left = 1e30;
        let why = first_point_field_beyond_bound(&section).expect("margin");
        assert!(why.contains("margin_left"), "{why}");

        let mut swallowed = DocumentTree::from_text("hello");
        swallowed.body_section.geometry.margin_left = 400.0;
        swallowed.body_section.geometry.margin_right = 400.0;
        let why = first_point_field_beyond_bound(&swallowed).expect("text area");
        assert!(why.contains("text area"), "{why}");

        let mut gutter = DocumentTree::from_text("hello");
        gutter.body_section.columns.gutter_pt = 1585.0;
        assert!(first_point_field_beyond_bound(&gutter).is_some());

        /* Issue #610 — the page's own gutter. */
        let mut binding = DocumentTree::from_text("hello");
        binding.body_section.geometry.gutter = 1585.0;
        let why = first_point_field_beyond_bound(&binding).expect("page gutter");
        assert!(why.contains("page gutter"), "{why}");
        binding.body_section.geometry.gutter = 1584.0;
        assert_eq!(first_point_field_beyond_bound(&binding), None);
    }

    /// Issue #729 — the column count is a bounded field like the others:
    /// 1 ..= 45, on the body section and on a section break's.
    #[test]
    fn the_scan_finds_a_column_count_word_cannot_hold() {
        for (count, ok) in [
            (1u8, true),
            (45, true),
            (0, false),
            (46, false),
            (255, false),
        ] {
            let mut doc = DocumentTree::from_text("hello");
            doc.body_section.columns.count = count;
            let why = first_point_field_beyond_bound(&doc);
            assert_eq!(why.is_none(), ok, "{count}: {why:?}");
            assert!(ok || why.expect("found").contains("column count"));
        }
        let mut inner = DocumentTree::from_text("hello");
        let mut props = SectionProps::default();
        props.columns.count = 200;
        inner.blocks[0]
            .as_paragraph_mut()
            .expect("paragraph")
            .section_end = Some(Box::new(props));
        let why = first_point_field_beyond_bound(&inner).expect("section break");
        assert!(why.contains("section break: column count"), "{why}");
    }
}
