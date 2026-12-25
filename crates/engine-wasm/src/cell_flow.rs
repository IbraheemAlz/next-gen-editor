//! Issue #1061 — what the text of a cell asks of its column and its row when
//! it is turned (`<w:textDirection>`), may not wrap (`<w:noWrap/>`) or fills
//! its cell (`<w:tcFitText/>`). `engine::CellFormat::text` says which; where
//! turned content lies in its cell is `layout::cell_turn`'s.
//!
//! - Turned lines run along the cell's height. An `exact` row gives them its
//!   own; every other one grows until the lines it wraps them to stand side by
//!   side in the column, and at least to the longest word. The column asks for
//!   the room of the lines nothing wraps.
//! - Text that may not wrap makes its column as wide as its longest line, as
//!   long as the table has the room; a column with a width of its own keeps
//!   that, and the others give way first.
//! - Text that fills its cell stands on one line per paragraph, exactly as
//!   wide as the column.
//!
//! None of this was measured in Word (ECMA-376 17.4.30, .68, .72 say no more).

use super::*;
use layout::CellTurn;

/// A line no text reaches the end of (`table_widths::paragraph_widths`).
const UNWRAPPED_TWIPS: i32 = table_widths::UNWRAPPED_TWIPS;
/// How often the search for the height of turned text halves its range.
const TURN_STEPS: usize = 9;

/// A cell of the table that is laid out, by row and cell.
#[derive(Clone, Copy)]
pub(crate) struct CellSpot<'a> {
    pub format: &'a engine::TableFormat,
    pub at: (usize, usize),
    pub cell: &'a engine::TableCell,
    /// The nesting level of the table.
    pub depth: u32,
}

impl<'a> CellSpot<'a> {
    fn text(&self) -> engine::CellTextFlow {
        self.format
            .cell(self.at.0, self.at.1)
            .map(|c| c.text)
            .unwrap_or_default()
    }

