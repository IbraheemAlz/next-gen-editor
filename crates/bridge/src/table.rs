//! Issue #864 — the wire shapes of the table tools: the parts a Table
//! Properties change is made of (the optional fields of
//! [`crate::TablePropertiesPatch`]) and what the dialog reads back
//! ([`TablePropertiesReport`], the answer to
//! [`crate::Command::GetTableProperties`]).
//!
//! Measures are in points, percentages in percent. Rows and columns are
//! the table's own; a column is a GRID column, as in every table command
//! (issue #484), and a range is inclusive and unordered. In a patch an
//! absent field leaves the property alone. In the report an absent value
//! means the selected rows / columns / cells do not agree — Word shows an
//! empty box, and a box left empty sends nothing.

use serde::{Deserialize, Serialize};
use tsify_next::Tsify;

use crate::command::BridgeCellBorders;
use crate::common::{Alignment, BlockPath, Color};

/// `<w:tblPr><w:jc>` — where a table stands between the margins, in reading
/// direction (`Start` is the right margin of a right-to-left table).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum TableAlignment {
    #[default]
    Start,
    Center,
    End,
}

/// A preferred width: the table's `<w:tblW>` or a column's `<w:tcW>`.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TableWidth {
    /// No preferred width ("Preferred width" unticked): the columns decide
    /// the table's width, the content a column's.
    #[default]
    Auto,
    Points {
        points: f32,
    },
    /// A table's share of the room between the margins (or of its host
    /// cell), a column's share of its table.
    Percent {
        percent: f32,
    },
}

/// `<w:trHeight>`.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TableRowHeight {
    /// No height ("Specify height" unticked): the content decides.
    #[default]
    Auto,
    AtLeast {
        points: f32,
    },
    Exactly {
        points: f32,
    },
}

/// `<w:tcPr><w:vAlign>`.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum CellVerticalAlignment {
    #[default]
    Top,
    Center,
    Bottom,
}

/// Issue #1061 — `<w:tcPr><w:textDirection>`: which way the text of a cell is
/// turned.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum CellTextDirection {
    #[default]
    Horizontal,
    /// From the top to the bottom of the cell (Word's "Rotate all text 90°").
    Down,
    /// From the bottom to the top ("Rotate all text 270°").
    Up,
}

/// What fills a cell. `None` is "No Color": nothing, whatever the table style
/// paints there (issue #955).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CellFill {
    #[default]
    None,
    Color {
        color: Color,
    },
}

/// Issue #919 — the room between a cell's lines and its text. `start` and
/// `end` follow the table's direction: `start` is the right side of a
/// right-to-left table.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct CellMarginSides {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub top: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub start: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub bottom: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub end: Option<f32>,
}

/// Issue #919 — where cells take their margins from.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CellMarginsPatch {
    /// "Same as the whole table": the cells lose their `<w:tcMar>`.
    #[default]
    Table,
    /// The sides given become the cells' own.
    Own { margins: CellMarginSides },
}

/// `<w:tblLook>` — the six "Table Style Options" of Word: which parts of
/// its style a table shows.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct TableStyleOptions {
    pub header_row: bool,
    pub total_row: bool,
    pub banded_rows: bool,
    pub first_column: bool,
    pub last_column: bool,
    pub banded_columns: bool,
}

/// Where the gallery lists a table style: the document's own styles, then
/// Word's three families.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableStyleSection {
    Document,
    Plain,
    Grid,
    List,
}

/// One tile of the table style gallery: a [`TABLE_STYLE_TILE_SIZE`] square
/// sample table, formatted by the engine's own resolver.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq)]
pub struct TableStyleTile {
    /// `w:styleId`, what [`crate::Command::ApplyTableStyle`] takes.
    pub id: String,
    /// Word's display name ("Grid Table 4 Accent 1").
    pub name: String,
    pub section: TableStyleSection,
    /// Row by row.
    pub cells: Vec<TableStyleTileCell>,
}

/// Rows and columns of a [`TableStyleTile`].
pub const TABLE_STYLE_TILE_SIZE: usize = 5;

/// One cell of a tile. Colours are CSS (`#RRGGBB`); absent = nothing drawn.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
pub struct TableStyleTileCell {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub fill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub text: Option<String>,
    pub bold: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub top: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub bottom: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub end: Option<String>,
}

/// What [`crate::Command::DistributeTable`] makes even.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum TableAxis {
    Rows,
    Columns,
}

/// Word's three AutoFit behaviours.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum TableAutoFit {
    /// The columns are as wide as their text.
    Contents,
    /// The table is as wide as the text area.
    Window,
    /// The columns keep the widths they have.
    Fixed,
}

/// How [`crate::Command::SortTable`] reads a column.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum TableSortKind {
    #[default]
    Text,
    Number,
    Date,
}

/// One "Sort by" / "Then by" line of Word's Sort dialog.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct TableSortKey {
    /// Grid column.
    pub column: u32,
    pub kind: TableSortKind,
    pub descending: bool,
}

/// Issues #920 / #921 — what stands between the fields of a line of text.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TextSeparator {
    /// Nothing: every paragraph is one field.
    #[default]
    Paragraph,
    Tab,
    Comma,
    /// One character.
    Other {
        character: char,
    },
}

/// [`TableSortKey`] for paragraphs.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct ParagraphSortKey {
    /// Counted from 0; absent = the whole paragraph.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub field: Option<u32>,
    pub kind: TableSortKind,
    pub descending: bool,
}

