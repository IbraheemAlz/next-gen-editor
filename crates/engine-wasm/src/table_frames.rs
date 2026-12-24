//! Issue #1175 — the tables of a page for the pointer
//! (`Command::GetTableFrames`), and a line of one that was dragged
//! (`Command::MoveTableLine`).
//!
//! The shell asks once per page and layout, never per move of the pointer,
//! and only the boxes of that page are read: a page of a table of 5,000 rows
//! costs its own rows.

use std::cell::Ref;

use super::*;
use bridge::{TableAxis, TableFrame, TableFrameCell, TableFrameRow, TableLine};
use engine::{GridRect, PathStep, VMergeRole};

/// The boxes of a table on a page, and those in the column or on the page in
/// front of it and behind it.
#[derive(Clone, Copy)]
struct Part<'a> {
    before: Option<&'a TableBox>,
    table: &'a TableBox,
    next: Option<&'a TableBox>,
}

impl<'a> Part<'a> {
    fn whole(table: &'a TableBox) -> Self {
        Self {
            before: None,
            table,
            next: None,
        }
    }
}

impl Engine {
    /// `Command::GetTableFrames`.
    pub(crate) fn do_get_table_frames(&self, page: u32) -> Event {
        match self.table_frames(page as usize) {
            Ok(tables) => Event::TableFrames { page, tables },
            Err(e) => *e,
        }
    }

