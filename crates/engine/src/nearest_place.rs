//! Issue #1104 — where a caret goes whose place is gone: to the nearest one
//! that is left, never across the document.

use crate::{Block, BlockPath, DocumentTree, LogicalPos, PathStep, parent_container_len};

impl DocumentTree {
    /// The position nearest to `pos`, whose path names no paragraph (any
    /// more). As deep as the path still leads: the start of the block or cell
    /// that stands there now; when nothing does, the end of the last block (a
    /// paragraph number too high is the last paragraph, at the offset asked
    /// for). `None` for an empty path and in a tree without any paragraph.
    pub fn nearest_position(&self, pos: &LogicalPos) -> Option<LogicalPos> {
        let mut steps = pos.path.steps.iter();
        let mut way = BlockPath { steps: Vec::new() };
        while let Some(&PathStep::Block(at)) = steps.next() {
            let blocks = parent_container_len(self, &way.clone().push(PathStep::Block(0)))?;
            let last = u32::try_from(blocks.checked_sub(1)?).ok()?;
            way = way.push(PathStep::Block(at.min(last)));
            if at > last {
                let end = self.last_position_in(&way)?;
                return Some(match steps.next() {
                    None => self.snap_pos(LogicalPos::new(end.path, pos.offset)),
                    Some(_) => end,
                });
            }
            let Some(Block::Table(table)) = self.block_at(&way) else {
                break;
            };
            let Some(&PathStep::Cell { row, col }) = steps.next() else {
                break;
            };
            let near_row = row.min((table.rows.len() as u32).checked_sub(1)?);
            let cells = table.rows[near_row as usize].cells.len() as u32;
            let near_col = col.min(cells.checked_sub(1)?);
            /* A cell that a merge covers shows nothing: its owner. */
            let left = table.grid_col_of(near_row, near_col)?;
            let (near_row, near_col) = table.owner_at_grid(near_row, left)?;
            let cell = PathStep::Cell {
                row: near_row,
                col: near_col as u32,
            };
            way = way.push(cell);
            if cell != (PathStep::Cell { row, col }) {
                break;
            }
        }
        match way.steps.last()? {
            PathStep::Cell { .. } => {
                let (first, _) = self.cell_paragraph_bounds(&way)?;
                Some(LogicalPos::new(first, 0))
            }
            PathStep::Block(_) => self.first_position_in(&way),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(steps: &[PathStep]) -> BlockPath {
        BlockPath {
            steps: steps.to_vec(),
        }
    }

    const fn cell(row: u32, col: u32) -> PathStep {
        PathStep::Cell { row, col }
    }

    /// `one`, a table of 2 x 2 (each cell its own name), `three`.
    fn doc() -> DocumentTree {
        let texts = ["one", "three"].map(str::to_string);
        let mut doc = DocumentTree::from_paragraphs(texts).insert_table(BlockPath::top(1), 2, 2);
        for (r, c) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let at = path(&[PathStep::Block(1), cell(r, c), PathStep::Block(0)]);
            doc = doc.insert_text(LogicalPos::new(at, 0), &format!("r{r}c{c}"));
        }
        doc
    }

    #[test]
    fn a_lost_place_gives_the_nearest_one() {
        use PathStep::Block as B;
        let doc = doc();
        for (from, to, offset) in [
            /* Past the last block, in the body and in a cell. */
            (path(&[B(9)]), path(&[B(2)]), 3),
            (path(&[B(9), cell(0, 0), B(0)]), path(&[B(2)]), 5),
            (
                path(&[B(1), cell(0, 1), B(4)]),
                path(&[B(1), cell(0, 1), B(0)]),
                3,
            ),
            /* Where the table was there is a paragraph now. */
            (path(&[B(2), cell(1, 1), B(0)]), path(&[B(2)]), 0),
            (path(&[B(0), cell(1, 1), B(0)]), path(&[B(0)]), 0),
            /* Where the paragraph was there is a table now. */
            (path(&[B(1)]), path(&[B(1), cell(0, 0), B(0)]), 0),
            /* A row or a column too far. */
            (
                path(&[B(1), cell(7, 1), B(0)]),
                path(&[B(1), cell(1, 1), B(0)]),
                0,
            ),
            (
                path(&[B(1), cell(0, 7), B(3)]),
                path(&[B(1), cell(0, 1), B(0)]),
                0,
            ),
        ] {
            let near = doc
                .nearest_position(&LogicalPos::new(from.clone(), 3))
                .expect("a place");
            assert_eq!(near, LogicalPos::new(to, offset), "from {from:?}");
        }
        let nowhere = LogicalPos::new(path(&[]), 0);
        assert_eq!(doc.nearest_position(&nowhere), None);
        let first = LogicalPos::new(path(&[B(0)]), 0);
        assert_eq!(DocumentTree::default().nearest_position(&first), None);
    }

    #[test]
    fn a_cell_a_merge_covers_gives_its_owner() {
        use PathStep::Block as B;
        let doc = doc().merge_cells(BlockPath::top(1), 0, 0, 1, 0);
        let covered = LogicalPos::new(path(&[B(1), cell(1, 0), B(5)]), 2);
        let near = doc.nearest_position(&covered);
        let owner = path(&[B(1), cell(0, 0), B(0)]);
        assert_eq!(near, Some(LogicalPos::new(owner, 0)));
    }
}
