//! Issue #356 — table styles and their conditional formatting
//! (ECMA-376 §17.7.6).
//!
//! A `<w:style w:type="table">` carries whole-table formatting (its own
//! `<w:pPr>` / `<w:rPr>` / `<w:tblPr>` / `<w:tcPr>`) and up to twelve
//! conditional parts (`<w:tblStylePr w:type="firstRow">`, `band1Horz`,
//! the corner cells, …), each with paragraph, run and cell formatting.
//! The reader mirrors them into [`TableStyle`]s
//! ([`crate::DocumentTree::table_styles`]); a table names one through
//! `<w:tblStyle>` and turns its conditions on through `<w:tblLook>`
//! ([`TableLook`]).
//!
//! [`resolve_table_format`] is the ONE resolver every consumer reads: per
//! cell the regions it belongs to ([`RegionSet`]), its shading and its
//! four borders, and the paragraph / run layer its paragraphs inherit
//! ([`TableCellLayer`], folded into the paragraph and run cascades by
//! [`crate::StyleCascade::in_table_cell`]). Precedence, lowest first
//! (§17.7.6): the whole table, the column bands, the row bands, the first
//! / last column, the first / last row, the four corner cells; the cell's
//! own `<w:tcPr>` (shading, `<w:tcBorders>`) and the paragraphs' / runs'
//! direct formatting sit on top.
//!
//! Inherited conditional formatting is never materialised: the model
//! keeps what the source said and the writer stays byte-neutral. What the
//! user changes is the reference — `<w:tblStyle>`, `<w:tblLook>` — and, on
//! the first use of a built-in style, its definition
//! ([`crate::builtin_table_styles`], issue #864).
//!
//! Word-compat rules (clean-room behaviour notes, `plans/cleanroom/
//! PRD_ONLYOFFICE.md` "Conditional bands"; Microsoft's [MS-OI29500]
//! notes on §17.7.6.5 / §17.4.56):
//! - `<w:cnfStyle>` on a paragraph, row or cell is transported but never
//!   consumed: the conditions are recomputed from the live position, so a
//!   row inserted, deleted or moved by the editor is formatted for where
//!   it now sits.
//! - Band membership is the floor division of the position by the band
//!   size; row-band counting starts after the header row(s) only when the
//!   first-row flag is on, the column shift only when the first-column
//!   flag is on AND the style defines a non-empty first-column part.
//! - A band size absent from the whole `basedOn` chain (and the table's
//!   own `<w:tblPr>`) is zero: Word reads it so (ECMA-376 says one), and
//!   zero turns the bands off.
//! - First-row formatting extends over the leading rows flagged
//!   `<w:tblHeader>` (repeated header rows).
//! - Borders: the table's `<w:tblBorders>` (the style's, then the
//!   table's own, per edge) give every cell its perimeter / inside edges
//!   at the lowest level; a region's `<w:tcBorders>` maps its outer edges
//!   to the cells on the region's boundary and `insideH` / `insideV` to
//!   the edges between its cells; the cell's own `<w:tcBorders>` wins. On
//!   an edge two cells share, an explicitly set CELL border (a region's or
//!   the cell's own) beats a TABLE border; anything else keeps the paint
//!   order rule (`render::scene`: a later cell's top / left over the
//!   earlier cell's bottom / right). The table perimeter is folded into
//!   the cells, so the paint pass needs no separate outer border.
//! - Cells that stand apart (`<w:tblCellSpacing>`, issue #877; measured on
//!   Word's page) share no edge: each has four lines of its own, for which
//!   the table's `insideH` / `insideV` stand on every side, and the table's
//!   perimeter is a frame around them all ([`TableFormat::frame`]).
//! - Cell margins (issue #726): the cell's own `<w:tcMar>`, its regions',
//!   the table's `<w:tblCellMar>`, its style's, edge by edge, like the
//!   borders: what is said of the cells beats what is said of the table.

use crate::table_style_props::{RowFormat, StyledRowProps, StyledTableProps};
use crate::{
    BlockPath, BorderStroke, BorderStyle, CellBorders, CellMargins, CellTextFlow, CellWidth,
    DocumentTheme, DocumentTree, MAX_STYLE_CHAIN, ParaProperties, PathStep, ResolvedCellMargins,
    Shade, ShadeLines, ShadingPattern, Shared, SpanStyle, StyleCascade, Table, TableCell,
    TableLayout, TableProperties, TableRow, VMergeRole, VerticalAlign, merged_borders, shading,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

/// One `<w:tblStylePr w:type>` region (ST_TblStyleOverrideType). The
/// discriminants ARE the precedence order (lowest first, §17.7.6).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TableRegion {
    /// The style-level formatting and `w:type="wholeTable"`.
    WholeTable = 0,
    Band1Vert = 1,
    Band2Vert = 2,
    Band1Horz = 3,
    Band2Horz = 4,
    FirstCol = 5,
    LastCol = 6,
    FirstRow = 7,
    LastRow = 8,
    NeCell = 9,
    NwCell = 10,
    SeCell = 11,
    SwCell = 12,
}

impl TableRegion {
    /// Every region, lowest precedence first.
    pub const PRECEDENCE: [TableRegion; 13] = [
        TableRegion::WholeTable,
        TableRegion::Band1Vert,
        TableRegion::Band2Vert,
        TableRegion::Band1Horz,
        TableRegion::Band2Horz,
        TableRegion::FirstCol,
        TableRegion::LastCol,
        TableRegion::FirstRow,
        TableRegion::LastRow,
        TableRegion::NeCell,
        TableRegion::NwCell,
        TableRegion::SeCell,
        TableRegion::SwCell,
    ];

    /// The region a `<w:tblStylePr w:type>` names; `None` for a value
    /// outside ST_TblStyleOverrideType.
    pub fn from_ooxml(v: &str) -> Option<Self> {
        Some(match v.trim() {
            "wholeTable" => Self::WholeTable,
            "band1Vert" => Self::Band1Vert,
            "band2Vert" => Self::Band2Vert,
            "band1Horz" => Self::Band1Horz,
            "band2Horz" => Self::Band2Horz,
            "firstCol" => Self::FirstCol,
            "lastCol" => Self::LastCol,
            "firstRow" => Self::FirstRow,
            "lastRow" => Self::LastRow,
            "neCell" => Self::NeCell,
            "nwCell" => Self::NwCell,
            "seCell" => Self::SeCell,
            "swCell" => Self::SwCell,
            _ => return None,
        })
    }

    const fn bit(self) -> u16 {
        1 << (self as u16)
    }
}

/// The regions one cell belongs to (the whole table always).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RegionSet(u16);

impl RegionSet {
    pub fn contains(self, region: TableRegion) -> bool {
        self.0 & region.bit() != 0
    }

    fn insert(&mut self, region: TableRegion) {
        self.0 |= region.bit();
    }

    /// Those that hold for a row as a whole.
    fn of_row(self) -> Self {
        Self(
            self.0
                & (TableRegion::WholeTable.bit()
                    | TableRegion::Band1Horz.bit()
                    | TableRegion::Band2Horz.bit()
                    | TableRegion::FirstRow.bit()
                    | TableRegion::LastRow.bit()),
        )
    }

    /// The member regions, lowest precedence first.
    pub fn iter(self) -> impl Iterator<Item = TableRegion> {
        TableRegion::PRECEDENCE
            .into_iter()
            .filter(move |r| self.contains(*r))
    }
}

/// `<w:tblLook>` (§17.4.56): which conditional parts of the table's
/// style apply. Read from either form — the `w:val` hex bitmask and the
/// ISO 29500 attributes (an attribute wins over the mask). The element
/// rides the table's grab bag verbatim (the `<w:widowControl>` /
/// `<w:outlineLvl>` pattern); a changed style option
/// ([`TableProperties::set_look`]) and a pasted table mint that bag
/// element ([`Self::to_ooxml`]), nothing else spells it.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
#[serde(default)]
pub struct TableLook {
    pub first_row: bool,
    pub last_row: bool,
    pub first_column: bool,
    pub last_column: bool,
    pub no_h_band: bool,
    pub no_v_band: bool,
}