    /// The tables on page `pi` of the text being edited, nested ones behind
    /// their host. Those of any other text are out of the pointer's reach, as
    /// its pictures are (`image_geometry_on`).
    fn table_frames(&self, pi: usize) -> Result<Vec<TableFrame>, Box<Event>> {
        let snap = self.laid_out()?;
        let snap = &*snap;
        let mut out = Vec::new();
        let Some(page) = snap.pages.get(pi) else {
            return Ok(out);
        };
        let left = page.margins.left;
        let mut add = |part: Part<'_>, idx: u32, (x, y): (f32, f32)| {
            let at = (x + part.table.origin.x, y + part.table.origin.y);
            collect(part, &[BridgePathStep::Block { idx }], at, 0, &mut out);
        };
        match &self.active_story {
            StoryTarget::Body => {
                let blocks = |pi: usize| {
                    let page = snap.pages.get(pi).map_or(&[][..], |p| &p.blocks);
                    let paths = snap.page_paths.get(pi).map_or(&[][..], Vec::as_slice);
                    page.iter().zip(paths)
                };
                for (i, (block, path)) in blocks(pi).enumerate() {
                    let LayoutBlock::Table(table) = block else {
                        continue;
                    };
                    let earlier = pi.checked_sub(1).into_iter().flat_map(blocks);
                    let earlier = earlier.chain(blocks(pi).take(i));
                    let later = blocks(pi).skip(i + 1).chain(blocks(pi + 1));
                    let part = Part {
                        before: earlier
                            .filter(|(_, p)| *p == path)
                            .filter_map(|(b, _)| b.as_table())
                            .next_back(),
                        table,
                        next: later
                            .filter(|(_, p)| *p == path)
                            .find_map(|(b, _)| b.as_table()),
                    };
                    let idx = path.last_block_index().unwrap_or(0);
                    add(part, idx, (left, page.margins.top));
                }
            }
            StoryTarget::Header { page: at, .. } | StoryTarget::Footer { page: at, .. } => {
                let header = matches!(self.active_story, StoryTarget::Header { .. });
                let (band, top) = match header {
                    true => (&page.header, page.header_band_top()),
                    false => (&page.footer, page.footer_band_top()),
                };
                if *at as usize == pi
                    && let Some(band) = band
                {
                    for (i, block) in band.blocks.iter().enumerate() {
                        if let Some(table) = block.as_table() {
                            add(Part::whole(table), i as u32, (left, top));
                        }
                    }
                }
            }
            StoryTarget::Note { kind, id, .. } => {
                for band in [&page.footnotes, &page.endnotes] {
                    for entry in &band.entries {
                        if entry.kind != *kind || i32::try_from(entry.id) != Ok(*id) {
                            continue;
                        }
                        let at = (left + entry.origin.x, band.y + entry.origin.y);
                        for (i, block) in entry.blocks.iter().enumerate() {
                            if let Some(table) = block.as_table() {
                                let idx = entry.first_block_index + i as u32;
                                add(Part::whole(table), idx, at);
                            }
                        }
                    }
                }
            }
            StoryTarget::TextBox { .. } => {}
        }
        self.with_selection_doc(|d| {
            for frame in &mut out {
                frame.rtl = d
                    .table_at_path(&bridge_to_engine_path(frame.table_path.clone()))
                    .is_some_and(|t| d.table_is_bidi_visual(t));
            }
        });
        Ok(out)
    }

    /// The pages, as far as they are laid out.
    fn laid_out(&self) -> Result<Ref<'_, LayoutSnapshot>, Box<Event>> {
        let target_y = Some(self.lazy_layout.min_target_y * self.scale());
        self.ensure_layout_snapshot(self.scale(), false, target_y)?;
        Ok(Ref::map(self.layout_snapshot.borrow(), |snap| {
            snap.as_ref()
                .expect("ensure_layout_snapshot populated the memo")
        }))
    }

    /// `Command::MoveTableLine`.
    pub(crate) fn do_move_table_line(
        &mut self,
        path: bridge::BlockPath,
        line: TableLine,
        by: i32,
        measured: Vec<i32>,
    ) -> Event {
        self.dragged_line = None;
        let (row, col) = match line {
            TableLine::BehindColumn { col } => (None, Some(col)),
            TableLine::UnderRow { row } => (Some(row), None),
        };
        if let Err(e) = self.validate_table_cmd("MoveTableLine", &path, row, col, |_| Ok(())) {
            return *e;
        }
        let path = bridge_to_engine_path(path);
        let dragged = match measured.is_empty() {
            true => self.drag_on_page(&path, line, by),
            false => Some((by, measured)),
        };
        let Some((by, from)) = dragged else {
            return self.selection_changed();
        };
        let evt = match line {
            TableLine::BehindColumn { col } => self.apply_table_format(
                &path,
                |d| d.try_move_column_line(&path, col, by, &from),
                "Column width changed",
            ),
            TableLine::UnderRow { row } => self.apply_table_format(
                &path,
                |d| d.try_set_row_height(&path, row, from.first()?.saturating_add(by)),
                "Row height changed",
            ),
        };
        self.dragged_line = Some((by, from));
        evt
    }

    /// How far `line` of the table at `path` goes of the `by` twips it was
    /// dragged, and the sizes it starts from; `None` when it stays. Both are
    /// read off the page: a review view may show less of the text.
    fn drag_on_page(
        &mut self,
        path: &EngineBlockPath,
        line: TableLine,
        by: i32,
    ) -> Option<(i32, Vec<i32>)> {
        let rows = match line {
            TableLine::BehindColumn { .. } => (0, u32::MAX),
            TableLine::UnderRow { row } => (row, row),
        };
        self.in_view(|e| {
            let (path, (row, _)) = match e.way_in() {
                Some((lens, story)) => lens.shown_rows(&story, path, rows)?,
                None => (path.clone(), rows),
            };
            match line {
                TableLine::BehindColumn { col } => e.column_drag(&path, col, by),
                TableLine::UnderRow { .. } => e.row_drag(&path, row, by),
            }
        })
    }

    /// [`Self::drag_on_page`] for the line behind column `col`. In a table that
    /// fits its contents it stops at the longest word: laid out, such a column
    /// is wider than it was asked to be.
    fn column_drag(&self, path: &EngineBlockPath, col: u32, by: i32) -> Option<(i32, Vec<i32>)> {
        self.with_selection_page(|d| {
            let (_, from) = self.measure_table(d, path)?;
            let by = engine::Table::column_line_reach(&from, col as usize, by);
            let narrower = col as usize + usize::from(by > 0);
            let short = from.get(narrower).filter(|_| by != 0).and_then(|&was| {
                let tried = d.try_move_column_line(path, col, by, &from)?;
                let (_, laid) = self.measure_table(&tried, path)?;
                Some(laid.get(narrower)? - (was - by.abs()))
            });
            /* A twip is the rounding of a width. */
            let short = short.filter(|&s| s > 1).unwrap_or(0);
            let by = by.signum() * (by.abs() - short).max(0);
            (by != 0).then_some((by, from))
        })
    }

    /// [`Self::drag_on_page`] for the line under row `row`, which is never lower
    /// than its text.
    fn row_drag(&self, path: &EngineBlockPath, row: u32, by: i32) -> Option<(i32, Vec<i32>)> {
        let seen = self.row_on_pages(path, row);
        if by < 0 && seen.is_some_and(|(_, full)| full) {
            return None;
        }
        self.with_selection_page(|d| {
            let height = |d: &DocumentTree| -> Option<i32> {
                let (rows, _) = self.measure_lines(d, path, d.table_at_path(path)?)?;
                rows.iter().find(|(r, _)| *r == row).map(|(_, h)| *h)
            };
            let was = seen.map(|(h, _)| h).or_else(|| height(d))?;
            let mut then = was.saturating_add(by).max(1);
            if by < 0 {
                let tried = d.try_set_row_height(path, row, then);
                let least = tried.and_then(|d| height(&d)).unwrap_or(was);
                then = then.max(least).min(was);
            }
            ((then - was).abs() > 1).then(|| (then - was, vec![was]))
        })
    }

    /// How high row `row` of the table at `path` stands on the pages of the
    /// body, in twips, and whether its text takes all of that. `None`: no page
    /// shows it.
    ///
    /// Issue #1357 — of a row that a page cuts, all parts count. That is more
    /// than the row laid out in one: every part has margins of its own, and is
    /// as high as the fullest cell there.
    fn row_on_pages(&self, path: &EngineBlockPath, row: u32) -> Option<(i32, bool)> {
        let (StoryTarget::Body, [top, inside @ ..]) = (&self.active_story, &path.steps[..]) else {
            return None;
        };
        let snap = self.laid_out().ok()?;
        let mut parts = Vec::new();
        for (page, paths) in snap.pages.iter().zip(&snap.page_paths) {
            for (block, at) in page.blocks.iter().zip(paths) {
                if let Some(table) = block.as_table()
                    && at.steps == [*top]
                {
                    boxes_of_row(table, inside, row, &mut parts);
                }
            }
        }
        let last = parts.last()?;
        let twips = |px: f32| px / self.scale() * 20.0;
        let height = parts.iter().map(|part| part.own_height()).sum();
        /* A twip is the rounding of a height. */
        let full = !last.exact_height && twips(last.own_height() - last.at_least) > 1.0;
        Some((twips(height).round() as i32, full))
    }

    /// `Command::SelectTableLines`.
    pub(crate) fn do_select_table_lines(
        &mut self,
        path: bridge::BlockPath,
        axis: TableAxis,
        from: u32,
        to: u32,
    ) -> Event {
        if let Err(e) = self.validate_table_cmd("SelectTableLines", &path, None, None, |_| Ok(())) {
            return *e;
        }
        let picked = self.with_selection_doc(|d| table_lines(d, &path, axis, from, to));
        if let Some((anchor, caret, cells)) = picked {
            self.pending_format = None;
            self.store_selection(anchor, caret, None);
            /* Rows that do not begin or end with the table: its two corners
            alone would say less than was picked. */
            if let (Some(kind), Some(sel)) = (cells, self.selection.as_mut()) {
                sel.kind = kind;
            }
            self.note_selection_includes_its_mark();
        }
        self.selection_changed()
    }

    /// Issue #708 — the journalled form: how far the line really went, and
    /// the sizes it started from, which a replay cannot measure.
    pub(crate) fn dragged_line_entry(&self, cmd: &Command) -> Option<Command> {
        let Command::MoveTableLine {
            table_path, line, ..
        } = cmd
        else {
            return None;
        };
        let (by, measured) = self.dragged_line.clone().unwrap_or_default();
        Some(Command::MoveTableLine {
            table_path: table_path.clone(),
            line: *line,
            by,
            measured,
        })
    }
}

