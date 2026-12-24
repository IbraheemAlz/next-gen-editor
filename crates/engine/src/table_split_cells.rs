//! Issue #1355 — cells split into columns and rows, as Word's "Split Cells"
//! does: any cell, a merged one too, or every cell of a selection, which may
//! become one cell first.
//!
//! - COLUMNS share the width of the cell evenly. The grid gets the lines it
//!   lacks; the cells above and below span one more column and keep their
//!   widths. A merged cell that is split into as many columns as it covers gets
//!   the lines that are there: it stands under the others again.
//! - ROWS come in below the cell's row, and the other cells of that row are
//!   merged over all of them: they look as before. A cell merged over several
//!   rows has them already and shares them, so its number of rows must be a
//!   divisor of theirs, as in Word.
//! - What is in the cell stays in the first part; the others are empty and
//!   formatted like it.

use super::*;

/// How far (twips) a line may lie from its even share of the width to be the
/// line that is there already: a second one beside it would be a sliver.
const SAME_LINE: i64 = 15;

/// No part of a cell gets narrower (twips). More than twice [`SAME_LINE`], so
/// that two cuts never fall on one line.
const LEAST_PART: i64 = 60;

/// What "Split Cells" is asked for: the cells of a rectangle of the grid, each
/// into `columns` by `rows`; with `merge_first` they are one cell before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellSplit {
    pub cells: GridRect,
    pub columns: u32,
    pub rows: u32,
    pub merge_first: bool,
}

/// What a split does to a table, worked out on the table as it is.
struct SplitPlan {
    /// The cells that are split, a merged one once.
    regions: Vec<GridRect>,
    /// How many rows come in below each row.
    below: Vec<u32>,
    /// How many of them stand in front of each row, and in all.
    above: Vec<usize>,
    /// The new grid.
    grid: Vec<i32>,
    /// Which line of the new grid each line of the old one is.
    lines: Vec<usize>,
    /// Per region: the lines of the new grid its parts begin at, and its end.
    cuts: Vec<Vec<usize>>,
}

impl SplitPlan {
    /// Line `at` of the old grid in the new one. A row of a broken file may
    /// reach past the grid.
    fn line(&self, at: usize) -> usize {
        match self.lines.get(at) {
            Some(&line) => line,
            None => self.grid.len() + at + 1 - self.lines.len(),
        }
    }
}

/// The grid with the lines a split needs.
struct NewLines {
    grid: Vec<i32>,
    lines: Vec<usize>,
    cuts: Vec<Vec<usize>>,
}

/// Where a cut falls: on a line of the old grid, or on a new one (its place in
/// the list of the new ones is known once all are found).
enum Cut {
    Old(usize),
    New(i64),
}