impl TableLook {
    /// The legacy `w:val` mask bits (§17.4.56 / [MS-OI29500]).
    pub const FIRST_ROW: u16 = 0x0020;
    pub const LAST_ROW: u16 = 0x0040;
    pub const FIRST_COLUMN: u16 = 0x0080;
    pub const LAST_COLUMN: u16 = 0x0100;
    pub const NO_H_BAND: u16 = 0x0200;
    pub const NO_V_BAND: u16 = 0x0400;

    /// Issue #864 — how a table without a `<w:tblLook>` is formatted: the
    /// header row and the first column on, no bands (measured in Word for
    /// the web, which shows those two options ticked).
    pub const WHEN_ABSENT: TableLook = TableLook {
        first_row: true,
        last_row: false,
        first_column: true,
        last_column: false,
        no_h_band: true,
        no_v_band: true,
    };

    /// What Word gives a table it inserts (`04A0`): header row, first
    /// column, banded rows.
    pub const INSERTED: TableLook = TableLook {
        no_h_band: false,
        ..Self::WHEN_ABSENT
    };

    /// The flags a `w:val` mask spells.
    pub fn from_bits(bits: u16) -> Self {
        Self {
            first_row: bits & Self::FIRST_ROW != 0,
            last_row: bits & Self::LAST_ROW != 0,
            first_column: bits & Self::FIRST_COLUMN != 0,
            last_column: bits & Self::LAST_COLUMN != 0,
            no_h_band: bits & Self::NO_H_BAND != 0,
            no_v_band: bits & Self::NO_V_BAND != 0,
        }
    }

    /// The `w:val` mask of these flags ([`Self::from_bits`]'s inverse).
    pub fn to_bits(self) -> u16 {
        [
            (self.first_row, Self::FIRST_ROW),
            (self.last_row, Self::LAST_ROW),
            (self.first_column, Self::FIRST_COLUMN),
            (self.last_column, Self::LAST_COLUMN),
            (self.no_h_band, Self::NO_H_BAND),
            (self.no_v_band, Self::NO_V_BAND),
        ]
        .into_iter()
        .filter_map(|(on, bit)| on.then_some(bit))
        .sum()
    }

    /// Issue #617 — the `<w:tblLook>` element of these flags, for the grab
    /// bag of a table that has no source bytes for it (a paste): both
    /// spellings, as Word writes it.
    pub fn to_ooxml(self) -> Vec<u8> {
        let flag = u8::from;
        format!(
            "<w:tblLook w:val=\"{:04X}\" w:firstRow=\"{}\" w:lastRow=\"{}\" \
             w:firstColumn=\"{}\" w:lastColumn=\"{}\" w:noHBand=\"{}\" w:noVBand=\"{}\"/>",
            self.to_bits(),
            flag(self.first_row),
            flag(self.last_row),
            flag(self.first_column),
            flag(self.last_column),
            flag(self.no_h_band),
            flag(self.no_v_band),
        )
        .into_bytes()
    }
}

/// What one region of a table style gives the cells in it: their
/// paragraphs' `<w:pPr>`, their runs' `<w:rPr>`, the `<w:tcPr>` shading
/// fill, `<w:tcBorders>` (the region's outer edges plus `insideH` /
/// `insideV` between its cells), margins and vertical alignment, and the
/// `<w:trPr>` of its rows.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct TableStylePart {
    pub para: ParaProperties,
    pub run: SpanStyle,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shading: Option<[u8; 4]>,
    /// Issue #1060 — the rest of that `<w:shd>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shading_pattern: Option<Box<ShadingPattern>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub borders: Option<CellBorders>,
    /// Issue #726 — `<w:tcMar>` (or the part's own `<w:tblCellMar>`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell_margins: Option<CellMargins>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub v_align: Option<VerticalAlign>,
    #[serde(skip_serializing_if = "CellTextFlow::is_silent")]
    pub text: CellTextFlow,
    #[serde(skip_serializing_if = "StyledRowProps::is_empty")]
    pub row: StyledRowProps,
}

impl TableStylePart {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Fold `parts`, lowest precedence first: the paragraph half through
    /// the ONE direction-aware paragraph cascade, the run half through
    /// `SpanStyle::merged_with`, the shading last-set-wins, the borders and
    /// margins per edge.
    pub fn fold<'p>(parts: impl IntoIterator<Item = &'p TableStylePart>) -> TableStylePart {
        let parts: Vec<&TableStylePart> = parts.into_iter().collect();
        let mut out = TableStylePart {
            para: ParaProperties::cascade(parts.iter().map(|p| &p.para)),
            ..TableStylePart::default()
        };
        for p in &parts {
            out.run = out.run.merged_with(p.run.clone());
            (out.shading, out.shading_pattern) = shading::merged(
                (out.shading, out.shading_pattern.take()),
                (p.shading, p.shading_pattern.clone()),
            );
            out.borders = merged_borders(out.borders.take(), p.borders.clone());
            out.cell_margins = match (p.cell_margins, out.cell_margins) {
                (Some(m), Some(base)) => Some(m.over(base)),
                (m, base) => m.or(base),
            };
            out.v_align = p.v_align.or(out.v_align);
            out.text = p.text.over(out.text);
            out.row = p.row.over(out.row);
        }
        out
    }
}

/// Issue #356 — one `<w:style w:type="table">` as the reader mirrors it.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct TableStyle {
    pub id: String,
    /// Issue #864 — `<w:name>`, what a gallery shows.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// `<w:basedOn w:val>` — the parent TABLE style.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub based_on: Option<String>,
    /// `w:default="1"`: the style of every table naming none, or one the
    /// document does not define (§17.7.4.17, the last claimant).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_default: bool,
    /// The style-level `<w:tblPr><w:tblBorders>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table_borders: Option<CellBorders>,
    /// `<w:tblStyleRowBandSize>` / `<w:tblStyleColBandSize>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row_band_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub col_band_size: Option<u32>,
    /// Issue #786 — the style-level `<w:tblPr><w:bidiVisual>`; an explicit
    /// OFF overrides a parent style's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bidi_visual: Option<bool>,
    /// Issue #726 — what else the style-level `<w:tblPr>` says.
    pub props: StyledTableProps,
    /// Region → formatting. [`TableRegion::WholeTable`] holds the
    /// style-level `<w:pPr>` / `<w:rPr>` / `<w:tcPr>` with
    /// `<w:tblStylePr w:type="wholeTable">` on top.
    pub parts: BTreeMap<TableRegion, TableStylePart>,
    /// Issue #1301 — as [`crate::ParagraphStyle::source_xml`]: what the style
    /// is saved as.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_xml: Option<String>,
}

impl TableStyle {
    /// Every border set the style holds (the bounds repair / scans).
    pub fn borders_mut(&mut self) -> impl Iterator<Item = &mut Option<CellBorders>> {
        std::iter::once(&mut self.table_borders)
            .chain(self.parts.values_mut().map(|p| &mut p.borders))
    }
}

/// A table style with its `basedOn` chain folded (root first, leaf last).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FoldedTableStyle {
    pub table_borders: Option<CellBorders>,
    pub row_band_size: Option<u32>,
    pub col_band_size: Option<u32>,
    pub bidi_visual: Option<bool>,
    pub props: StyledTableProps,
    pub parts: BTreeMap<TableRegion, TableStylePart>,
}

impl TableProperties {
    /// Issue #864 — the conditional parts that apply to the table.
    pub fn effective_look(&self) -> TableLook {
        self.look.unwrap_or(TableLook::WHEN_ABSENT)
    }

    /// Issue #864 — switch the style options: the typed flags and the
    /// `<w:tblLook>` element the grab bag writes them from. `false` when
    /// they are what the table shows already.
    pub fn set_look(&mut self, look: TableLook) -> bool {
        if self.effective_look() == look {
            return false;
        }
        self.look = Some(look);
        if let Some(bag) = self.grab_bag.as_mut() {
            bag.fragments.retain(|f| !f.starts_with(b"<w:tblLook"));
        }
        crate::GrabBag::push_into(&mut self.grab_bag, look.to_ooxml());
        true
    }