/// The paragraphs the selection reaches, as [`crate::Command::GetTextFields`]
/// reads them: with each separator, the most fields one of them has.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextFieldsReport {
    pub paragraphs: u32,
    pub tabs: u32,
    pub commas: u32,
    /// With the character asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub other: Option<u32>,
}

/// The Row part of a Table Properties change: rows `from ..= to`.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct TableRowsPatch {
    pub from: u32,
    pub to: u32,
    /// `<w:tblHeader>` — "Repeat as header row at the top of each page".
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub header: Option<bool>,
    /// "Allow row to break across pages" (`false` writes `<w:cantSplit>`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub allow_break: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub height: Option<TableRowHeight>,
}

/// The Column part of a Table Properties change: the preferred width of
/// grid columns `from ..= to`.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct TableColumnsPatch {
    pub from: u32,
    pub to: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub width: Option<TableWidth>,
}

/// The Cell part of a Table Properties change: every cell of a rectangle.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct TableCellsPatch {
    pub from_row: u32,
    pub from_col: u32,
    pub to_row: u32,
    pub to_col: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub vertical: Option<CellVerticalAlignment>,
    /// The alignment of every paragraph in the cells (the other half of
    /// Word's nine alignment buttons).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub horizontal: Option<Alignment>,
    /// As [`crate::Command::SetCellShading`].
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub fill: Option<CellFill>,
    /// The lines of each cell: an absent one stays as it is, a stroke of style
    /// `None` takes it away. A cell beside the rectangle follows on the side
    /// it shares (issue #954).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub borders: Option<BridgeCellBorders>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub margins: Option<CellMarginsPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub text_direction: Option<CellTextDirection>,
}

/// Issue #864 — the table the selection is in, as the Table Properties
/// dialog and the table menus show it. The measures the document LAYS OUT
/// (`*_shown_pt`) seed a box whose property is automatic; they are absent
/// when the engine has no layout yet.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
pub struct TablePropertiesReport {
    /// The innermost table holding the selection.
    pub table_path: BlockPath,
    pub row_count: u32,
    /// Grid columns.
    pub column_count: u32,
    /// The selected rectangle (the caret's cell for a text selection),
    /// merged cells whole.
    pub from_row: u32,
    pub from_col: u32,
    pub to_row: u32,
    pub to_col: u32,

    pub alignment: TableAlignment,
    /// `<w:tblInd>`: the indent from the start margin (start-aligned
    /// tables only).
    pub indent_pt: f32,
    pub width: TableWidth,
    /// The table's style; absent when it names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub style_id: Option<String>,
    pub style_options: TableStyleOptions,
    /// `false` for `<w:tblLayout w:type="fixed"/>`.
    pub autofit: bool,
    pub bidi_visual: bool,
    /// `false` when cells are merged across rows: such a table cannot be
    /// sorted.
    pub sortable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub width_shown_pt: Option<f32>,
    /// The table's style draws the first row as a heading.
    #[serde(default)]
    pub draws_heading_row: bool,
    /// The table's margins for its cells, all four.
    #[serde(default)]
    pub default_margins: CellMarginSides,

    /// The selected rows repeat at the top of each page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub header: Option<bool>,
    /// How many rows, counted from the first, repeat.
    pub header_rows: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub allow_break: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub row_height: Option<TableRowHeight>,
    /// The laid-out height the selected rows share.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub row_height_shown_pt: Option<f32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub column_width: Option<TableWidth>,
    /// The laid-out width the selected columns share.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub column_width_shown_pt: Option<f32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub vertical: Option<CellVerticalAlignment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub horizontal: Option<Alignment>,
    /// What fills the selected cells, whoever gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub fill: Option<CellFill>,
    /// The lines one sees around and across the selected cells, whichever of
    /// two cells a line comes from.
    pub borders: BridgeCellBorders,
    /// The margins the selected cells have, whoever gives them.
    #[serde(default)]
    pub margins: CellMarginSides,
    /// The selected cells have margins of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub own_margins: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub text_direction: Option<CellTextDirection>,
}

/// Issue #1175 — a line of a table that the pointer can drag
/// ([`crate::Command::MoveTableLine`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TableLine {
    /// The line behind a grid column, in reading direction. Behind the last
    /// one it is the end of the table.
    BehindColumn { col: u32 },
    /// The line under a row.
    UnderRow { row: u32 },
}

/// Issue #1175 — a table on one page as the pointer meets it
/// ([`crate::Event::TableFrames`]). Every place is in device px from the
/// page's upper left corner; left and right are the page's.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
pub struct TableFrame {
    pub table_path: BlockPath,
    /// Its first column is the rightmost one (`<w:bidiVisual>`).
    pub rtl: bool,
    pub left: f32,
    pub right: f32,
    /// What stands of its rows on this page, from above.
    pub rows: Vec<TableFrameRow>,
}

/// One row of a [`TableFrame`], or the part of it on this page.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
pub struct TableFrameRow {
    /// The row of the table; the copy of a heading row names the row it
    /// repeats.
    pub row: u32,
    pub top: f32,
    pub bottom: f32,
    /// A heading row's copy on top of a later page.
    pub repeated: bool,
    /// A page or column break cuts the row, and it goes on behind this part:
    /// the line here is not the one under the row, nobody drags it.
    pub cut: bool,
    pub cells: Vec<TableFrameCell>,
}

/// One cell of a [`TableFrameRow`].
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
pub struct TableFrameCell {
    /// Its first and its last grid column.
    pub from: u32,
    pub to: u32,
    pub left: f32,
    pub right: f32,
    /// Merged with the cell below: there is no line between them.
    pub joined: bool,
}