/// The selection of the rows or columns `from` to `to` of the table at `path`:
/// its ends, and the cells between them unless it is one cell.
fn table_lines(
    doc: &DocumentTree,
    path: &BridgeBlockPath,
    axis: TableAxis,
    from: u32,
    to: u32,
) -> Option<(BridgeLogicalPos, BridgeLogicalPos, Option<SelectionKind>)> {
    let table = doc.table_at_path(&bridge_to_engine_path(path.clone()))?;
    let last = |n: usize| u32::try_from(n.checked_sub(1)?).ok();
    let (bottom, right) = (last(table.rows.len())?, last(table.grid_width())?);
    let end = if axis == TableAxis::Rows {
        bottom
    } else {
        right
    };
    let (a, b) = (from.min(to).min(end), from.max(to).min(end));
    let rect = table.enclose_merged_regions(match axis {
        TableAxis::Rows => GridRect {
            top: a,
            left: 0,
            bottom: b,
            right,
        },
        TableAxis::Columns => GridRect {
            top: 0,
            left: a,
            bottom,
            right: b,
        },
    });
    /* A row may skip columns. */
    let (rows, cols) = (rect.top..=rect.bottom, rect.left..=rect.right);
    let first = rows
        .clone()
        .find_map(|r| cols.clone().find_map(|c| table.owner_at_grid(r, c)))?;
    let last = rows
        .rev()
        .find_map(|r| cols.clone().rev().find_map(|c| table.owner_at_grid(r, c)))?;
    let cell_path = |(row, col): (u32, usize)| {
        let mut path = path.clone();
        path.steps.push(BridgePathStep::Cell {
            row,
            col: col as u32,
        });
        path
    };
    if first == last {
        let (start, end) = cell_span(doc, &cell_path(first))?;
        return Some((start, end, None));
    }
    /* In a paragraph of the cell itself: a table in it is not what is
    selected. */
    let place = |cell: (u32, usize), at_end: bool| {
        let blocks = &table.rows.get(cell.0 as usize)?.cells.get(cell.1)?.blocks;
        let mut own = blocks.iter().enumerate().filter_map(|(i, b)| match b {
            engine::Block::Paragraph(p) => Some((i as u32, p.text.len() as u32)),
            engine::Block::Table(_) => None,
        });
        let (idx, len) = if at_end { own.next_back() } else { own.next() }?;
        let mut path = cell_path(cell);
        path.steps.push(BridgePathStep::Block { idx });
        let offset = if at_end { len } else { 0 };
        Some(BridgeLogicalPos { path, offset })
    };
    let (start, end) = (place(first, false)?, place(last, true)?);
    let kind = SelectionKind::TableCells {
        table_path: path.clone(),
        from_row: rect.top,
        from_col: rect.left,
        to_row: rect.bottom,
        to_col: rect.right,
    };
    /* The caret is where the pointer went. */
    let (anchor, caret) = if from <= to {
        (start, end)
    } else {
        (end, start)
    };
    Some((anchor, caret, Some(kind)))
}