    /// Issue #726 — how the columns of the table find their widths: what it
    /// states itself, else its table style's.
    pub fn layout_in(&self, styles: &HashMap<String, TableStyle>) -> TableLayout {
        self.own_layout()
            .or_else(|| {
                fold_table_style(styles, self.table_style_id.as_deref())?
                    .props
                    .layout
            })
            .unwrap_or_default()
    }

    /// Issue #786 — `true` when the table is presented right-to-left
    /// (`<w:bidiVisual>`): what the table spells itself, ON or OFF, else
    /// its table style's (`styles`: the document's). The ONE reading of the
    /// flag for layout, navigation, the read-back and the HTML writers.
    pub fn is_bidi_visual(&self, styles: &HashMap<String, TableStyle>) -> bool {
        if self.bidi_visual || self.bidi_visual_off || styles.is_empty() {
            return self.bidi_visual;
        }
        fold_table_style(styles, self.table_style_id.as_deref())
            .and_then(|s| s.bidi_visual)
            .unwrap_or(false)
    }
}

/// The style a table whose `<w:tblStyle>` is `style_id` is formatted
/// with: that style when the document defines it, else the default table
/// style (the smallest id among several claimants, so map order never
/// decides). `None` when neither exists.
pub fn applied_table_style<'s>(
    styles: &'s HashMap<String, TableStyle>,
    style_id: Option<&str>,
) -> Option<&'s TableStyle> {
    style_id.and_then(|id| styles.get(id)).or_else(|| {
        styles
            .values()
            .filter(|s| s.is_default)
            .min_by(|a, b| a.id.cmp(&b.id))
    })
}

impl DocumentTree {
    /// Whether the first row of `t` is drawn as a heading: the table's
    /// options ask for that and its style has a look of its own for it.
    pub fn draws_heading_row(&self, t: &Table) -> bool {
        let style = fold_table_style(&self.table_styles, t.props.table_style_id.as_deref());
        t.props.effective_look().first_row
            && style.is_some_and(|s| s.parts.contains_key(&TableRegion::FirstRow))
    }
}

/// [`applied_table_style`] with its `basedOn` chain folded, cycle-safe
/// and depth-capped at [`MAX_STYLE_CHAIN`] (a dangling parent ends it).
pub fn fold_table_style(
    styles: &HashMap<String, TableStyle>,
    style_id: Option<&str>,
) -> Option<FoldedTableStyle> {
    let mut chain: Vec<&TableStyle> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut current = applied_table_style(styles, style_id);
    while let Some(style) = current {
        if chain.len() >= MAX_STYLE_CHAIN || !seen.insert(style.id.as_str()) {
            break;
        }
        chain.push(style);
        current = style.based_on.as_deref().and_then(|id| styles.get(id));
    }
    if chain.is_empty() {
        return None;
    }
    chain.reverse();
    let mut out = FoldedTableStyle::default();
    for style in &chain {
        out.table_borders = merged_borders(out.table_borders.take(), style.table_borders.clone());
        out.row_band_size = style.row_band_size.or(out.row_band_size);
        out.col_band_size = style.col_band_size.or(out.col_band_size);
        out.bidi_visual = style.bidi_visual.or(out.bidi_visual);
        out.props = style.props.over(out.props);
    }
    for region in TableRegion::PRECEDENCE {
        let levels: Vec<&TableStylePart> =
            chain.iter().filter_map(|s| s.parts.get(&region)).collect();
        if levels.is_empty() {
            continue;
        }
        let part = TableStylePart::fold(levels);
        if !part.is_empty() {
            out.parts.insert(region, part);
        }
    }
    Some(out)
}

/// What a table style gives one cell's paragraphs: the `<w:pPr>` and
/// `<w:rPr>` of every region the cell is in, folded by precedence. It
/// sits between the document defaults and the paragraph style chain
/// (§17.7.2) — [`crate::StyleCascade::in_table_cell`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableCellLayer {
    pub para: ParaProperties,
    pub run: SpanStyle,
}

impl TableCellLayer {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The resolved table-style formatting of one cell.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CellFormat {
    pub regions: RegionSet,
    /// The colour the cell paints: its own `<w:shd>`'s, else its regions'
    /// ([`Shade`], of lines the average); `None` where it paints none.
    pub shading: Option<[u8; 4]>,
    /// Issue #1060 — the lines it is drawn with, where it is drawn with lines.
    pub shade_lines: Option<ShadeLines>,
    /// The four edges the cell paints (logical: `left` = start), table
    /// perimeter included, and the lines across it; `inside_h` / `inside_v`
    /// are always `None`.
    pub borders: CellBorders,
    /// Issue #923 — whether the top / the bottom one is a line of the table
    /// (`<w:tblBorders>`) and no border of a region or of the cell itself:
    /// where a page break begins or ends the table at the cell, such an edge
    /// is the table's outer border ([`TableFormat::frame`]).
    pub table_lines: [bool; 2],
    /// Issue #726 — its margins and its vertical alignment.
    pub margins: ResolvedCellMargins,
    pub v_align: VerticalAlign,
    /// Issue #1061 — how its text runs, all it says and its regions do.
    pub text: CellTextFlow,
    layer: usize,
}

/// Issue #356 — [`resolve_table_format`]'s answer: one [`CellFormat`]
/// per model cell (`rows[r][c]`, vertical-merge continuations included —
/// they paint nothing, their Restart cell owns the region).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableFormat {
    pub rows: Vec<Vec<CellFormat>>,
    layers: Vec<TableCellLayer>,
    /// The table's own `<w:tblBorders>` over its style's. The cells have
    /// folded in what of them is theirs; the four outer ones are the frame
    /// of a table whose cells stand apart.
    pub frame: CellBorders,
    /// Per row, [`Self::spacing`]; empty where the cells share their lines.
    spacing: Vec<i32>,
    /// Issue #726 — per row, [`Self::row`].
    row_formats: Vec<RowFormat>,
    /// Issue #726 — the table's own `<w:tblPr>` over its style's; a property
    /// is `None` where neither says anything.
    pub props: StyledTableProps,
}

impl TableFormat {
    pub fn cell(&self, row: usize, cell: usize) -> Option<&CellFormat> {
        self.rows.get(row)?.get(cell)
    }

    /// Issue #726 — what row `row` has.
    pub fn row(&self, row: usize) -> RowFormat {
        self.row_formats.get(row).copied().unwrap_or_default()
    }

    /// How many rows, counted from the first, repeat at the top of each
    /// page: Word repeats an unbroken run from the first row only.
    pub fn header_rows(&self) -> usize {
        self.row_formats.iter().take_while(|r| r.header).count()
    }

    /// Issue #726 — whether the columns keep the widths they are given
    /// ([`TableProperties::layout_in`]) instead of following the content.
    pub fn is_fixed(&self) -> bool {
        self.props.layout == Some(TableLayout::Fixed)
    }

    /// Issue #877 — whether the table's cells stand apart: each paints its
    /// own four lines and [`Self::frame`] goes around them all.
    pub fn is_spaced(&self) -> bool {
        !self.spacing.is_empty()
    }

    /// Issue #877 — the space, in twips, a cell of `row` keeps around its
    /// box on every side.
    pub fn spacing(&self, row: usize) -> i32 {
        self.spacing.get(row).copied().unwrap_or(0)
    }

    /// Issue #1071 — whether the two say the same about the table itself.
    pub fn same_table(&self, other: &Self) -> bool {
        let Self {
            rows: _,
            layers: _,
            frame,
            spacing,
            row_formats: _,
            props,
        } = self;
        *frame == other.frame
            && *props == other.props
            && spacing.is_empty() == other.spacing.is_empty()
    }

