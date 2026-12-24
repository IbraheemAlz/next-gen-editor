//! Issue #833 — cells pasted over a table's cells take their places, one by
//! one, as in Word; the table grows where they run past its edge.

use std::collections::BTreeMap;

use crate::table_props::{even_columns, grid_sum, restate_cell_width, row_states_widths};
use crate::{
    Block, BlockPath, CellMove, CellProperties, CommentRange, DocumentTree, LogicalPos, PathStep,
    ReviewStamp, Table, TableCell, TableRow, VMergeRole, replace_block_in_top, row_extents,
    strip_section_marker,
};

/// `blocks` as a set of copied cells: one table, with nothing beside it but
/// the empty paragraphs some applications write around the cells they copy.
pub fn copied_cells(blocks: &[Block]) -> Option<&Table> {
    let mut cells = None;
    for block in blocks {
        match block {
            Block::Table(t) if cells.is_none() => cells = Some(t),
            block if is_blank(block) => {}
            _ => return None,
        }
    }
    cells.filter(|t| !t.rows.is_empty() && t.grid_width() > 0)
}

fn is_blank(block: &Block) -> bool {
    matches!(block, Block::Paragraph(p) if p.text.is_empty() && p.inline_objects.is_empty())
}

/// What lands in one cell of the table.
#[derive(Default)]
struct Landing<'a> {
    blocks: Vec<Block>,
    /// Of the first copied cell that lands there.
    props: Option<&'a CellProperties>,
}

impl<'a> Landing<'a> {
    fn take(&mut self, cell: &'a TableCell) {
        self.props.get_or_insert(&cell.props);
        /* Several copied cells meet in a merged one: what they hold follows
        each other, the empty ones add no empty lines. */
        if self.blocks.iter().all(is_blank) {
            self.blocks.clear();
        } else if cell.blocks.iter().all(is_blank) {
            return;
        }
        self.blocks.extend(cell.blocks.iter().map(|b| match b {
            Block::Paragraph(p) => Block::Paragraph(strip_section_marker(p.clone())),
            table => table.clone(),
        }));
    }
}

impl Table {
    /// How many rows and columns the table needs more to take the cells of
    /// `source` from GRID position `(row, col)` on; `None` when it has no
    /// cell there or would grow past its limits ([`Self::check_growth`]).
    pub fn growth_for_cells(&self, (row, col): (u32, u32), source: &Table) -> Option<(u32, u32)> {
        let missing = |from: u32, of_source: usize, has: usize| {
            (from as usize + of_source).saturating_sub(has) as u32
        };
        let rows = missing(row, source.rows.len(), self.rows.len());
        let columns = missing(col, source.grid_width(), self.grid_width());
        let there = (row as usize) < self.rows.len() && (col as usize) < self.grid_width();
        (there && self.check_growth(rows, columns).is_ok()).then_some((rows, columns))
    }
}