    fn layer(&self) -> Option<&'a engine::TableCellLayer> {
        self.format.layer(self.at.0, self.at.1)
    }

    /// Which way its text is turned. A cell that only goes on with a merge
    /// shows none.
    pub(crate) fn turn(&self) -> Option<engine::TextTurn> {
        let shows = self.cell.props.v_merge != engine::VMergeRole::Continue;
        self.text().turn().filter(|_| shows)
    }

    fn holds_a_table(&self) -> bool {
        self.cell.blocks.iter().any(|b| b.as_table().is_some())
    }

    /// Its content on lines `width` long, on its own shading (issue #1019).
    pub(crate) fn lay_out(&self, tl: &mut TableLayout<'_, '_>, width: f32) -> Vec<LayoutBlock> {
        let around = tl.sctx.ground;
        let shading = self.format.cell(self.at.0, self.at.1);
        tl.sctx = tl.sctx.on(shading.and_then(|f| f.shading));
        let blocks = if self.text().fits() && !self.holds_a_table() {
            self.fitted(tl, width)
        } else if self.turn().is_none() && story_wrap::holds_objects(&self.cell.blocks, false) {
            let blocks = &self.cell.blocks;
            story_wrap::lay_out_cell(tl, blocks, width, self.depth + 1, self.layer())
        } else {
            self.flow(tl, width)
        };
        tl.sctx.ground = around;
        blocks
    }

    /// Its blocks, nothing beside their lines.
    fn flow(&self, tl: &mut TableLayout<'_, '_>, width: f32) -> Vec<LayoutBlock> {
        let nothing = layout::WrapPlan::new();
        let (blocks, depth) = (&self.cell.blocks, self.depth + 1);
        layout_cell_blocks(tl, blocks, width, depth, self.layer(), &nothing)
    }

    /// `<w:tcFitText/>`: a line per paragraph, from indent to indent.
    fn fitted(&self, tl: &mut TableLayout<'_, '_>, width: f32) -> Vec<LayoutBlock> {
        let endless = twips_to_layout_px(UNWRAPPED_TWIPS, tl.scale);
        let blocks = &self.cell.blocks;
        /* No line is filled to a margin that is nowhere. */
        let around = tl.sctx;
        tl.sctx = around.measuring();
        let mut out = self.flow(tl, endless);
        tl.sctx = around;
        for (laid, block) in out.iter_mut().zip(blocks) {
            let (LayoutBlock::Paragraph(pb), engine::Block::Paragraph(p)) = (laid, block) else {
                continue;
            };
            let sctx = tl.sctx.in_cell(self.layer());
            let shown = sctx.cell_paragraph(p);
            let (start, end, first, hanging) = effective_layout_indents(&shown, tl.scale);
            pb.size.width = width.max(1.0);
            let first = first.max(0.0) - hanging.max(0.0) + pb.number_advance();
            for (i, line) in pb.lines.iter_mut().enumerate() {
                let lead = if i == 0 { first } else { 0.0 };
                let start = (start + lead).max(0.0);
                let left = if pb.direction == ShapingDirection::Rtl {
                    end.max(0.0)
                } else {
                    start
                };
                layout::fit_line(line, left, width - start - end.max(0.0));
            }
        }
        out
    }

    /// How long the lines of turned text are in a row that grows with them.
    /// A table among them is as long as it asks to be.
    pub(crate) fn asked_length(&self, tl: &mut TableLayout<'_, '_>, across: f32) -> f32 {
        let blocks = &self.cell.blocks;
        let (word, line) = measure_unbreakable_width_at(tl, blocks, self.depth + 1, self.layer());
        if self.holds_a_table() {
            return line.max(nested_asked_width(tl, blocks, self.depth + 1));
        }
        let stands = |tl: &mut TableLayout<'_, '_>, length: f32| {
            layout::stacked_height(&self.lay_out(tl, length)) <= across + 0.01
        };
        let (mut short, mut long) = (word.ceil(), line.ceil());
        if stands(tl, short) || !stands(tl, long) {
            return if stands(tl, short) { short } else { long };
        }
        for _ in 0..TURN_STEPS {
            if long - short < 0.5 {
                break;
            }
            let middle = (short + long) / 2.0;
            if stands(tl, middle) {
                long = middle;
            } else {
                short = middle;
            }
        }
        long
    }

    /// `(longest word, widest line)` as the cell's column has to hold them.
    pub(crate) fn widths(&self, tl: &mut TableLayout<'_, '_>) -> (f32, f32) {
        if self.turn().is_none() {
            let blocks = &self.cell.blocks;
            return measure_unbreakable_width_at(tl, blocks, self.depth + 1, self.layer());
        }
        let endless = match self.holds_a_table() {
            true => self.asked_length(tl, 0.0),
            false => twips_to_layout_px(UNWRAPPED_TWIPS, tl.scale),
        };
        let across = layout::stacked_height(&self.lay_out(tl, endless));
        (across, across)
    }

    /// The width its text has when nothing wraps that may not. `None`: all of
    /// it may.
    pub(crate) fn unwrapped(&self, line: f32) -> Option<f32> {
        let states = matches!(self.cell.props.width, Some(engine::CellWidth::Dxa(1..)));
        (self.text().keeps_its_lines() && self.turn().is_none() && !states).then_some(line)
    }

    /// Whether its column keeps the width the cell states until the others
    /// have given all they can.
    pub(crate) fn keeps_its_width(&self) -> bool {
        let states = matches!(self.cell.props.width, Some(engine::CellWidth::Dxa(1..)));
        self.text().keeps_its_lines() && states
    }
}

/// The turned cells of `rows`, the rows of the table from `first` on, with
/// lines as long as their final height, once the rows have theirs. A cell that holds a table keeps the length it asked
/// for: what is nested in it is laid out once.
pub(crate) fn fill_turned_cells(
    tl: &mut TableLayout<'_, '_>,
    plan: &TablePlan<'_>,
    rows: &mut [TableRowBox],
    first: usize,
) {
    for (r, row) in (first..).zip(rows) {
        if row.cells.iter().all(|c| c.turn.is_none()) {
            continue;
        }
        for (c, laid) in row.cells.iter_mut().enumerate() {
            let Some(CellTurn { way, length }) = laid.turn else {
                continue;
            };
            let room = laid.size.height - laid.padding_top - laid.padding_bottom;
            let room = room.max(0.0);
            if (room - length).abs() < 0.01 {
                continue;
            }
            let spot = CellSpot {
                format: &plan.styled.format,
                at: (r, c),
                cell: &plan.table.rows[r].cells[c],
                depth: plan.depth,
            };
            if !spot.holds_a_table() {
                laid.content = spot.lay_out(tl, room);
            }
            laid.turn = Some(CellTurn { way, length: room });
        }
    }
}

#[cfg(test)]
#[path = "cell_flow_tests.rs"]
pub(crate) mod tests;