impl NewLines {
    /// The lines that cut each of `regions` into `columns` equal parts.
    fn of(mut grid: Vec<i32>, regions: &[GridRect], columns: usize) -> Self {
        let share = |r: &GridRect| columns > 1 && (r.right - r.left + 1) as usize != columns;
        for r in regions.iter().filter(|r| share(r)) {
            let range = r.left as usize..(r.right as usize + 1).min(grid.len());
            let wide: i64 = grid[range.clone()]
                .iter()
                .map(|&w| i64::from(w.max(0)))
                .sum();
            let short = columns as i64 * LEAST_PART - wide;
            if short > 0
                && let Some(last) = grid[range].last_mut()
            {
                *last = (*last).max(0).saturating_add(short as i32);
            }
        }
        let mut at = vec![0i64];
        for &w in &grid {
            at.push(at[at.len() - 1] + i64::from(w.max(0)));
        }
        /* The new lines, in order. */
        let mut new: Vec<i64> = Vec::new();
        let mut cut_at: Vec<Vec<Cut>> = Vec::with_capacity(regions.len());
        for r in regions {
            let (first, end) = (r.left as usize, (r.right as usize + 1).min(grid.len()));
            let inner: Vec<Cut> = if columns < 2 {
                Vec::new()
            } else if share(r) {
                let wide = at[end] - at[first];
                (1..columns as i64)
                    .map(|k| {
                        let x = at[first] + wide * k / columns as i64;
                        let near = |y: i64| (y - x).abs() <= SAME_LINE;
                        if let Some(line) = (first + 1..end).find(|&j| near(at[j])) {
                            return Cut::Old(line);
                        }
                        let place = new.partition_point(|&y| y < x - SAME_LINE);
                        match new.get(place) {
                            Some(&y) if near(y) => Cut::New(y),
                            _ => {
                                new.insert(place, x);
                                Cut::New(x)
                            }
                        }
                    })
                    .collect()
            } else {
                (first + 1..end).map(Cut::Old).collect()
            };
            let mut cuts = vec![Cut::Old(first)];
            cuts.extend(inner);
            cuts.push(Cut::Old(end));
            cut_at.push(cuts);
        }
        /* A new line lies inside a column: never on a line of the old grid. */
        let lines: Vec<usize> = at
            .iter()
            .enumerate()
            .map(|(j, &x)| j + new.partition_point(|&y| y < x))
            .collect();
        let new_line = |y: i64| at.partition_point(|&x| x < y) + new.partition_point(|&n| n < y);
        let cuts = cut_at
            .iter()
            .map(|cuts| {
                let line = |cut: &Cut| match *cut {
                    Cut::Old(j) => lines[j],
                    Cut::New(y) => new_line(y),
                };
                cuts.iter().map(line).collect()
            })
            .collect();
        let mut widths = Vec::with_capacity(grid.len() + new.len());
        let mut rest = new.iter().copied().peekable();
        for (j, &w) in grid.iter().enumerate() {
            let mut from = at[j];
            while let Some(y) = rest.next_if(|&y| y < at[j + 1]) {
                widths.push((y - from) as i32);
                from = y;
            }
            widths.push(if from == at[j] {
                w
            } else {
                (at[j + 1] - from) as i32
            });
        }
        Self {
            grid: widths,
            lines,
            cuts,
        }
    }
}

/// `width`, what a cell states, for its parts as wide as `parts` of the grid.
fn width_of_parts(width: Option<CellWidth>, parts: &[i64]) -> Vec<Option<CellWidth>> {
    let total: i64 = parts.iter().sum();
    let up_to = |k: usize, whole: i64| match total {
        0 => whole * k as i64 / parts.len() as i64,
        _ => {
            (i128::from(whole) * i128::from(parts[..k].iter().sum::<i64>()) / i128::from(total))
                as i64
        }
    };
    let part = |k: usize, whole: i64| up_to(k + 1, whole) - up_to(k, whole);
    (0..parts.len())
        .map(|k| match width {
            Some(CellWidth::Dxa(w)) => Some(CellWidth::Dxa(part(k, w.into()) as i32)),
            Some(CellWidth::Pct(p)) => Some(CellWidth::Pct(part(k, p.into()).max(1) as u16)),
            other => other,
        })
        .collect()
}

/// The properties of a row that comes in below `row` as a part of it.
fn part_of_row(row: &RowProperties, height: Option<RowHeight>) -> RowProperties {
    RowProperties {
        height,
        cant_split: row.cant_split,
        cant_split_off: row.cant_split_off,
        header: row.header,
        header_off: row.header_off,
        cell_spacing: row.cell_spacing,
        /* A row somebody put in is so with all its parts: taken back, none of
        them stays behind. */
        revisions: row.revisions.clone(),
        ..row.of_new_row()
    }
}

/// The heights of the first and of every other part of a row in `parts` rows:
/// together as high as it was. An exact height may hide text and stays.
fn heights_of_parts(height: Option<RowHeight>, parts: u32) -> [Option<RowHeight>; 2] {
    match height {
        Some(RowHeight::AtLeast { twips }) => {
            let each = twips / parts.max(1) as i32;
            let first = twips - each * (parts.max(1) as i32 - 1);
            [first, each].map(|twips| Some(RowHeight::AtLeast { twips }))
        }
        other => [other, other],
    }
}