    /// Whether row `row` and its cells get the same as row `at` of `other`.
    pub fn same_row(&self, row: usize, other: &Self, at: usize) -> bool {
        let (Some(a), Some(b)) = (self.rows.get(row), other.rows.get(at)) else {
            return false;
        };
        let cells = a.iter().zip(b).enumerate();
        self.row(row) == other.row(at)
            && self.spacing(row) == other.spacing(at)
            && a.len() == b.len()
            && cells.into_iter().all(|(i, (a, b))| {
                /* The layers are counted per table. */
                let layer = b.layer;
                *a == CellFormat {
                    layer: a.layer,
                    ..b.clone()
                } && (self.layers.get(a.layer) == other.layers.get(layer)
                    || self.layer(row, i) == other.layer(at, i))
            })
    }

    /// The paragraph / run layer of cell `(row, cell)`; `None` when the
    /// table's style gives that cell's paragraphs nothing.
    pub fn layer(&self, row: usize, cell: usize) -> Option<&TableCellLayer> {
        let at = self.cell(row, cell)?.layer;
        self.layers.get(at).filter(|l| !l.is_empty())
    }
}

impl DocumentTree {
    /// Issue #786 — [`TableProperties::is_bidi_visual`] under this
    /// document's table styles.
    pub fn table_is_bidi_visual(&self, table: &Table) -> bool {
        table.props.is_bidi_visual(&self.table_styles)
    }

    /// Issue #356 — the table-style formatting of `table` under this
    /// document's table styles ([`resolve_table_format`]).
    pub fn table_format(&self, table: &Table) -> TableFormat {
        resolve_table_format(table, self)
    }

    /// Issue #726 — the margins of the cell `table.rows[row].cells[cell]`
    /// ([`CellFormat::margins`]), without resolving the rest of the table.
    pub fn cell_margins_of(&self, table: &Table, row: usize, cell: usize) -> ResolvedCellMargins {
        let scope = TableStyleScope::new(table, &self.table_styles);
        let Some(own) = table.rows.get(row).and_then(|r| r.cells.get(cell)) else {
            return ResolvedCellMargins::default();
        };
        let regions = scope.regions_at(table, row, cell).unwrap_or_default();
        scope.margins(&table.rows[row], regions, own)
    }

    /// Issue #356 — the table-style layer of the paragraph at `path`: that
    /// of the INNERMOST table cell holding it (a nested table has its own
    /// style; the enclosing cell's layer does not reach into it). `None`
    /// outside any table or when the cell's style gives it nothing.
    pub fn table_layer_at(&self, path: &BlockPath) -> Option<TableCellLayer> {
        let at = path
            .steps
            .iter()
            .rposition(|s| matches!(s, PathStep::Cell { .. }))?;
        let PathStep::Cell { row, col } = path.steps[at] else {
            return None;
        };
        let table = self.table_at_path(&BlockPath {
            steps: path.steps[..at].to_vec(),
        })?;
        resolve_cell_layer(table, row as usize, col as usize, &self.table_styles)
    }

    /// Issue #356 — the run cascade base of the paragraph at `path` named
    /// `style_id`: [`Self::resolve_style_run_cascade`] with the
    /// table-style layer of its cell ([`Self::table_layer_at`]) — what the
    /// renderer folds every span over (the caret / toolbar read-back).
    pub fn run_cascade_at(&self, path: &BlockPath, style_id: Option<&str>) -> SpanStyle {
        let layer = self.table_layer_at(path);
        self.style_cascade()
            .in_table_cell(layer.as_ref())
            .run(&self.style_run_defaults, style_id)
    }

    /// Issue #356 — [`Self::resolve_text_style`] for the paragraph at
    /// `path`: the run baseline of [`Self::run_cascade_at`] (its table
    /// cell's style layer included), then the ONE text-style fold
    /// ([`crate::StyleCascade::text_style`]: the default character style
    /// under a run naming none, then `own`).
    pub fn resolve_text_style_at(
        &self,
        path: &BlockPath,
        style_id: Option<&str>,
        own: Option<&SpanStyle>,
    ) -> SpanStyle {
        self.style_cascade()
            .text_style(&self.run_cascade_at(path, style_id), own)
    }
}

/// Where a cell sits in the table grid.
#[derive(Debug, Clone, Copy)]
struct CellPos {
    /// First and last row it covers (a vertical merge spans several).
    row: usize,
    last_row: usize,
    /// First grid column and the grid columns it spans.
    col: usize,
    span: usize,
    /// The first and the last grid column its row has a cell on
    /// ([`row_sides`]).
    sides: (usize, usize),
}

impl CellPos {
    fn last_col(&self) -> usize {
        self.col + self.span - 1
    }
}

/// The geometry the region tests read.
struct Grid {
    rows: usize,
    cols: usize,
    /// The leading rows formatted as the first row (0 when the flag is off).
    header_rows: usize,
    row_band: usize,
    col_band: usize,
    /// First grid column the column bands count from.
    col_band_from: usize,
}

/// What tables are formatted with: the document's table styles, and the theme
/// their colours name (issue #1060). A bare style table has no theme; whoever
/// has the document hands that over.
#[derive(Clone, Copy)]
pub struct TableStyles<'a> {
    pub by_id: &'a HashMap<String, TableStyle>,
    pub theme: Option<&'a DocumentTheme>,
}

impl<'a> From<&'a HashMap<String, TableStyle>> for TableStyles<'a> {
    fn from(by_id: &'a HashMap<String, TableStyle>) -> Self {
        Self { by_id, theme: None }
    }
}

impl<'a> From<&'a Shared<HashMap<String, TableStyle>>> for TableStyles<'a> {
    fn from(by_id: &'a Shared<HashMap<String, TableStyle>>) -> Self {
        Self::from(&**by_id)
    }
}

impl<'a> From<&'a DocumentTree> for TableStyles<'a> {
    fn from(doc: &'a DocumentTree) -> Self {
        Self {
            by_id: &doc.table_styles,
            theme: doc.theme.as_deref(),
        }
    }
}

/// What every query about one table's style reads, built once per table:
/// the folded style, the `<w:tblLook>` switches and the grid geometry.
struct TableStyleScope<'a> {
    theme: Option<&'a DocumentTheme>,
    style: Option<FoldedTableStyle>,
    look: TableLook,
    grid: Grid,
    /// [`TableFormat::spacing`].
    spacing: Vec<i32>,
    /// Issue #726 — the table's own `<w:tblPr>` over its style's.
    props: StyledTableProps,
}

/// Issue #877 — what a `<w:tblCellSpacing>` says, in twips. `pct` and
/// `auto` say nothing (ECMA-376 §17.4.45).
fn spacing_twips(w: Option<CellWidth>) -> Option<i32> {
    match w? {
        CellWidth::Dxa(t) => Some(t.max(0)),
        CellWidth::Nil => Some(0),
        CellWidth::Pct(_) | CellWidth::Auto => None,
    }
}

impl<'a> TableStyleScope<'a> {
    fn new(table: &Table, styles: impl Into<TableStyles<'a>>) -> Self {
        let TableStyles { by_id, theme } = styles.into();
        let style = fold_table_style(by_id, table.props.table_style_id.as_deref());
        let look = table.props.effective_look();
        let nrows = table.rows.len();
        let span_cols = table
            .rows
            .iter()
            .map(TableRow::grid_columns)
            .max()
            .unwrap_or(0);
        let header_rows = if look.first_row && nrows > 0 {
            let flagged = table.rows.iter().take_while(|r| r.props.header).count();
            flagged.max(1)
        } else {
            0
        };
        let band = |direct: Option<u32>, styled: Option<u32>| {
            direct.or(styled).map_or(0, |n| n.min(1000) as usize)
        };
        let (styled_row_band, styled_col_band) = style
            .as_ref()
            .map_or((None, None), |s| (s.row_band_size, s.col_band_size));
        let first_col_defined = style
            .as_ref()
            .is_some_and(|s| s.parts.contains_key(&TableRegion::FirstCol));
        let grid = Grid {
            rows: nrows,
            cols: table.grid.len().max(span_cols),
            header_rows,
            row_band: band(table.props.row_band_size, styled_row_band),
            col_band: band(table.props.col_band_size, styled_col_band),
            col_band_from: usize::from(look.first_column && first_col_defined),
        };
        let props = table
            .props
            .own_styled()
            .over(style.as_ref().map(|s| s.props).unwrap_or_default());
        let of_table = spacing_twips(props.cell_spacing);
        let mut spacing: Vec<i32> = table
            .rows
            .iter()
            .map(|r| {
                spacing_twips(r.props.over_table(props).cell_spacing)
                    .or(of_table)
                    .unwrap_or(0)
            })
            .collect();
        if spacing.iter().all(|&s| s == 0) {
            spacing.clear();
        }
        Self {
            theme,
            style,
            look,
            grid,
            spacing,
            props,
        }
    }