impl DocumentTree {
    /// Paste the cells of `source` over those of the table at `table`, the
    /// first one on the cell that covers GRID position `(row, col)`. Rows
    /// and columns the table lacks are added at its edge (its other new
    /// cells are empty). A copied cell takes the place of the whole cell,
    /// its shading, borders, margins and alignment with it; the table keeps
    /// its columns' widths and its merged cells — several copied cells that
    /// land in one follow each other there — and gets those of the copy
    /// where they fit. A paragraph that names no direction takes the one of
    /// the text it replaces.
    ///
    /// With `review` the replaced text is recorded as deleted, the new text
    /// and the added rows as inserted, and nothing else changes; columns
    /// cannot be recorded yet (#488), so a paste that adds some is the
    /// caller's to refuse.
    ///
    /// Answers the tree and the end of the last pasted cell's text; `None`
    /// where [`Table::growth_for_cells`] says it cannot be.
    pub fn paste_cells(
        &self,
        table: &BlockPath,
        (row, col): (u32, u32),
        source: &Table,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<(Self, LogicalPos)> {
        let t = self.table_at_path(table)?;
        let more = t.growth_for_cells((row, col), source)?;
        let had = t.rows.len();
        let rows = had + more.0 as usize;
        let columns = t.grid_width() + more.1 as usize;
        let mut out = self.with_columns_up_to(table, columns);
        if more.0 > 0 {
            out = out.insert_rows(table.clone(), had, more.0);
        }
        if let Some(r) = review {
            out.stamp_rows_inserted(table, had..rows, r.author, r.date);
        }
        let merged = |t: &Table| {
            let mut t = t.clone();
            if review.is_none() {
                let placeholder = self.new_paragraph();
                for (r0, r1, g0, g1) in merged_rects(source) {
                    let (r0, r1, g0, g1) = (row + r0, row + r1, col + g0, col + g1);
                    if t.check_merge_rect(r0, g0, r1, g1).is_ok() {
                        t.merge_rect(r0, r1, g0, g1, &placeholder);
                    }
                }
            }
            t
        };
        let before = out.table_at_path(table)?.clone();
        let mut t = merged(&before);
        let mut landings: BTreeMap<(u32, usize), Landing> = BTreeMap::new();
        let mut last = None;
        let owners = t.merge_owners();
        for (r, from) in (row..).zip(&source.rows) {
            for (i, start, span) in row_extents(from) {
                let cell = &from.cells[i];
                let shown = cell.props.v_merge != VMergeRole::Continue;
                for g in start..start + span {
                    let Some(there) = t.cell_at_grid(r, col + g as u32) else {
                        continue;
                    };
                    let owner = owners[r as usize][there];
                    let landing = landings.entry(owner).or_default();
                    if g == start && shown {
                        landing.take(cell);
                        last = Some(owner);
                    }
                }
            }
        }
        let last = last?;
        let landed: Vec<(u32, usize)> = landings.keys().copied().collect();
        /* A bookmark that begins or ends in a cell pasted over and marks
        something besides goes around the new text there. */
        let mut bookmarks = Vec::new();
        if review.is_none() {
            let place = |r, c| {
                let to = moved_by_paste(&before, &t, (r, c), |cell| landings.contains_key(&cell));
                let CellMove::Collapse { row, col, .. } = to else {
                    return None;
                };
                let place = landed.binary_search(&(row, col as usize)).ok()?;
                Some(place as u32)
            };
            let of_row = |(r, row): (u32, &TableRow)| {
                let cells = 0..row.cells.len() as u32;
                cells.map(|c| place(r, c)).collect()
            };
            let places: Vec<Vec<Option<u32>>> = (0..).zip(&before.rows).map(of_row).collect();
            if let Some((free, ends)) = out.lift_cell_bookmarks(table, &places) {
                t = merged(free.table_at_path(table)?);
                (out, bookmarks) = (free, ends);
            }
        }
        let mut caret = None;
        /* With `review` the text of a cell is edited, and the comments on it
        move with it (issue #1134). */
        let commented = review.map(|_| commented_cells(&out.comment_ranges, table));
        let commented = commented.unwrap_or_default();
        for (&(r, c), landing) in &landings {
            let at = cell_path(table, r, c);
            let first = at.clone().push(PathStep::Block(0));
            let blocks = crate::nesting::fit_fragment_at(&landing.blocks, &first);
            let cell = &mut t.rows[r as usize].cells[c];
            match review {
                Some(stamp) => {
                    let own = commented.get(&(r, c)).map_or(&[][..], Vec::as_slice);
                    let ranges = own.iter().map(|&i| out.comment_ranges[i].clone());
                    let mut ranges: Vec<CommentRange> = ranges.collect();
                    let end = self.record_over(cell, &at, &blocks, stamp, &mut ranges);
                    for (&i, range) in own.iter().zip(ranges) {
                        out.comment_ranges[i] = range;
                    }
                    if (r, c) == last {
                        caret = end;
                    }
                }
                None => self.put_over(cell, &blocks, landing.props),
            }
        }
        t.dirty = true;
        t.source_xml = None;
        let mut blocks = out.blocks.clone();
        replace_block_in_top(&mut blocks, table, Block::Table(t.clone()))?;
        out.blocks = blocks;
        if review.is_none() {
            out.remap_table_cells(table, |r, c| {
                moved_by_paste(&before, &t, (r, c), |cell| landings.contains_key(&cell))
            });
            out = out.set_down_cell_bookmarks(bookmarks, |doc, end| {
                let (r, c) = *landed.get(end.place as usize)?;
                let (first, last) = doc.cell_paragraph_bounds(&cell_path(table, r, c))?;
                Some(match end.is_start {
                    true => LogicalPos::new(first, 0),
                    false => doc.end_position_of(&last),
                })
            });
            caret = out
                .cell_paragraph_bounds(&cell_path(table, last.0, last.1))
                .map(|(_, end)| out.end_position_of(&end));
        }
        Some((out.with_list_markers_refreshed(), caret?))
    }

    /// The table at `table` with GRID columns up to `columns`: the missing
    /// ones stand behind the last one and share its width with it, so the
    /// table stays as wide as it is (issue #641).
    fn with_columns_up_to(&self, table: &BlockPath, columns: usize) -> Self {
        let width = self.table_at_path(table).map_or(0, Table::grid_width);
        if width == 0 || columns <= width {
            return self.clone();
        }
        let last = width - 1;
        (width..columns)
            .fold(self.clone(), |doc, _| {
                doc.insert_column_beside(table.clone(), last, true)
            })
            .mutate_table(table.clone(), |t| {
                let n = columns - last;
                let even = even_columns(grid_sum(&t.grid, last, n), n);
                t.grid.splice(last..(last + n).min(t.grid.len()), even);
                for row in t.rows.iter_mut().filter(|r| row_states_widths(r)) {
                    let from = row_extents(row).position(|(_, start, span)| start + span > last);
                    for i in from.unwrap_or(row.cells.len())..row.cells.len() {
                        restate_cell_width(&t.grid, row, i);
                    }
                }
                true
            })
    }

    /// `blocks` and the formatting `props` in the place of all that `cell`
    /// holds.
    fn put_over(&self, cell: &mut TableCell, blocks: &[Block], props: Option<&CellProperties>) {
        let replaced = cell.blocks.iter().find_map(Block::as_paragraph);
        let direction = replaced.and_then(|p| p.direct_overrides.direction);
        let mut blocks = blocks.to_vec();
        for block in &mut blocks {
            if let Block::Paragraph(p) = block
                && direction.is_some()
                && p.direct_overrides.direction.is_none()
            {
                p.direct_overrides.direction = direction;
                p.props.direction = direction;
            }
        }
        /* A cell ends in a paragraph. */
        if !matches!(blocks.last(), Some(Block::Paragraph(_))) {
            blocks.push(Block::Paragraph(self.new_paragraph()));
        }
        cell.blocks = blocks;
        if let Some(from) = props {
            let to = &mut cell.props;
            to.shading = from.shading;
            to.shading_pattern.clone_from(&from.shading_pattern);
            to.borders.clone_from(&from.borders);
            to.v_align = from.v_align;
            to.v_align_top = from.v_align_top;
            to.text = from.text;
            to.cell_margins = from.cell_margins;
        }
    }

    /// Review mode: what `cell`, at `at`, holds is recorded as deleted and
    /// `blocks` as inserted behind it. The reviewer's own new text really
    /// goes, so the ends of `comments` that are in the cell move, as with any
    /// deletion. Answers the end of the new text.
    fn record_over(
        &self,
        cell: &mut TableCell,
        at: &BlockPath,
        blocks: &[Block],
        review: ReviewStamp<'_>,
        comments: &mut [CommentRange],
    ) -> Option<LogicalPos> {
        /* In a document of its own: the edits cost what the cell holds, not
        what the table does. It carries the style tables, so a paragraph it
        mints is formatted like the document's (issue #560). */
        let alone = BlockPath::top(0);
        let its_cell = cell_path(&alone, 0, 0);
        let re_root = |pos: &LogicalPos, from: &BlockPath, to: &BlockPath| {
            let inner = pos.path.steps.strip_prefix(&from.steps[..])?;
            let steps = [&to.steps, inner].concat();
            Some(LogicalPos::new(BlockPath { steps }, pos.offset))
        };
        /* An end of a comment outside the cell: where nothing is. */
        let elsewhere = LogicalPos::new(BlockPath::top(1), 0);
        let there = |pos: &LogicalPos| re_root(pos, at, &its_cell).unwrap_or(elsewhere.clone());
        let table = Table {
            grid: vec![1],
            rows: vec![TableRow {
                cells: vec![TableCell {
                    blocks: std::mem::take(&mut cell.blocks),
                    ..TableCell::default()
                }],
                ..TableRow::default()
            }]
            .into(),
            ..Table::default()
        };
        let mut doc = DocumentTree {
            blocks: [Block::Table(table)].into_iter().collect(),
            comment_ranges: (comments.iter())
                .map(|c| CommentRange {
                    id: c.id,
                    start: there(&c.start),
                    end: there(&c.end),
                })
                .collect(),
            styles: self.styles.clone(),
            style_defaults: self.style_defaults.clone(),
            style_run_defaults: self.style_run_defaults.clone(),
            default_char_style: self.default_char_style.clone(),
            char_styles: self.char_styles.clone(),
            ..DocumentTree::default()
        };
        doc.tracked_delete_cell_content(&alone, 0, 0, review.author, review.date);
        let end = doc
            .cell_paragraph_bounds(&its_cell)
            .map(|(_, last)| doc.end_position_of(&last))?;
        let mut caret = end.clone();
        if !blocks.iter().all(is_blank) {
            (doc, caret) = doc.tracked_insert_rich_blocks(end, blocks, review.author, review.date);
        }
        cell.blocks.clone_from(&doc.cell_at_path(&its_cell)?.blocks);
        for (comment, now) in comments.iter_mut().zip(doc.comment_ranges.iter()) {
            for (pos, now) in [
                (&mut comment.start, &now.start),
                (&mut comment.end, &now.end),
            ] {
                if let Some(now) = re_root(now, &its_cell, at) {
                    *pos = now;
                }
            }
        }
        re_root(&caret, &its_cell, at)
    }
}

/// Which of `comments` have an end in each cell of the table at `table`.
fn commented_cells(
    comments: &[CommentRange],
    table: &BlockPath,
) -> BTreeMap<(u32, usize), Vec<usize>> {
    let mut out: BTreeMap<(u32, usize), Vec<usize>> = BTreeMap::new();
    for (i, range) in comments.iter().enumerate() {
        for pos in [&range.start, &range.end] {
            let inner = pos.path.steps.strip_prefix(&table.steps[..]);
            if let Some([PathStep::Cell { row, col }, ..]) = inner {
                let own = out.entry((*row, *col as usize)).or_default();
                if own.last() != Some(&i) {
                    own.push(i);
                }
            }
        }
    }
    out
}

/// The merged cells of `source`: first and last row, first and last GRID
/// column.
fn merged_rects(source: &Table) -> Vec<(u32, u32, u32, u32)> {
    let heights = source.row_spans();
    let mut out = Vec::new();
    for (r, row) in source.rows.iter().enumerate() {
        for (i, start, span) in row_extents(row) {
            let height = heights[r][i].max(1) as usize;
            if row.cells[i].props.v_merge != VMergeRole::Continue && (height > 1 || span > 1) {
                let last = (r + height - 1, start + span - 1);
                out.push((r as u32, last.0 as u32, start as u32, last.1 as u32));
            }
        }
    }
    out
}

fn cell_path(table: &BlockPath, row: u32, cell: usize) -> BlockPath {
    table.clone().push(PathStep::Cell {
        row,
        col: cell as u32,
    })
}

/// Where the anchors of the cell with index `(r, c)` of `before` are in
/// `after`, the same grid with some cells merged: at the start of a cell
/// something was `pasted` over, else in the cell itself.
fn moved_by_paste(
    before: &Table,
    after: &Table,
    (r, c): (u32, u32),
    pasted: impl Fn((u32, usize)) -> bool,
) -> CellMove {
    let start = |t: &Table| {
        let row = t.rows.get(r as usize)?;
        row_extents(row).nth(c as usize).map(|(_, start, _)| start)
    };
    let Some(g) = start(before) else {
        return CellMove::Keep;
    };
    if let Some(owner) = after.owner_at_grid(r, g as u32).filter(|o| pasted(*o)) {
        return CellMove::Collapse {
            row: owner.0,
            col: owner.1 as u32,
            at_end: false,
        };
    }
    match row_extents(&after.rows[r as usize]).position(|(_, s, n)| s <= g && g < s + n) {
        Some(cell) => CellMove::To {
            row: r,
            col: cell as u32,
        },
        None => CellMove::Keep,
    }
}