/// A row of `cells` that ends in front of the last of `columns` skips the rest.
fn skip_the_rest<'c>(
    row: &mut RowProperties,
    cells: impl Iterator<Item = &'c TableCell>,
    columns: usize,
) {
    let end = usize::from(row.grid_before) + cells.map(cell_span).sum::<usize>();
    let skipped = columns.saturating_sub(end);
    if skipped > usize::from(row.grid_after) {
        row.grid_after = skipped as u8;
    }
}

impl Table {
    /// The cells the rectangle touches, a merged one once, in reading order.
    fn regions_in(&self, rect: GridRect) -> Vec<GridRect> {
        let mut out = Vec::new();
        /* Down to which row the cell beginning at a column is known. */
        let mut known: Vec<Option<u32>> = Vec::new();
        let last = (self.rows.len() as u32).min(rect.bottom.saturating_add(1));
        for r in rect.top..last {
            for (i, start, span) in row_extents(&self.rows[r as usize]) {
                if start > rect.right as usize {
                    break;
                }
                if start + span <= rect.left as usize
                    || known
                        .get(start)
                        .copied()
                        .flatten()
                        .is_some_and(|to| to >= r)
                {
                    continue;
                }
                let Some(region) = self.cell_region(r, i as u32) else {
                    continue;
                };
                if known.len() <= start {
                    known.resize(start + 1, None);
                }
                known[start] = Some(region.bottom);
                out.push(region);
            }
        }
        out
    }

    /// What `split` does to this table; `total` is its width when it has no grid.
    fn split_plan(&self, split: &CellSplit, total: i32) -> Result<SplitPlan, TableError> {
        let rect = split.cells.normalized();
        let width = self.grid_width();
        /* A row of a broken file may reach past the grid. */
        let widest = self.rows.iter().map(TableRow::grid_columns).max();
        let columns = widest.unwrap_or(0).max(width);
        if columns > MAX_TABLE_COLS as usize {
            return Err(TableError::TooManyCols {
                requested: columns as u64,
                max: MAX_TABLE_COLS,
            });
        }
        if rect.bottom as usize >= self.rows.len() {
            return Err(TableError::RowOutOfRange {
                row: rect.bottom,
                rows: self.rows.len(),
            });
        }
        if rect.right as usize >= width {
            return Err(TableError::ColOutOfRange {
                col: rect.right,
                cols: width,
            });
        }
        if split.columns == 0 || split.rows == 0 {
            return Err(TableError::ZeroDimension);
        }
        if split.columns > MAX_TABLE_COLS {
            return Err(TableError::TooManyCols {
                requested: split.columns.into(),
                max: MAX_TABLE_COLS,
            });
        }
        if split.rows > MAX_TABLE_ROWS {
            return Err(TableError::TooManyRows {
                requested: split.rows.into(),
                max: MAX_TABLE_ROWS,
            });
        }
        let grid = if self.grid.is_empty() {
            vec![(total / columns.max(1) as i32).max(1); columns]
        } else {
            let mut grid = self.grid.clone();
            grid.resize(columns, LEAST_PART as i32);
            grid
        };
        let mut regions = self.regions_in(rect);
        if split.merge_first {
            self.check_merge_rect(rect.top, rect.left, rect.bottom, rect.right)?;
            if regions.len() > 1 {
                regions = vec![rect];
            }
        }
        if regions.is_empty() {
            return Err(TableError::ColOutOfRange {
                col: rect.left,
                cols: self.rows[rect.top as usize].cells_end(),
            });
        }
        /* A cell of one row makes its row several; one of several has them. */
        let mut below = vec![0u32; self.rows.len()];
        for r in regions.iter().filter(|r| r.top == r.bottom) {
            below[r.top as usize] = split.rows - 1;
        }
        for r in &regions {
            let rows = r.top as usize..=r.bottom as usize;
            let over: u64 = below[rows].iter().map(|&n| u64::from(n) + 1).sum();
            if over % u64::from(split.rows) != 0 {
                return Err(TableError::RowsNotShared {
                    rows: split.rows,
                    over: r.bottom - r.top + 1,
                });
            }
        }
        let NewLines { grid, lines, cuts } = NewLines::of(grid, &regions, split.columns as usize);
        let mut above = vec![0usize];
        for &n in &below {
            above.push(above[above.len() - 1] + n as usize);
        }
        let rows = self.rows.len() + above[below.len()];
        check_table_dims(rows.try_into().unwrap_or(u32::MAX), grid.len() as u32)?;
        Ok(SplitPlan {
            regions,
            below,
            above,
            grid,
            lines,
            cuts,
        })
    }