    fn parts(&self) -> Option<&BTreeMap<TableRegion, TableStylePart>> {
        self.style.as_ref().map(|s| &s.parts)
    }

    /// The parts of the style that apply in `regions`, lowest first.
    fn parts_in(&self, regions: RegionSet) -> impl Iterator<Item = &TableStylePart> {
        let parts = self.parts();
        regions
            .iter()
            .filter_map(move |r| parts.and_then(|p| p.get(&r)))
    }

    /// The regions of the cell `table.rows[row].cells[cell]`.
    fn regions_at(&self, table: &Table, row: usize, cell: usize) -> Option<RegionSet> {
        let model = table.rows.get(row)?;
        let (_, col, span) = model.grid_extents().nth(cell)?;
        let pos = CellPos {
            row,
            last_row: row,
            col,
            span,
            sides: row_sides(model),
        };
        Some(cell_regions(&self.grid, &self.look, pos))
    }

    /// What a cell of `row` in `regions` is painted with where it says nothing
    /// itself: what the regions' `<w:shd>` say, the last one that says
    /// something, else the row's (issue #1062).
    fn shade_under(&self, row: &TableRow, regions: RegionSet) -> Option<Shade> {
        let of_row = || row.props.exceptions.as_deref()?.shade(self.theme);
        self.parts_in(regions)
            .filter_map(|p| p.shade(self.theme))
            .last()
            .or_else(of_row)
    }

    /// Issue #726 — the margins of `cell`, a cell of `row` in `regions`.
    fn margins(&self, row: &TableRow, regions: RegionSet, cell: &TableCell) -> ResolvedCellMargins {
        let of_regions = self
            .parts_in(regions)
            .filter_map(|p| p.cell_margins)
            .fold(row.props.over_table(self.props).cell_margins, |base, m| {
                m.over(base)
            });
        cell.props
            .cell_margins
            .map_or(of_regions, |own| own.over(of_regions))
            .resolved()
    }

    /// Issue #1061 — how the text of `cell` in `regions` runs.
    fn text(&self, regions: RegionSet, cell: &TableCell) -> CellTextFlow {
        cell.props.text.over(self.styled_text(regions))
    }

    /// ... and how the style has it run.
    fn styled_text(&self, regions: RegionSet) -> CellTextFlow {
        self.parts_in(regions)
            .fold(CellTextFlow::default(), |base, p| p.text.over(base))
    }

    /// Issue #726 — what the style gives row `row`.
    fn styled_row(&self, row: usize) -> StyledRowProps {
        let pos = CellPos {
            row,
            last_row: row,
            col: 0,
            span: 1,
            sides: (0, 0),
        };
        self.parts_in(cell_regions(&self.grid, &self.look, pos).of_row())
            .fold(StyledRowProps::default(), |base, p| p.row.over(base))
    }

    /// The table's own `<w:tblBorders>` over its style's.
    fn table_borders(&self, table: &Table) -> CellBorders {
        merged_borders(
            self.style.as_ref().and_then(|s| s.table_borders.clone()),
            table.props.borders.clone(),
        )
        .unwrap_or_default()
    }

    /// [`Self::borders_for_cells`] of a table whose borders are `frame`, in
    /// `row`, which may have its own (issue #1062).
    fn borders_in_row(&self, frame: &CellBorders, row: &TableRow) -> Option<CellBorders> {
        let own = row.own_table_borders()?.clone();
        let of_row = merged_borders(Some(frame.clone()), Some(own))?;
        Some(self.borders_for_cells(&of_row))
    }

    /// What `table_borders` give the cells: the perimeter to those at the
    /// table's sides, the lines between cells to the others. A cell that
    /// stands apart is at no side: it has the inside lines all around.
    fn borders_for_cells(&self, table_borders: &CellBorders) -> CellBorders {
        let b = table_borders.clone();
        if self.spacing.is_empty() {
            return b;
        }
        CellBorders {
            top: b.inside_h.clone(),
            left: b.inside_v.clone(),
            bottom: b.inside_h.clone(),
            right: b.inside_v.clone(),
            ..b
        }
    }

    /// Issue #988 — the lines across a cell in `regions` whose own
    /// `<w:tcBorders>` are `own`. They belong to the cell alone: no
    /// neighbour and no line of the table has a say.
    fn with_diagonals(
        &self,
        regions: RegionSet,
        own: Option<&CellBorders>,
        edges: CellBorders,
    ) -> CellBorders {
        let said = || {
            self.parts_in(regions)
                .filter_map(|p| p.borders.as_ref())
                .chain(own)
        };
        let last = |line: fn(&CellBorders) -> &Option<BorderStroke>| {
            said().filter_map(|b| line(b).as_ref()).last().cloned()
        };
        CellBorders {
            tl2br: last(|b| &b.tl2br),
            tr2bl: last(|b| &b.tr2bl),
            ..edges
        }
    }

    /// The paragraph / run layer of a cell in `regions`.
    fn layer(&self, regions: RegionSet) -> TableCellLayer {
        let Some(parts) = self.parts() else {
            return TableCellLayer::default();
        };
        let folded = TableStylePart::fold(regions.iter().filter_map(|r| parts.get(&r)));
        TableCellLayer {
            para: folded.para,
            run: folded.run,
        }
    }
}

/// The style cascade at one paragraph after another, each in its place: in a
/// cell with what the style of its table gives ([`DocumentTree::
/// table_layer_at`]). A command walks many cells of one table, so what the
/// style says is worked out once per kind of cell.
pub(crate) struct CellCascades<'a> {
    doc: &'a DocumentTree,
    cascade: StyleCascade<'a>,
    /// The table the walk is in, by its path.
    table: Option<(Vec<PathStep>, &'a Table, TableStyleScope<'a>)>,
    layers: HashMap<RegionSet, TableCellLayer>,
}

impl<'a> CellCascades<'a> {
    pub(crate) fn of(doc: &'a DocumentTree) -> Self {
        Self {
            doc,
            cascade: doc.style_cascade(),
            table: None,
            layers: HashMap::new(),
        }
    }

    /// The cascade for the paragraph at `path`.
    pub(crate) fn at(&mut self, path: &BlockPath) -> StyleCascade<'_> {
        let cascade = self.cascade;
        cascade.in_table_cell(self.layer_at(path))
    }

    fn layer_at(&mut self, path: &BlockPath) -> Option<&TableCellLayer> {
        let in_cell = |s: &PathStep| matches!(s, PathStep::Cell { .. });
        let at = path.steps.iter().rposition(in_cell)?;
        let PathStep::Cell { row, col } = path.steps[at] else {
            return None;
        };
        let table_path = &path.steps[..at];
        if self.table.as_ref().is_none_or(|(p, ..)| p != table_path) {
            let steps = table_path.to_vec();
            let table = self.doc.table_at_path(&BlockPath {
                steps: steps.clone(),
            })?;
            let scope = TableStyleScope::new(table, &self.doc.table_styles);
            self.table = Some((steps, table, scope));
            self.layers.clear();
        }
        let (_, table, scope) = self.table.as_ref()?;
        scope.style.as_ref()?;
        let regions = scope.regions_at(table, row as usize, col as usize)?;
        let layer = self.layers.entry(regions);
        let layer = layer.or_insert_with(|| scope.layer(regions));
        (!layer.is_empty()).then_some(&*layer)
    }
}

/// The grid column each cell of `row` starts at.
fn cell_starts(row: &TableRow) -> Vec<usize> {
    row.grid_extents().map(|(_, start, _)| start).collect()
}

