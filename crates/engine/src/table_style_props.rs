//! Issue #726 — what a table style says about a table, its rows and its
//! cells besides text, fills and lines: `<w:tblPr>` (alignment, indent, cell
//! margins, cell spacing, layout), `<w:trPr>` (header row, page breaks,
//! height) and `<w:tcPr>` (cell margins, vertical alignment).
//!
//! [`crate::resolve_table_format`] folds them with the table's own ones; the
//! layout, the read-back and the commands read its answer
//! ([`crate::TableFormat`], [`RowFormat`], [`crate::CellFormat`]) and never a
//! property of the table alone. A property the table states although it is
//! the default (`<w:tblInd w:w="0"/>`, `<w:tblHeader w:val="0"/>`) overrides
//! the style's: the `own_*` readers here say what it states.

use crate::table_style::{CellFormat, TableFormat, TableStyle, fold_table_style};
use crate::{
    Alignment, BorderStroke, BorderStyle, CellBorders, CellMargins, CellProperties, CellWidth,
    DocumentSettings, DocumentTree, ResolvedCellMargins, RowHeight, RowPlace, RowProperties, Table,
    TableLayout, TableProperties, VerticalAlign,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// The style-level `<w:tblPr>` of a table style, its borders, band sizes and
/// direction aside.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq)]
#[serde(default)]
pub struct StyledTableProps {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alignment: Option<Alignment>,
    /// `<w:tblInd>`, twips.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indent_twips: Option<i32>,
    pub cell_margins: CellMargins,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell_spacing: Option<CellWidth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<TableLayout>,
}

impl StyledTableProps {
    /// `self` where it says something, else `base`.
    #[must_use]
    pub fn over(self, base: Self) -> Self {
        Self {
            alignment: self.alignment.or(base.alignment),
            indent_twips: self.indent_twips.or(base.indent_twips),
            cell_margins: self.cell_margins.over(base.cell_margins),
            cell_spacing: self.cell_spacing.or(base.cell_spacing),
            layout: self.layout.or(base.layout),
        }
    }

    /// What `self`, a table's resolved properties, has beside its `own`: its
    /// style's part. The margins are the ones shown, a 0 nobody named too.
    pub(crate) fn beside(self, own: Self) -> Self {
        let edge = |shown: Option<i32>, own: Option<i32>| match own {
            None => Some(shown.unwrap_or(0)),
            Some(_) => None,
        };
        let (m, o) = (self.cell_margins, own.cell_margins);
        Self {
            alignment: self.alignment.filter(|_| own.alignment.is_none()),
            indent_twips: self.indent_twips.filter(|_| own.indent_twips.is_none()),
            cell_margins: CellMargins {
                top_twips: edge(m.top_twips, o.top_twips),
                left_twips: edge(m.left_twips, o.left_twips),
                bottom_twips: edge(m.bottom_twips, o.bottom_twips),
                right_twips: edge(m.right_twips, o.right_twips),
            },
            cell_spacing: self.cell_spacing.filter(|_| own.cell_spacing.is_none()),
            layout: self.layout.filter(|_| own.layout.is_none()),
        }
    }

    /// `self` where it looks other than `here`.
    pub(crate) fn unlike(self, here: Self) -> Self {
        let edge = |v: Option<i32>, here: Option<i32>| v.filter(|&v| v != here.unwrap_or(0));
        let (m, h) = (self.cell_margins, here.cell_margins);
        Self {
            alignment: self
                .alignment
                .filter(|&a| a != here.alignment.unwrap_or(Alignment::Start)),
            indent_twips: edge(self.indent_twips, here.indent_twips),
            cell_margins: CellMargins {
                top_twips: edge(m.top_twips, h.top_twips),
                left_twips: edge(m.left_twips, h.left_twips),
                bottom_twips: edge(m.bottom_twips, h.bottom_twips),
                right_twips: edge(m.right_twips, h.right_twips),
            },
            cell_spacing: self
                .cell_spacing
                .filter(|_| self.cell_spacing != here.cell_spacing),
            layout: self
                .layout
                .filter(|&l| l != here.layout.unwrap_or_default()),
        }
    }
}

/// The `<w:trPr>` of one part of a table style.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq)]
#[serde(default)]
pub struct StyledRowProps {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cant_split: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<RowHeight>,
}

impl StyledRowProps {
    #[must_use]
    pub fn over(self, base: Self) -> Self {
        Self {
            header: self.header.or(base.header),
            cant_split: self.cant_split.or(base.cant_split),
            height: self.height.or(base.height),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// What a row given these has.
    pub(crate) fn resolved(self) -> RowFormat {
        RowFormat {
            header: self.header.unwrap_or(false),
            cant_split: self.cant_split.unwrap_or(false),
            height: self.height.filter(|h| *h != RowHeight::Auto),
            place: None,
        }
    }
}

/// What a row has, its table's style included.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RowFormat {
    pub header: bool,
    pub cant_split: bool,
    /// `None`: as high as its content.
    pub height: Option<RowHeight>,
    /// Issue #1062 — where it stands, when that is not its table's place.
    pub place: Option<RowPlace>,
}

impl RowFormat {
    /// What the row has beside its `own` properties: its style's part.
    pub(crate) fn beside(self, own: StyledRowProps) -> StyledRowProps {
        StyledRowProps {
            header: Some(true).filter(|_| self.header && own.header.is_none()),
            cant_split: Some(true).filter(|_| self.cant_split && own.cant_split.is_none()),
            height: self.height.filter(|_| own.height.is_none()),
        }
    }
}

impl From<ResolvedCellMargins> for CellMargins {
    fn from(m: ResolvedCellMargins) -> Self {
        Self {
            top_twips: Some(m.top_twips),
            left_twips: Some(m.left_twips),
            bottom_twips: Some(m.bottom_twips),
            right_twips: Some(m.right_twips),
        }
    }
}

impl CellMargins {
    /// The margins of a table made here: Word's 0.075 in at the sides, which
    /// its own `Normal Table` style gives every table. A table of a document
    /// nobody states any margin in has none (issue #925).
    pub const STOCK: CellMargins = CellMargins {
        top_twips: None,
        left_twips: Some(108),
        bottom_twips: None,
        right_twips: Some(108),
    };

    /// `self` where it says something, edge by edge, else `base`: a
    /// `<w:tcMar>` with only its sides leaves top and bottom to the table.
    #[must_use]
    pub fn over(self, base: Self) -> Self {
        Self {
            top_twips: self.top_twips.or(base.top_twips),
            left_twips: self.left_twips.or(base.left_twips),
            bottom_twips: self.bottom_twips.or(base.bottom_twips),
            right_twips: self.right_twips.or(base.right_twips),
        }
    }

    /// The sides on which `self` says something else than `base`.
    #[must_use]
    pub(crate) fn without(self, base: Self) -> Self {
        let other = |side: Option<i32>, base: Option<i32>| side.filter(|_| side != base);
        Self {
            top_twips: other(self.top_twips, base.top_twips),
            left_twips: other(self.left_twips, base.left_twips),
            bottom_twips: other(self.bottom_twips, base.bottom_twips),
            right_twips: other(self.right_twips, base.right_twips),
        }
    }

    /// The margins these come to. Issue #925 — an edge nobody named is 0:
    /// measured in Word (ECMA-376 §17.4.42 names 115 twips).
    pub fn resolved(self) -> ResolvedCellMargins {
        ResolvedCellMargins {
            top_twips: self.top_twips.unwrap_or(0),
            left_twips: self.left_twips.unwrap_or(0),
            bottom_twips: self.bottom_twips.unwrap_or(0),
            right_twips: self.right_twips.unwrap_or(0),
        }
    }
}

impl TableProperties {
    /// The `<w:tblInd>` the table states itself, twips.
    pub fn own_indent(&self) -> Option<i32> {
        (self.indent_stated || self.indent_twips != 0).then_some(self.indent_twips)
    }

    /// The `<w:tblLayout>` the table states itself.
    pub fn own_layout(&self) -> Option<TableLayout> {
        match self.layout {
            TableLayout::Fixed => Some(TableLayout::Fixed),
            TableLayout::Autofit => self.autofit_stated.then_some(TableLayout::Autofit),
        }
    }

    /// What the table states itself of the properties its style may give it.
    pub fn own_styled(&self) -> StyledTableProps {
        StyledTableProps {
            alignment: self.alignment,
            indent_twips: self.own_indent(),
            cell_margins: self.cell_margins,
            cell_spacing: self.cell_spacing,
            layout: self.own_layout(),
        }
    }

    /// Make the table state exactly `own`, the inverse of
    /// [`Self::own_styled`].
    pub fn state(&mut self, own: StyledTableProps) {
        self.alignment = own.alignment;
        self.indent_twips = own.indent_twips.unwrap_or(0);
        self.indent_stated = own.indent_twips == Some(0);
        self.cell_margins = own.cell_margins;
        self.cell_spacing = own.cell_spacing;
        self.layout = own.layout.unwrap_or_default();
        self.autofit_stated = own.layout == Some(TableLayout::Autofit);
    }
}

impl RowProperties {
    /// What the row states itself of the properties its table's style may
    /// give it.
    pub fn own_styled(&self) -> StyledRowProps {
        let stated = |on: bool, off: bool| (on || off).then_some(on);
        StyledRowProps {
            header: stated(self.header, self.header_off),
            cant_split: stated(self.cant_split, self.cant_split_off),
            height: self.height,
        }
    }

    /// Make the row state exactly `own`, the inverse of [`Self::own_styled`].
    pub fn state(&mut self, own: StyledRowProps) {
        self.header = own.header == Some(true);
        self.header_off = own.header == Some(false);
        self.cant_split = own.cant_split == Some(true);
        self.cant_split_off = own.cant_split == Some(false);
        self.height = own.height;
    }
}

impl CellProperties {
    /// The `<w:vAlign>` the cell states itself.
    pub fn own_v_align(&self) -> Option<VerticalAlign> {
        match self.v_align {
            VerticalAlign::Top => self.v_align_top.then_some(VerticalAlign::Top),
            stated => Some(stated),
        }
    }
}

impl TableStyle {
    /// Issue #726 — take from `read`, the same style as this build reads it,
    /// what a snapshot of an earlier build does not hold.
    pub fn complete_from(&mut self, read: &TableStyle) {
        self.props = self.props.over(read.props);
        for (region, from) in &read.parts {
            let part = self.parts.entry(*region).or_default();
            part.para.clone_from(&from.para);
            part.run.clone_from(&from.run);
            part.cell_margins = part.cell_margins.or(from.cell_margins);
            part.v_align = part.v_align.or(from.v_align);
            part.text = part.text.over(from.text);
            part.row = part.row.over(from.row);
            if part.shading_pattern.is_none() && part.shading == from.shading {
                part.shading_pattern.clone_from(&from.shading_pattern);
            }
            complete_lines(&mut part.borders, &from.borders);
        }
        complete_lines(&mut self.table_borders, &read.table_borders);
        self.parts.retain(|_, part| !part.is_empty());
    }
}

/// Issue #1060 — the colours of the theme `lines` name, from the same lines
/// as this build reads them.
fn complete_lines(lines: &mut Option<CellBorders>, read: &Option<CellBorders>) {
    if *lines == read.clone().map(|b| b.in_theme(None)) {
        lines.clone_from(read);
    }
}

/// Issue #925 — a table made here keeps its text off its lines, in this
/// document and in the file Word opens: where neither the table nor its style
/// names the side margins the table states Word's itself.
pub(crate) fn state_cell_margins(
    table: &mut TableProperties,
    styles: &HashMap<String, TableStyle>,
) {
    let style = fold_table_style(styles, table.table_style_id.as_deref());
    let named = table
        .cell_margins
        .over(style.map(|s| s.props.cell_margins).unwrap_or_default());
    let own = &mut table.cell_margins;
    if named.left_twips.is_none() {
        own.left_twips = CellMargins::STOCK.left_twips;
    }
    if named.right_twips.is_none() {
        own.right_twips = CellMargins::STOCK.right_twips;
    }
}

impl DocumentSettings {
    /// Issue #183 — the document's tables stand by their text, as Word laid
    /// them out before its 2013 mode ([`TableFormat::text_reach`]). From mode
    /// 15 on they stand by the outer side of their lines.
    pub fn tables_stand_by_text(&self) -> bool {
        self.compatibility_mode() < 15
    }
}

impl TableFormat {
    /// Issue #183 — how far the grid of a table that stands by its text
    /// reaches past the text area, in twips, at its start and its end: by its
    /// cell margins, so the text of its first column lines up with the text
    /// around it (measured in Word: the table's own `<w:tblCellMar>` counts).
    /// Where neither the table nor a style names an indent, not even 0, its
    /// first grid line stands at the margin instead (measured too).
    pub fn text_reach(&self) -> [i32; 2] {
        let m = self.props.cell_margins.resolved();
        let start = self.props.indent_twips.map_or(0, |_| m.left_twips);
        [start, m.right_twips]
    }

    /// How far its outermost lines stand outside its grid together, in twips:
    /// half of each, for single lines.
    fn line_reach(&self) -> i32 {
        let half = |edge: Option<&Option<BorderStroke>>| {
            edge.and_then(Option::as_ref)
                .filter(|s| s.style != BorderStyle::None)
                .map_or(0, |s| (i32::from(s.size_eighth_pt) * 5 + 2) / 4)
        };
        let sides = |row: &Vec<CellFormat>| {
            [
                half(row.first().map(|c| &c.borders.left)),
                half(row.last().map(|c| &c.borders.right)),
            ]
        };
        self.rows
            .iter()
            .map(sides)
            .fold([0; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])])
            .into_iter()
            .sum()
    }
}

impl DocumentTree {
    /// How wide the grid of `table` is, in twips, where the table fills a
    /// `band` twips wide place (100 %, a table made there): the outer sides of
    /// its lines stand at the edges of the band (issue #939), or its text
    /// does ([`DocumentSettings::tables_stand_by_text`]; never a `nested`
    /// table's, measured).
    pub(crate) fn filling_grid(&self, table: &Table, band: i32, nested: bool) -> i32 {
        let format = self.table_format(table);
        let width = if !nested && self.settings.tables_stand_by_text() {
            band + format.text_reach().iter().sum::<i32>()
        } else {
            band - format.line_reach()
        };
        width.max(1)
    }
}