    /// Issue #1355 — may the cells be split so? Refused: a place outside the
    /// table, more rows or columns than a table can have, a merged cell in rows
    /// it cannot share ([`TableError::RowsNotShared`]), and with `merge_first`
    /// what cannot be merged ([`Self::check_merge_rect`]).
    pub fn check_split(&self, split: &CellSplit) -> Result<(), TableError> {
        self.split_plan(split, DEFAULT_A4_CONTENT_TWIPS).map(|_| ())
    }

    /// What `split` changes of the table, for the locks of its controls: the
    /// cells it splits, a merged one whole; those across a new line, which cover
    /// a column more; those of a row that becomes several, which are merged over
    /// them. A rectangle each, however many cells they are; none for a split that
    /// is refused.
    pub fn touched_by_split(&self, split: &CellSplit) -> Vec<TableTouch> {
        let Ok(plan) = self.split_plan(split, DEFAULT_A4_CONTENT_TWIPS) else {
            return Vec::new();
        };
        let ends = |changes: &dyn Fn(usize) -> bool, count: usize| {
            let first = (0..count).find(|&i| changes(i))?;
            let last = (first..count).rev().find(|&i| changes(i))?;
            Some((first as u32, last as u32))
        };
        let (rows, columns) = (self.rows.len(), plan.lines.len() - 1);
        /* A grid that a broken file states too narrow is stated anew. */
        let stated = match self.grid.len() {
            0 => columns,
            stated => stated,
        };
        let cut = |c: usize| c >= stated || plan.lines[c + 1] - plan.lines[c] > 1;
        let across = ends(&cut, columns).map(|(left, right)| GridRect {
            top: 0,
            left,
            bottom: rows as u32 - 1,
            right,
        });
        let more = |r: usize| plan.below[r] > 0;
        let beside = ends(&more, rows).map(|(top, bottom)| GridRect {
            top,
            left: 0,
            bottom,
            right: columns as u32 - 1,
        });
        let own = plan.regions.iter().copied().reduce(GridRect::union);
        let all = own.into_iter().chain(across).chain(beside);
        all.map(TableTouch::Cells).collect()
    }