/// Issue #986 — the first and the last grid column `row` has a cell on. A
/// row that begins further in or ends earlier than its table has its own
/// outline there: the lines at the sides of the table stand at the sides of
/// its rows (Word stores them per row).
fn row_sides(row: &TableRow) -> (usize, usize) {
    (
        usize::from(row.props.grid_before),
        row.cells_end().saturating_sub(1),
    )
}

/// Issue #356 — the paragraph / run layer of ONE cell, `table.rows[row]
/// .cells[cell]`, by the same rules as [`resolve_table_format`] without
/// resolving the rest of the table (the caret / toolbar read-back).
/// `None` when the cell does not exist or its style gives it nothing.
pub fn resolve_cell_layer(
    table: &Table,
    row: usize,
    cell: usize,
    styles: &HashMap<String, TableStyle>,
) -> Option<TableCellLayer> {
    let scope = TableStyleScope::new(table, styles);
    scope.style.as_ref()?;
    let layer = scope.layer(scope.regions_at(table, row, cell)?);
    (!layer.is_empty()).then_some(layer)
}

/// Issue #726 — what the style of `table` gives its row `row`: what the row
/// has unless it says otherwise itself ([`RowProperties::own_styled`]).
///
/// [`RowProperties::own_styled`]: crate::RowProperties::own_styled
pub(crate) fn row_style(
    table: &Table,
    row: usize,
    styles: &HashMap<String, TableStyle>,
) -> StyledRowProps {
    TableStyleScope::new(table, styles).styled_row(row)
}

/// Issue #1019 — the shading ONE cell paints, `table.rows[row].cells[cell]`,
/// by the rule of [`resolve_table_format`].
pub fn resolve_cell_shading<'a>(
    table: &Table,
    row: usize,
    cell: usize,
    styles: impl Into<TableStyles<'a>>,
) -> Option<[u8; 4]> {
    let styles = styles.into();
    let own = table.rows.get(row)?.cells.get(cell)?;
    let shade = own
        .props
        .own_shade(styles.theme)
        .or_else(|| cell_style_shade(table, row, cell, styles));
    Shade::painted(shade).map(|s| s.rgba)
}

/// Issue #955 — what the cell `table.rows[row].cells[cell]` is painted with
/// where it says nothing itself.
pub(crate) fn cell_style_shade<'a>(
    table: &Table,
    row: usize,
    cell: usize,
    styles: impl Into<TableStyles<'a>>,
) -> Option<Shade> {
    CellReader::new(table, styles).style_shade(table, row, cell)
}

/// Issue #726 — how the style of `table` aligns the text of the cell
/// `table.rows[row].cells[cell]` vertically.
pub(crate) fn cell_style_v_align(
    table: &Table,
    row: usize,
    cell: usize,
    styles: &HashMap<String, TableStyle>,
) -> Option<VerticalAlign> {
    let scope = TableStyleScope::new(table, styles);
    let regions = scope.regions_at(table, row, cell)?;
    scope.parts_in(regions).filter_map(|p| p.v_align).last()
}

/// Issue #1061 — what the style of `table` says about the text of the cell
/// `table.rows[row].cells[cell]`.
pub(crate) fn cell_style_text(
    table: &Table,
    row: usize,
    cell: usize,
    styles: &HashMap<String, TableStyle>,
) -> CellTextFlow {
    let scope = TableStyleScope::new(table, styles);
    let regions = scope.regions_at(table, row, cell);
    regions.map_or_else(CellTextFlow::default, |at| scope.styled_text(at))
}

/// Issue #864 — the edges of ONE cell, `table.rows[row].cells[cell]`, by
/// the rules of [`resolve_table_format`]: as the cell shows them, and as it
/// would without its own `<w:tcBorders>`. An edge on which a neighbour's
/// border wins is still reported as this cell's.
pub fn resolve_cell_borders<'a>(
    table: &Table,
    row: usize,
    cell: usize,
    styles: impl Into<TableStyles<'a>>,
) -> Option<(CellBorders, CellBorders)> {
    CellReader::new(table, styles).lines(table, row, cell)
}

/// The rules of [`resolve_table_format`] for single cells of ONE table; the
/// cells' own properties may change while it is held.
pub(crate) struct CellReader<'a> {
    scope: TableStyleScope<'a>,
    /// The table's own borders, and what they give its cells.
    frame: CellBorders,
    table_borders: CellBorders,
}

impl<'a> CellReader<'a> {
    pub(crate) fn new(table: &Table, styles: impl Into<TableStyles<'a>>) -> Self {
        let scope = TableStyleScope::new(table, styles);
        let frame = scope.table_borders(table);
        let table_borders = scope.borders_for_cells(&frame);
        Self {
            scope,
            frame,
            table_borders,
        }
    }

    /// [`TableFormat::is_spaced`].
    pub(crate) fn is_spaced(&self) -> bool {
        !self.scope.spacing.is_empty()
    }

    /// [`cell_style_shade`].
    pub(crate) fn style_shade(&self, table: &Table, row: usize, cell: usize) -> Option<Shade> {
        self.scope.shade_under(
            table.rows.get(row)?,
            self.scope.regions_at(table, row, cell)?,
        )
    }

    /// [`resolve_cell_borders`].
    pub(crate) fn lines(
        &self,
        table: &Table,
        row: usize,
        cell: usize,
    ) -> Option<(CellBorders, CellBorders)> {
        let scope = &self.scope;
        let model = table.rows.get(row)?;
        let own = model.cells.get(cell)?.props.borders.as_ref();
        let region = table.cell_region(row as u32, cell as u32)?;
        let pos = CellPos {
            row: region.top as usize,
            last_row: region.bottom as usize,
            col: region.left as usize,
            span: (region.right - region.left) as usize + 1,
            sides: row_sides(model),
        };
        let regions = cell_regions(&scope.grid, &scope.look, pos);
        let empty = BTreeMap::new();
        let parts = scope.parts().unwrap_or(&empty);
        let of_row = scope.borders_in_row(&self.frame, model);
        let table_borders = of_row.as_ref().unwrap_or(&self.table_borders);
        let edges = |own: Option<&CellBorders>| {
            let [top, left, bottom, right] =
                cell_edges(&scope.grid, pos, regions, parts, table_borders, own);
            let edges = CellBorders {
                top: top.stroke,
                left: left.stroke,
                bottom: bottom.stroke,
                right: right.stroke,
                ..CellBorders::default()
            };
            scope
                .with_diagonals(regions, own, edges)
                .in_theme(scope.theme)
        };
        Some((edges(own), edges(None)))
    }
}

/// Issue #356 — the text half of [`resolve_table_format`]: the regions and
/// the paragraph / run layer of each cell, for the consumers that read only
/// the text formatting (the cached-layout key, the accessibility mirror).
/// Same rules, same layers; everything else is left at its default.
pub fn resolve_table_layers(table: &Table, styles: &HashMap<String, TableStyle>) -> TableFormat {
    resolve_row_layers(table, styles, 0..table.rows.len())
}

/// [`resolve_table_layers`] for `rows` alone: the others say nothing.
pub fn resolve_row_layers(
    table: &Table,
    styles: &HashMap<String, TableStyle>,
    range: std::ops::Range<usize>,
) -> TableFormat {
    let scope = TableStyleScope::new(table, styles);
    let mut layers: Vec<TableCellLayer> = Vec::new();
    let mut layer_of: HashMap<RegionSet, usize> = HashMap::new();
    let mut rows: Vec<Vec<CellFormat>> = vec![Vec::new(); range.start];
    for (ri, row) in range.clone().zip(table.rows.range(range)) {
        let mut out = Vec::with_capacity(row.cells.len());
        let sides = row_sides(row);
        for (_, col, span) in row.grid_extents() {
            let pos = CellPos {
                row: ri,
                last_row: ri,
                col,
                span,
                sides,
            };
            let regions = cell_regions(&scope.grid, &scope.look, pos);
            let layer = *layer_of.entry(regions).or_insert_with(|| {
                layers.push(scope.layer(regions));
                layers.len() - 1
            });
            out.push(CellFormat {
                regions,
                layer,
                ..CellFormat::default()
            });
        }
        rows.push(out);
    }
    TableFormat {
        rows,
        layers,
        ..TableFormat::default()
    }
}

