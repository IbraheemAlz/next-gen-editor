//! Issue #1356 — one table made two (Word: Layout > Split Table).
//!
//! The rows from a row on go into a table of their own behind an empty
//! paragraph. Both have the style, look, widths, alignment and margins of the
//! one; heading rows that repeat stay with the first (what Word does with
//! them is not measured). A merged cell the cut goes through goes on in the
//! second table as a merged cell of its own. At the first row the empty
//! paragraph comes in front of the whole table. A content control around rows
//! is not cut. Of a table beside the text the first part keeps the place and
//! the second stands in the flow, below it (#1391, not measured in Word).

use crate::envelope;
use crate::table_convert::control_crosses;
use crate::table_insert::TableSeed;
use crate::{
    Block, BlockPath, ConvertRefusal, DocumentTree, LogicalPos, Paragraph, PathStep, Table,
    TextDirection,
};

impl DocumentTree {
    /// The table at `path` cut in front of row `row` (module docs), and the
    /// start of the empty paragraph.
    pub fn split_table(
        &self,
        path: &BlockPath,
        row: u32,
    ) -> Result<(Self, LogicalPos), ConvertRefusal> {
        let table = self.table_at_path(path).ok_or(ConvertRefusal::NoTable)?;
        let Some((&PathStep::Block(at), container)) = path.steps.split_last() else {
            return Err(ConvertRefusal::NoTable);
        };
        let (cut, count) = (row as usize, table.rows.len());
        if cut >= count {
            return Err(ConvertRefusal::NoTable);
        }
        let line = self.line_beside_row(table, cut);
        if cut == 0 {
            return self
                .with_line_above(container, at, line)
                .ok_or(ConvertRefusal::NoTable);
        }
        if control_crosses(&table.rows, cut, count - 1) {
            return Err(ConvertRefusal::Control);
        }
        let mut blocks = vec![
            Block::Table(table.with_rows(table.rows.part(0..cut))),
            Block::Paragraph(line),
            Block::Table(table.with_rows(table.rows.part(cut..count)).into_flow()),
        ];
        envelope::wrap(&mut blocks, table.body_xml.as_deref());
        let depth = path.steps.len();
        let moved = |pos: &LogicalPos| {
            let mut out = pos.clone();
            if !out.path.steps.starts_with(&path.steps) {
                return None;
            }
            if let Some(PathStep::Cell { row, .. }) = out.path.steps.get_mut(depth)
                && *row as usize >= cut
            {
                *row -= cut as u32;
                out.path.steps[depth - 1] = PathStep::Block(at + 2);
            }
            Some(out)
        };
        let doc = self
            .with_run_replaced(container, at, 1, blocks, moved)
            .ok_or(ConvertRefusal::NoTable)?;
        let mut steps = container.to_vec();
        steps.push(PathStep::Block(at + 1));
        Ok((doc, LogicalPos::new(BlockPath { steps }, 0)))
    }

    /// The empty paragraph: typed into, it looks as text at the start of row
    /// `row` would, and has its direction.
    fn line_beside_row(&self, table: &Table, row: usize) -> Paragraph {
        let mut line = self.new_paragraph();
        let first = table
            .rows
            .get(row)
            .and_then(|r| r.cells.first()?.blocks.first()?.as_paragraph());
        if let Some(first) = first {
            let rtl = first.direct_overrides.direction == Some(TextDirection::Rtl);
            TableSeed::at(self, first, 0, rtl).format(&mut line);
        }
        line
    }
}

#[cfg(test)]
#[path = "table_split_tests.rs"]
mod tests;