    fn apply_split(
        &mut self,
        doc: &DocumentTree,
        fresh: &TableCell,
        split: &CellSplit,
        plan: &SplitPlan,
    ) {
        /* What a cell shows only in its first row holds nothing in the others. */
        let placeholder = Block::Paragraph(doc.new_paragraph());
        let goes_on = |cell: &TableCell| {
            let mut props = cell.props.to_record();
            props.v_merge = VMergeRole::Continue;
            TableCell {
                props,
                blocks: vec![placeholder.clone()],
                source_markup: None,
            }
        };
        /* Another cell like `cell`, as wide as the one in whose place it comes. */
        let like = |cell: &TableCell, place: &CellProperties, role: VMergeRole| {
            let mut part = cell_formatted_like(doc, fresh, Some(cell));
            part.props.grid_span = place.grid_span;
            part.props.width = place.width;
            part.props.v_merge = role;
            part
        };

        /* The lines: who lies across a new one covers a column more. A grid that
        had to be made as wide as the widest row leaves the others short: they
        skip the rest. */
        let widened = !self.grid.is_empty() && plan.lines.len() > self.grid.len() + 1;
        /* A table that states no grid gets one with a new line only. */
        let states = !self.grid.is_empty() || split.columns > 1;
        if states && self.grid != plan.grid {
            for row in &mut self.rows {
                let spans: Vec<u8> = row_extents(row)
                    .map(|(_, start, span)| (plan.line(start + span) - plan.line(start)) as u8)
                    .collect();
                let ends = (row.cells_end(), row.grid_columns());
                row.props.grid_after = (plan.line(ends.1) - plan.line(ends.0)) as u8;
                row.props.grid_before = plan.line(usize::from(row.props.grid_before)) as u8;
                for (cell, span) in row.cells.iter_mut().zip(spans) {
                    if usize::from(span) != cell_span(cell) {
                        cell.props.grid_span = span;
                    }
                }
                if widened {
                    skip_the_rest(&mut row.props, row.cells.iter(), plan.grid.len());
                }
            }
            self.grid = plan.grid.clone();
        }

        /* The rows, from the last to the first. */
        let mut own: Vec<Vec<usize>> = vec![Vec::new(); plan.below.len()];
        for g in plan.regions.iter().filter(|g| g.top == g.bottom) {
            own[g.top as usize].push(plan.line(g.left as usize));
        }
        for r in (0..plan.below.len()).rev().filter(|&r| plan.below[r] > 0) {
            let [first, other] = heights_of_parts(self.rows[r].props.height, plan.below[r] + 1);
            /* Is a cell one of those that are split; does it begin above. */
            let which: Vec<(bool, bool)> = row_extents(&self.rows[r])
                .map(|(_, start, _)| {
                    let begins = self.vmerge_run_rows(r, start).0;
                    (own[r].contains(&start), begins < r)
                })
                .collect();
            let row = &mut self.rows[r];
            let mut props = part_of_row(&row.props, other);
            skip_the_rest(&mut props, row.cells.iter(), plan.grid.len());
            let cells = row
                .cells
                .iter()
                .zip(&which)
                .map(|(cell, (own, _))| match own {
                    true => like(cell, &cell.props, VMergeRole::None),
                    false => goes_on(cell),
                })
                .collect();
            let part = TableRow {
                props,
                cells,
                source_markup: None,
            };
            row.props.height = first;
            for (cell, (own, above)) in row.cells.iter_mut().zip(which) {
                if !own && !above {
                    cell.props.v_merge = VMergeRole::Restart;
                }
            }
            let parts = std::iter::repeat_n(part, plan.below[r] as usize);
            self.rows.splice(r + 1..r + 1, parts);
        }

        for (region, cuts) in plan.regions.iter().zip(&plan.cuts) {
            let left = cuts[0];
            let top = region.top as usize + plan.above[region.top as usize];
            let bottom = region.bottom as usize + plan.above[region.bottom as usize + 1];
            /* A cell over several rows shares them with its parts. */
            let each = (bottom - top + 1) / split.rows as usize;
            let role = match each {
                1 => VMergeRole::None,
                _ => VMergeRole::Restart,
            };
            let Some(i) = cell_starting_at(&self.rows[top], left) else {
                continue;
            };
            self.rows[top].cells[i].props.v_merge = role;
            if region.top != region.bottom {
                let owner = self.rows[top].cells[i].clone();
                for r in (top + each..=bottom).step_by(each) {
                    if let Some(i) = cell_starting_at(&self.rows[r], left) {
                        let cell = &mut self.rows[r].cells[i];
                        *cell = like(&owner, &cell.props, role);
                    }
                }
            }
            if split.columns < 2 {
                continue;
            }
            let wide: Vec<i64> = cuts
                .windows(2)
                .map(|c| {
                    self.grid[c[0]..c[1]]
                        .iter()
                        .map(|&w| i64::from(w.max(0)))
                        .sum()
                })
                .collect();
            let mut cut_above = false;
            for r in top..=bottom {
                /* In a broken file the cell may be another one there. */
                let whole = cell_starting_at(&self.rows[r], left)
                    .filter(|&i| cell_span(&self.rows[r].cells[i]) == cuts[cuts.len() - 1] - left);
                let goes_on_there = std::mem::replace(&mut cut_above, whole.is_some());
                let Some(i) = whole else {
                    continue;
                };
                let row = &mut self.rows[r];
                let widths = width_of_parts(row.cells[i].props.width, &wide);
                let whole = &row.cells[i];
                let parts: Vec<TableCell> = (1..wide.len())
                    .map(|k| {
                        let mut part = match whole.props.v_merge {
                            VMergeRole::Continue if goes_on_there => goes_on(whole),
                            VMergeRole::Continue => like(whole, &whole.props, VMergeRole::Restart),
                            role => like(whole, &whole.props, role),
                        };
                        part.props.grid_span = (cuts[k + 1] - cuts[k]) as u8;
                        part.props.width = widths[k];
                        part
                    })
                    .collect();
                let first = &mut row.cells[i].props;
                first.grid_span = (cuts[1] - cuts[0]) as u8;
                first.width = widths[0];
                row.cells.splice(i + 1..i + 1, parts);
            }
        }
    }
}