/// Issue #356 — the ONE table-style resolver: `table` under `styles`.
///
/// A table that names no style takes the default table style (when the
/// document has one); without any style the cells still get their
/// borders folded from the table's own `<w:tblBorders>`.
pub fn resolve_table_format<'a>(table: &Table, styles: impl Into<TableStyles<'a>>) -> TableFormat {
    let scope = TableStyleScope::new(table, styles);
    let (grid, look) = (&scope.grid, &scope.look);
    let nrows = table.rows.len();

    /* Each cell's position: grid column by the running span sum, the
    rows a vertical-merge Restart covers by the Continue cells below it
    at the same grid column. */
    let starts: Vec<Vec<usize>> = table.rows.iter().map(cell_starts).collect();
    let continues_at = |row: usize, col: usize| {
        starts
            .get(row)
            .and_then(|s| s.binary_search(&col).ok())
            .is_some_and(|i| table.rows[row].cells[i].props.v_merge == VMergeRole::Continue)
    };
    let mut positions: Vec<Vec<CellPos>> = Vec::with_capacity(nrows);
    for (ri, row) in table.rows.iter().enumerate() {
        let mut out = Vec::with_capacity(row.cells.len());
        let sides = row_sides(row);
        for (ci, cell) in row.cells.iter().enumerate() {
            let col = starts[ri][ci];
            let mut last_row = ri;
            if cell.props.v_merge == VMergeRole::Restart {
                while continues_at(last_row + 1, col) {
                    last_row += 1;
                }
            }
            out.push(CellPos {
                row: ri,
                last_row,
                col,
                span: usize::from(cell.props.grid_span.max(1)),
                sides,
            });
        }
        positions.push(out);
    }

    let frame = scope.table_borders(table);
    let table_borders = scope.borders_for_cells(&frame);
    let empty = BTreeMap::new();
    let parts = scope.parts().unwrap_or(&empty);

    let mut layers: Vec<TableCellLayer> = Vec::new();
    let mut layer_of: HashMap<RegionSet, usize> = HashMap::new();
    let mut rows: Vec<Vec<CellFormat>> = Vec::with_capacity(nrows);
    let mut edges: Vec<Vec<[Edge; 4]>> = Vec::with_capacity(nrows);
    for (ri, row) in table.rows.iter().enumerate() {
        let mut out = Vec::with_capacity(row.cells.len());
        let mut row_edges = Vec::with_capacity(row.cells.len());
        let of_row = scope.borders_in_row(&frame, row);
        let table_borders = of_row.as_ref().unwrap_or(&table_borders);
        for (ci, cell) in row.cells.iter().enumerate() {
            let pos = positions[ri][ci];
            let regions = cell_regions(grid, look, pos);
            let layer = *layer_of.entry(regions).or_insert_with(|| {
                layers.push(scope.layer(regions));
                layers.len() - 1
            });
            let styled = || scope.parts_in(regions);
            let shade = cell
                .props
                .own_shade(scope.theme)
                .or_else(|| scope.shade_under(row, regions));
            let shade = Shade::painted(shade);
            let v_align = cell
                .props
                .own_v_align()
                .or_else(|| styled().filter_map(|p| p.v_align).last());
            row_edges.push(cell_edges(
                grid,
                pos,
                regions,
                parts,
                table_borders,
                cell.props.borders.as_ref(),
            ));
            out.push(CellFormat {
                regions,
                shading: shade.map(|s| s.rgba),
                shade_lines: shade.and_then(|s| s.lines),
                layer,
                margins: scope.margins(row, regions, cell),
                v_align: v_align.unwrap_or_default(),
                text: scope.text(regions, cell),
                ..CellFormat::default()
            });
        }
        rows.push(out);
        edges.push(row_edges);
    }
    let continues =
        |r: usize, c: usize| table.rows[r].cells[c].props.v_merge == VMergeRole::Continue;
    if scope.spacing.is_empty() {
        cell_border_beats_table_border(&CellMap::new(&positions, &continues), &mut edges);
    }
    for (ri, row) in rows.iter_mut().enumerate() {
        for (ci, format) in row.iter_mut().enumerate() {
            let [top, left, bottom, right] = std::mem::take(&mut edges[ri][ci]);
            format.table_lines = [&top, &bottom].map(|e| e.source == EdgeSource::Table);
            let edges = CellBorders {
                top: top.stroke,
                left: left.stroke,
                bottom: bottom.stroke,
                right: right.stroke,
                ..CellBorders::default()
            };
            let own = table.rows[ri].cells[ci].props.borders.as_ref();
            format.borders = scope
                .with_diagonals(format.regions, own, edges)
                .in_theme(scope.theme);
        }
    }
    let row_formats = table
        .rows
        .iter()
        .enumerate()
        .map(|(ri, r)| RowFormat {
            place: r.props.own_place(scope.props),
            ..r.props.own_styled().over(scope.styled_row(ri)).resolved()
        })
        .collect();
    TableFormat {
        rows,
        layers,
        frame: frame.in_theme(scope.theme),
        row_formats,
        props: scope.props,
        spacing: scope.spacing,
    }
}

/// The conditions a cell at `pos` meets under `look`.
fn cell_regions(grid: &Grid, look: &TableLook, pos: CellPos) -> RegionSet {
    let mut set = RegionSet::default();
    set.insert(TableRegion::WholeTable);
    let first_row = pos.row < grid.header_rows;
    let last_row = look.last_row && grid.rows > 1 && pos.row + 1 == grid.rows;
    /* Issue #986 — the first and the last cell of a row are in the first
    and the last column, wherever the row begins and ends. */
    let first_col = look.first_column && pos.col <= pos.sides.0;
    let last_col = look.last_column && grid.cols > 1 && pos.last_col() >= pos.sides.1;
    if !look.no_v_band && grid.col_band > 0 && pos.col >= grid.col_band_from {
        let band = (pos.col - grid.col_band_from) / grid.col_band;
        set.insert(if band % 2 == 0 {
            TableRegion::Band1Vert
        } else {
            TableRegion::Band2Vert
        });
    }
    if !look.no_h_band && grid.row_band > 0 && !first_row {
        let band = (pos.row - grid.header_rows) / grid.row_band;
        set.insert(if band % 2 == 0 {
            TableRegion::Band1Horz
        } else {
            TableRegion::Band2Horz
        });
    }
    for (on, region) in [
        (first_col, TableRegion::FirstCol),
        (last_col, TableRegion::LastCol),
        (first_row, TableRegion::FirstRow),
        (last_row, TableRegion::LastRow),
        (first_row && last_col, TableRegion::NeCell),
        (first_row && first_col, TableRegion::NwCell),
        (last_row && last_col, TableRegion::SeCell),
        (last_row && first_col, TableRegion::SwCell),
    ] {
        if on {
            set.insert(region);
        }
    }
    set
}

/// Who set an edge: a table border (`<w:tblBorders>`) or a cell border
/// (a region's or the cell's own `<w:tcBorders>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum EdgeSource {
    #[default]
    Table,
    Cell,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Edge {
    stroke: Option<BorderStroke>,
    source: EdgeSource,
}

impl Edge {
    fn painted_cell_border(&self) -> bool {
        self.source == EdgeSource::Cell
            && self
                .stroke
                .as_ref()
                .is_some_and(|s| s.style != BorderStyle::None)
    }
}