/// The boxes of row `row` of the table that `inside` leads to from `table`: one
/// for each part of it here.
fn boxes_of_row<'a>(
    table: &'a TableBox,
    inside: &[PathStep],
    row: u32,
    out: &mut Vec<&'a TableRowBox>,
) {
    let [
        PathStep::Cell { row: host, col },
        PathStep::Block(idx),
        inside @ ..,
    ] = inside
    else {
        out.extend(table.own_rows().filter(|r| r.source_row == row));
        return;
    };
    for r in table.own_rows() {
        for (c, cell) in r.cells.iter().enumerate() {
            let at = idx.checked_sub(cell.content_offset);
            if r.source_cell(c) == (*host, *col)
                && let Some(block) = at.and_then(|i| cell.content.get(i as usize))
                && let Some(table) = block.as_table()
            {
                boxes_of_row(table, inside, row, out);
            }
        }
    }
}

/// The table `part` with its upper left corner at `(x, y)` of the page, and
/// the tables in its cells. `path` is its own address. The walk is the one of
/// `picture_rects::collect_table`; a table in turned text is left out.
fn collect(
    part: Part<'_>,
    path: &[BridgePathStep],
    (x, y): (f32, f32),
    level: u32,
    out: &mut Vec<TableFrame>,
) {
    if level.saturating_add(1) >= MAX_TABLE_LAYOUT_DEPTH {
        return;
    }
    let mut frame = TableFrame {
        table_path: BridgeBlockPath {
            steps: path.to_vec(),
        },
        rtl: false,
        left: f32::INFINITY,
        right: f32::NEG_INFINITY,
        rows: Vec::with_capacity(part.table.rows.len()),
    };
    let mut inside = Vec::new();
    /* The first row here may be the rest of the last one there. */
    let earlier = part.before.and_then(|t| t.own_rows().next_back());
    for (r, row) in part.table.rows.iter().enumerate() {
        let (left, top) = (x + row.origin.x, y + row.origin.y);
        let below = part.table.rows.get(r + 1);
        /* The row the table goes on with behind this page: the rest of this
        one, or the next. */
        let onward = match below {
            Some(_) => None,
            None => part.next.and_then(|t| t.own_rows().next()),
        };
        let rest = onward.filter(|n| n.source_row == row.source_row);
        let begun = earlier.filter(|b| !row.repeated && b.source_row == row.source_row);
        let under = below.or(onward);
        let mut cells = Vec::with_capacity(row.cells.len());
        for (c, cell) in row.cells.iter().enumerate() {
            let from = left + cell.origin.x;
            let to = from + cell.size.width;
            frame.left = frame.left.min(from);
            frame.right = frame.right.max(to);
            cells.push(TableFrameCell {
                from: cell.grid_col,
                to: cell.grid_col + u32::from(cell.grid_span.max(1)) - 1,
                left: from,
                right: to,
                joined: under.is_some_and(|u| {
                    let mut cells = u.cells.iter();
                    cells.any(|b| b.grid_col == cell.grid_col && b.v_merge == VMergeRole::Continue)
                }),
            });
            let content = cell
                .content_transform()
                .then(layout::Transform::translate(left, top));
            let Some((cx, cy)) = content.as_translation() else {
                continue;
            };
            if cell.v_merge == VMergeRole::Continue {
                continue;
            }
            let (source_row, col) = row.source_cell(c);
            for (i, block) in cell.content.iter().enumerate() {
                let Some(table) = block.as_table() else {
                    continue;
                };
                let idx = cell.content_offset + i as u32;
                let next = rest
                    .and_then(|n| n.cells.get(c))
                    .filter(|n| n.content_offset == idx)
                    .and_then(|n| n.content.first()?.as_table());
                let before = begun
                    .and_then(|b| b.cells.get(c))
                    .filter(|b| b.content_offset + b.content.len() as u32 == idx + 1)
                    .and_then(|b| b.content.last()?.as_table());
                let mut steps = path.to_vec();
                steps.push(BridgePathStep::Cell {
                    row: source_row,
                    col,
                });
                steps.push(BridgePathStep::Block { idx });
                let at = (cx + table.origin.x, cy + table.origin.y);
                let part = Part {
                    before,
                    table,
                    next,
                };
                collect(part, &steps, at, level + 1, &mut inside);
            }
        }
        frame.rows.push(TableFrameRow {
            row: row.source_row,
            top,
            bottom: top + row.size.height,
            repeated: row.repeated,
            cut: rest.is_some(),
            cells,
        });
    }
    if frame.left <= frame.right {
        out.push(frame);
    }
    out.append(&mut inside);
}