impl DocumentTree {
    /// Issue #1355 — the cells of the table at `table_path` split as `split`
    /// says (the module's words). `None` when it changes nothing or
    /// [`Table::check_split`] refuses it.
    pub fn try_split_cells(&self, table_path: BlockPath, split: &CellSplit) -> Option<Self> {
        self.table_at_path(&table_path)?.check_split(split).ok()?;
        let r = split.cells.normalized();
        let merged = split
            .merge_first
            .then(|| self.try_merge_cells(table_path.clone(), r.top, r.left, r.bottom, r.right))
            .flatten();
        if split.columns < 2 && split.rows < 2 {
            return merged;
        }
        /* The merged cell is asked where it stands now. */
        let split = CellSplit {
            merge_first: false,
            ..*split
        };
        merged
            .as_ref()
            .unwrap_or(self)
            .cells_split(table_path, &split)
    }

    fn cells_split(&self, table_path: BlockPath, split: &CellSplit) -> Option<Self> {
        /* Issue #560 — the new cells take the document's cascade. */
        let fresh = self.new_table_cell();
        let fallback = self
            .text_area_at(&table_path)
            .width_twips()
            .unwrap_or(DEFAULT_A4_CONTENT_TWIPS);
        /* Issue #253 — where the cells of each old row went: how many rows came
        in above it, and behind which of its cells others. */
        let mut went: Vec<(u32, Vec<u32>)> = Vec::new();
        let mut out = self.try_mutate_table(table_path.clone(), |t| {
            let Ok(plan) = t.split_plan(split, fallback) else {
                return false;
            };
            went = plan.above[..t.rows.len()]
                .iter()
                .map(|&above| (above as u32, Vec::new()))
                .collect();
            for region in &plan.regions {
                for r in region.top..=region.bottom {
                    let cell = cell_starting_at(&t.rows[r as usize], region.left as usize);
                    went[r as usize].1.extend(cell.map(|i| i as u32));
                }
            }
            t.apply_split(self, &fresh, split, &plan);
            true
        })?;
        let more = split.columns - 1;
        out.remap_table_cells(&table_path, |row, col| match went.get(row as usize) {
            Some((above, split_cells)) => {
                let before = split_cells.iter().filter(|&&c| c < col).count() as u32;
                CellMove::To {
                    row: row + above,
                    col: col + before * more,
                }
            }
            None => CellMove::Keep,
        });
        Some(out.with_minted_list_markers(Self::minted_in_cell(&fresh)))
    }
}