/// The inclusive row / grid-column range of the region instance a cell
/// at `pos` belongs to.
fn region_extent(
    region: TableRegion,
    grid: &Grid,
    pos: CellPos,
) -> ((usize, usize), (usize, usize)) {
    let all_rows = (0, grid.rows.saturating_sub(1));
    let all_cols = (0, grid.cols.saturating_sub(1));
    let band_of = |at: usize, from: usize, size: usize, max: usize| {
        let size = size.max(1);
        let lo = from + (at.saturating_sub(from) / size) * size;
        (lo, (lo + size - 1).min(max))
    };
    match region {
        TableRegion::WholeTable => (all_rows, all_cols),
        TableRegion::FirstRow => ((0, grid.header_rows.saturating_sub(1)), all_cols),
        TableRegion::LastRow => ((pos.row, pos.row), all_cols),
        TableRegion::Band1Horz | TableRegion::Band2Horz => (
            band_of(pos.row, grid.header_rows, grid.row_band, all_rows.1),
            all_cols,
        ),
        TableRegion::FirstCol | TableRegion::LastCol => (all_rows, (pos.col, pos.last_col())),
        TableRegion::Band1Vert | TableRegion::Band2Vert => (
            all_rows,
            band_of(pos.col, grid.col_band_from, grid.col_band, all_cols.1),
        ),
        TableRegion::NeCell | TableRegion::NwCell | TableRegion::SeCell | TableRegion::SwCell => {
            ((pos.row, pos.last_row), (pos.col, pos.last_col()))
        }
    }
}

/// A region's (or the table's) border set mapped onto the four edges of
/// a cell at `pos` inside the extent `(rows, cols)`: an edge on the
/// extent's boundary takes the matching outer edge, an edge inside it
/// `insideH` / `insideV`. The side of a row that begins further in or ends
/// earlier (issue #986) is on the boundary of what reaches over it.
fn mapped_edges(
    b: &CellBorders,
    pos: CellPos,
    (rows, cols): ((usize, usize), (usize, usize)),
) -> [Option<BorderStroke>; 4] {
    let top = if pos.row <= rows.0 {
        &b.top
    } else {
        &b.inside_h
    };
    let bottom = if pos.last_row >= rows.1 {
        &b.bottom
    } else {
        &b.inside_h
    };
    let left = if pos.col <= cols.0.max(pos.sides.0) {
        &b.left
    } else {
        &b.inside_v
    };
    let right = if pos.last_col() >= cols.1.min(pos.sides.1) {
        &b.right
    } else {
        &b.inside_v
    };
    [top.clone(), left.clone(), bottom.clone(), right.clone()]
}

/// The four edges (`[top, left, bottom, right]`) of one cell, lowest
/// level first: the table borders, each region's `<w:tcBorders>` by
/// precedence, the cell's own `<w:tcBorders>`.
fn cell_edges(
    grid: &Grid,
    pos: CellPos,
    regions: RegionSet,
    parts: &BTreeMap<TableRegion, TableStylePart>,
    table_borders: &CellBorders,
    own: Option<&CellBorders>,
) -> [Edge; 4] {
    let whole = region_extent(TableRegion::WholeTable, grid, pos);
    let mut edges: [Edge; 4] = mapped_edges(table_borders, pos, whole).map(|stroke| Edge {
        stroke,
        source: EdgeSource::Table,
    });
    let overlay = |strokes: [Option<BorderStroke>; 4], edges: &mut [Edge; 4]| {
        for (edge, stroke) in edges.iter_mut().zip(strokes) {
            if stroke.is_some() {
                *edge = Edge {
                    stroke,
                    source: EdgeSource::Cell,
                };
            }
        }
    };
    for region in regions.iter() {
        if let Some(b) = parts.get(&region).and_then(|p| p.borders.as_ref()) {
            overlay(
                mapped_edges(b, pos, region_extent(region, grid, pos)),
                &mut edges,
            );
        }
    }
    if let Some(b) = own {
        overlay(
            [
                b.top.clone(),
                b.left.clone(),
                b.bottom.clone(),
                b.right.clone(),
            ],
            &mut edges,
        );
    }
    edges
}

/// Which cell stands where, read off the cells alone: a file can claim
/// thousands of grid columns for every row, so nothing here is as large as
/// the grid (issue #1020).
struct CellMap<'a> {
    positions: &'a [Vec<CellPos>],
    /// Per cell the one that shows there: itself, or the first cell of the
    /// vertical merge it continues; `None` for a continuation of nothing.
    owners: Vec<Vec<Option<(usize, usize)>>>,
}

impl<'a> CellMap<'a> {
    fn new(positions: &'a [Vec<CellPos>], continues: &dyn Fn(usize, usize) -> bool) -> Self {
        let mut owners: Vec<Vec<Option<(usize, usize)>>> = Vec::with_capacity(positions.len());
        for (ri, row) in positions.iter().enumerate() {
            let here = (0..row.len())
                .map(|ci| {
                    if !continues(ri, ci) {
                        return Some((ri, ci));
                    }
                    let above = ri.checked_sub(1)?;
                    let i = positions[above]
                        .binary_search_by_key(&row[ci].col, |p| p.col)
                        .ok()?;
                    let (r, c) = owners[above][i]?;
                    /* An ordinary cell above starts no merge. */
                    (positions[r][c].last_row >= ri).then_some((r, c))
                })
                .collect();
            owners.push(here);
        }
        Self { positions, owners }
    }

    /// The cells that show in row `row` over grid columns `from ..= to`, one
    /// after the other; `false` when some of it has no cell at all.
    fn along_row(&self, row: usize, from: usize, to: usize, out: &mut Vec<(usize, usize)>) -> bool {
        let cells = &self.positions[row];
        let mut covered = from;
        let first = cells.partition_point(|p| p.last_col() < from);
        for (i, p) in cells.iter().enumerate().skip(first) {
            if p.col > to {
                break;
            }
            let Some(owner) = self.owners[row][i].filter(|_| p.col <= covered) else {
                return false;
            };
            if out.last() != Some(&owner) {
                out.push(owner);
            }
            covered = p.last_col() + 1;
        }
        covered > to
    }

    /// The cells across edge `side` of the cell at `pos`; `None` where the
    /// edge, or a part of it, has no cell on its other side.
    fn across(&self, pos: CellPos, side: usize) -> Option<Vec<(usize, usize)>> {
        let mut out = Vec::new();
        let last = pos.last_row.min(self.positions.len().saturating_sub(1));
        let whole = match side {
            TOP => self.along_row(pos.row.checked_sub(1)?, pos.col, pos.last_col(), &mut out),
            BOTTOM if last + 1 < self.positions.len() => {
                self.along_row(last + 1, pos.col, pos.last_col(), &mut out)
            }
            LEFT => {
                let col = pos.col.checked_sub(1)?;
                (pos.row..=last).all(|r| self.along_row(r, col, col, &mut out))
            }
            RIGHT => {
                let col = pos.last_col() + 1;
                (pos.row..=last).all(|r| self.along_row(r, col, col, &mut out))
            }
            _ => false,
        };
        whole.then_some(out)
    }
}

/// The edges of a cell, as [`cell_edges`] orders them.
const TOP: usize = 0;
const LEFT: usize = 1;
const BOTTOM: usize = 2;
const RIGHT: usize = 3;

/// On an edge two cells share, an explicitly painted CELL border beats a
/// TABLE border: the table-sourced side is cleared so only the cell
/// border paints. Applied only when every cell across the edge agrees (a
/// partial overlap keeps both and the paint order decides). Vertical-
/// merge continuations own nothing and are skipped.
fn cell_border_beats_table_border(cells: &CellMap<'_>, edges: &mut [Vec<[Edge; 4]>]) {
    let mut cleared: Vec<(usize, usize, usize)> = Vec::new();
    for (ri, row) in cells.positions.iter().enumerate() {
        for (ci, &pos) in row.iter().enumerate() {
            if cells.owners[ri][ci] != Some((ri, ci)) {
                continue;
            }
            for side in [TOP, LEFT, BOTTOM, RIGHT] {
                if edges[ri][ci][side].source != EdgeSource::Table {
                    continue;
                }
                /* TOP and BOTTOM, LEFT and RIGHT face each other. */
                let facing = (side + 2) % 4;
                if cells.across(pos, side).is_some_and(|across| {
                    across
                        .iter()
                        .all(|&(r, c)| edges[r][c][facing].painted_cell_border())
                }) {
                    cleared.push((ri, ci, side));
                }
            }
        }
    }
    for (ri, ci, side) in cleared {
        edges[ri][ci][side].stroke = None;
    }
}
