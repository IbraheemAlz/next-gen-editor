//! Issue #1045 — what the lock of a content control holds against a command
//! that types nothing: formatting, lists, tables, pictures.
//!
//! [`DocumentTree::control_refusal`] answers for text that goes and text that
//! comes in. Such a command changes something else: the look of characters,
//! whole paragraphs, the rows of a table. [`Touch`] says what, and
//! [`DocumentTree::lock_refusal`] whether a lock is in its way:
//!
//! - `contentLocked`: nothing between the control's edges changes. A control
//!   around paragraphs, rows or a cell holds them with their properties. One
//!   inside a line holds its characters: its paragraph can be aligned as long
//!   as the selection does not reach into it.
//! - `sdtLocked`: the control does not go with the row, the column or the
//!   table it stands in.
//! - What is in a free control inside a group is free, the rest of the group
//!   is not.
//! - A cell merged over rows is one cell, whichever of its rows a command
//!   names (issue #1385), and lives on in the next row when its first one goes.
//!
//! A control that goes as a whole, with something around it, may go although
//! its content is locked: that is what `sdtLocked` is for.

use crate::content_control::{
    ContentControl, ControlKind, ControlRefusal, ControlSite, Found, PlacedControl, Reach,
    at_or_before, find, first_pos, last_pos, walk, walk_table,
};
use crate::{
    BlockPath, DocumentTree, GridRect, LogicalPos, PathStep, RangeTarget, Table, TableRow,
    row_extents,
};
use std::collections::HashSet;

/// What a command that types nothing changes.
#[derive(Debug, Clone, Copy)]
pub enum Touch<'a> {
    /// The characters of these ranges, and the marks they cover.
    Characters(&'a [RangeTarget]),
    /// These paragraphs, whole; the bytes are what the selection covers.
    Paragraphs(&'a [RangeTarget]),
    /// Something of the table at this path.
    Table(&'a BlockPath, TableTouch),
}

/// What a command changes of a table. Rows and grid columns, both inclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableTouch {
    /// What is said of the whole: its style, place and direction.
    Properties,
    /// The widths of its columns, which every cell states.
    Widths,
    /// The properties of these rows.
    Rows(u32, u32),
    /// These rows change places.
    RowsMoved(u32, u32),
    /// A row comes in front of this one.
    RowInserted(u32),
    /// The table becomes two in front of this row, and a merged cell there too.
    Cut(u32),
    RowsGone(u32, u32),
    /// A column comes in beside this one and takes half its width.
    ColumnInserted(u32),
    ColumnsGone(u32, u32),
    /// The properties of these cells.
    Cells(GridRect),
    /// These cells become one.
    CellsMerged(GridRect),
    /// The table goes.
    Gone,
}

/// Where a control stands to a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// It holds the table; `alone`: and nothing else, as a block.
    Around { alone: bool },
    /// It is around these rows.
    Rows(u32, u32),
    /// It is around the cells `from..=to` (cell indices) of this row.
    Cells { row: u32, from: u32, to: u32 },
    /// It is in this cell.
    In { row: u32, cell: u32 },
}

fn overlap((a, b): (u32, u32), (x, y): (u32, u32)) -> bool {
    a <= y && x <= b
}

fn within((a, b): (u32, u32), (x, y): (u32, u32)) -> bool {
    x <= a && b <= y
}

/// The grid columns of the cells `from..=to` of `row`.
fn grid_cols(row: Option<&TableRow>, from: u32, to: u32) -> (u32, u32) {
    let ends = |i: u32| {
        row.and_then(|r| row_extents(r).nth(i as usize))
            .map(|(_, start, span)| (start as u32, (start + span.max(1) - 1) as u32))
    };
    (
        ends(from).map_or(from, |e| e.0),
        ends(to).map_or(to, |e| e.1),
    )
}

/// The table a change is about, and its first and last caret position.
struct Site<'a> {
    path: &'a BlockPath,
    table: &'a Table,
    first: LogicalPos,
    last: LogicalPos,
}

impl Site<'_> {
    fn cell_step(&self, path: &BlockPath) -> Option<(u32, u32)> {
        match path.steps.get(self.path.steps.len()) {
            Some(PathStep::Cell { row, col }) => Some((*row, *col)),
            _ => None,
        }
    }

    fn place(&self, f: &Found<'_>) -> Option<Place> {
        let own = |t: &BlockPath| t == self.path;
        let anchor = match &f.site {
            ControlSite::Row { table, row, .. } if own(table) => {
                let last = self.cell_step(&f.end.path).map_or(*row, |(r, _)| r);
                return Some(Place::Rows(*row, last.max(*row)));
            }
            ControlSite::Cell {
                table, row, cell, ..
            } if own(table) => {
                let last = self.cell_step(&f.end.path).map_or(*cell, |(_, c)| c);
                return Some(Place::Cells {
                    row: *row,
                    from: *cell,
                    to: last.max(*cell),
                });
            }
            ControlSite::Run { para, .. } => para,
            ControlSite::Block { block, .. } => block,
            ControlSite::Row { table, .. } | ControlSite::Cell { table, .. } => table,
        };
        if anchor.steps.starts_with(&self.path.steps)
            && let Some((row, cell)) = self.cell_step(anchor)
        {
            return Some(Place::In { row, cell });
        }
        (at_or_before(&f.start, &self.first) && at_or_before(&self.last, &f.end)).then(|| {
            let block = matches!(&f.site, ControlSite::Block { block, .. } if own(block));
            Place::Around {
                alone: block && f.end == self.last,
            }
        })
    }

    /// The change with a table that loses all its rows or columns gone.
    fn settled(&self, change: TableTouch) -> TableTouch {
        let all = |(from, to): (u32, u32), count: usize| {
            count <= 1 || (from == 0 && to as usize + 1 >= count)
        };
        match change {
            TableTouch::RowsGone(a, b) if all((a, b), self.table.rows.len()) => TableTouch::Gone,
            TableTouch::ColumnsGone(a, b) if all((a, b), self.table.grid_width()) => {
                TableTouch::Gone
            }
            c => c,
        }
    }

    /// Whether what `change` does to the cells of `r` is done to this one too:
    /// a merged cell is one, whichever of its places `r` names.
    fn meets(&self, row: u32, cell: u32, r: GridRect) -> bool {
        let own = self.table.cell_region(row, cell);
        own.is_some_and(|own| {
            overlap((own.left, own.right), (r.left, r.right))
                && overlap((own.top, own.bottom), (r.top, r.bottom))
        })
    }

    /// `change` with the merged cells it reaches whole.
    fn whole(&self, change: TableTouch) -> TableTouch {
        let whole = |r: GridRect| {
            let r = r.normalized();
            let cells = self.table.owners_in_rect(r).into_iter();
            cells
                .filter_map(|(row, cell)| self.table.cell_region(row as u32, cell as u32))
                .fold(r, GridRect::union)
        };
        match change {
            TableTouch::Cells(r) => TableTouch::Cells(whole(r)),
            TableTouch::CellsMerged(r) => TableTouch::CellsMerged(whole(r)),
            c => c,
        }
    }

    /// Whether cell `cell` of `row` takes over a merged cell when the rows from
    /// `x` to `y` go: its first row is among them, this one the next that stays.
    fn inherits(&self, row: u32, cell: u32, (x, y): (u32, u32)) -> bool {
        let own = || self.table.cell_region(row, cell);
        row.checked_sub(1) == Some(y) && own().is_some_and(|own| (x..=y).contains(&own.top))
    }

    /// Whether the merged cell that cell `cell` of `row` is of goes on over the
    /// upper edge of row `at`.
    fn is_cut(&self, row: u32, cell: u32, at: u32) -> bool {
        let own = self.table.cell_region(row, cell);
        own.is_some_and(|own| own.top < at && at <= own.bottom)
    }

    /// Whether `change` changes something a control at `place` holds.
    fn changes(&self, place: Place, change: TableTouch) -> bool {
        use TableTouch as C;
        /* A merged cell reaches in over the first or the last row. */
        let reaches_in = |rows: [u32; 2], hit: &dyn Fn(u32, u32) -> bool| {
            rows.into_iter().any(|row| {
                let cells = self.table.rows.get(row as usize);
                let mut cells = 0..cells.map_or(0, |r| r.cells.len()) as u32;
                cells.any(|cell| hit(row, cell))
            })
        };
        match place {
            Place::Around { .. } => true,
            Place::Rows(a, b) => match change {
                C::Properties | C::Gone => false,
                C::Widths | C::ColumnInserted(_) | C::ColumnsGone(..) => true,
                C::Rows(x, y) => overlap((a, b), (x.min(y), x.max(y))),
                C::RowsMoved(x, y) => a < b && overlap((a, b), (x.min(y), x.max(y))),
                C::RowInserted(at) => a < at && at <= b,
                C::Cut(at) => {
                    (a < at && at <= b)
                        || reaches_in([a, b], &|row, cell| self.is_cut(row, cell, at))
                }
                C::RowsGone(x, y) => {
                    overlap((a, b), (x, y))
                        || reaches_in([a, a], &|row, cell| self.inherits(row, cell, (x, y)))
                }
                C::Cells(r) | C::CellsMerged(r) => {
                    let r = r.normalized();
                    overlap((a, b), (r.top, r.bottom))
                        || reaches_in([a, b], &|row, cell| self.meets(row, cell, r))
                }
            },
            Place::Cells { row, from, to } => {
                let cols = grid_cols(self.table.rows.get(row as usize), from, to);
                match change {
                    C::Widths => true,
                    C::ColumnInserted(c) => overlap(cols, (c, c)),
                    C::ColumnsGone(x, y) => overlap(cols, (x, y)),
                    C::Cells(r) | C::CellsMerged(r) => {
                        let r = r.normalized();
                        (from..=to).any(|c| self.meets(row, c, r))
                    }
                    /* One of several cells would go on without the control. */
                    C::RowsGone(x, y) if x <= row && row <= y => {
                        from < to && (from..=to).any(|c| self.is_handed_down((row, c), y))
                    }
                    C::RowsGone(x, y) => (from..=to).any(|c| self.inherits(row, c, (x, y))),
                    C::Cut(at) => (from..=to).any(|c| self.is_cut(row, c, at)),
                    C::Properties
                    | C::Rows(..)
                    | C::RowsMoved(..)
                    | C::RowInserted(_)
                    | C::Gone => false,
                }
            }
            Place::In { .. } => false,
        }
    }

    /// Whether the cell merges downwards past row `last`: what it holds goes to
    /// the rows below when those above go.
    fn is_handed_down(&self, (row, cell): (u32, u32), last: u32) -> bool {
        let r = self.table.rows.get(row as usize);
        let column = r.and_then(|r| row_extents(r).nth(cell as usize));
        column.is_some_and(|(_, start, _)| {
            let (top, bottom) = self.table.vmerge_run_rows(row as usize, start);
            top == row as usize && bottom > last as usize
        })
    }

    /// Whether a control at `place` goes with what `change` takes.
    fn takes(&self, place: Place, change: TableTouch) -> bool {
        use TableTouch as C;
        match (place, change) {
            (Place::Around { alone }, C::Gone) => alone,
            (Place::Around { .. }, _) => false,
            (_, C::Gone) => true,
            (Place::Rows(a, b), C::RowsGone(x, y)) => within((a, b), (x, y)),
            /* Around one merged cell it goes on with it in the next row. */
            (Place::Cells { row, from, to }, C::RowsGone(x, y)) => {
                let stays = from == to && self.is_handed_down((row, from), y);
                x <= row && row <= y && !stays
            }
            (Place::In { row, cell }, C::RowsGone(x, y)) => {
                x <= row && row <= y && !self.is_handed_down((row, cell), y)
            }
            (Place::Cells { row, from, to }, C::ColumnsGone(x, y)) => within(
                grid_cols(self.table.rows.get(row as usize), from, to),
                (x, y),
            ),
            (Place::In { row, cell }, C::ColumnsGone(x, y)) => within(
                grid_cols(self.table.rows.get(row as usize), cell, cell),
                (x, y),
            ),
            (Place::Cells { .. }, C::CellsMerged(_)) => self.changes(place, change),
            _ => false,
        }
    }

    /// Whether all that `change` changes is in a control at `place`.
    fn holds_all(&self, place: Place, change: TableTouch) -> bool {
        use TableTouch as C;
        match place {
            Place::Around { .. } => true,
            Place::Rows(a, b) => match change {
                C::Rows(x, y) | C::RowsMoved(x, y) => within((x.min(y), x.max(y)), (a, b)),
                C::RowInserted(at) | C::Cut(at) => a < at && at <= b,
                C::RowsGone(x, y) => within((x, y), (a, b)),
                C::Cells(r) | C::CellsMerged(r) => {
                    let r = r.normalized();
                    within((r.top, r.bottom), (a, b))
                }
                _ => false,
            },
            Place::Cells { row, from, to } => match change {
                C::Cells(r) | C::CellsMerged(r) => {
                    let r = r.normalized();
                    let cols = grid_cols(self.table.rows.get(row as usize), from, to);
                    (r.top, r.bottom) == (row, row) && within((r.left, r.right), cols)
                }
                _ => false,
            },
            Place::In { .. } => false,
        }
    }
}

/// The targets among `targets` (in document order) in the paragraphs `f` is in.
fn reached<'t>(targets: &'t [RangeTarget], f: &Found<'_>) -> &'t [RangeTarget] {
    let from = targets.partition_point(|t| t.path.cmp_doc_order(&f.start.path).is_lt());
    let to = targets.partition_point(|t| t.path.cmp_doc_order(&f.end.path).is_le());
    targets.get(from..to).unwrap_or(&[])
}

/// Whether formatting `t` changes something `f` holds.
fn reaches_into(t: &RangeTarget, f: &Found<'_>, paragraphs: bool) -> bool {
    if !matches!(f.site, ControlSite::Run { .. }) {
        return paragraphs || t.lo < t.hi || t.mark;
    }
    let (start, end) = (f.start.offset, f.end.offset);
    if t.lo == t.hi {
        paragraphs && start < t.lo && t.lo < end
    } else {
        t.lo < end && start < t.hi
    }
}

/// Whether all that formatting `t` changes is in `f`.
fn holds_target(f: &Found<'_>, t: &RangeTarget, paragraphs: bool) -> bool {
    let inside =
        f.start.path.cmp_doc_order(&t.path).is_le() && t.path.cmp_doc_order(&f.end.path).is_le();
    match f.site {
        ControlSite::Run { .. } => {
            !paragraphs && inside && f.start.offset <= t.lo && t.hi <= f.end.offset
        }
        _ => inside,
    }
}

/// Whether the opener can lock anything, without parsing it.
fn may_lock(xml: &[u8]) -> bool {
    let has = |needle: &[u8]| find(xml, 0, needle).is_some();
    has(b"ocked") || has(b"group")
}

impl Table {
    /// Its cells, by row and index, in a control around cells or rows whose
    /// content is fixed. A command about the cells beside them, which the locks
    /// allow, leaves these as they are.
    pub(crate) fn fixed_cells(&self) -> HashSet<(usize, usize)> {
        let root = BlockPath { steps: Vec::new() };
        let start = LogicalPos::new(root.clone(), 0);
        let site = Site {
            path: &root,
            table: self,
            first: start.clone(),
            last: start,
        };
        let mut found = Vec::new();
        walk_table(self, Reach::default(), &mut Vec::new(), &mut found);
        let mut out = HashSet::new();
        for f in found.iter().filter(|f| may_lock(f.xml)) {
            if !ContentControl::parse(f.xml).is_some_and(|c| c.content_locked) {
                continue;
            }
            match site.place(f) {
                Some(Place::Rows(from, to)) => {
                    for r in from as usize..=to as usize {
                        let cells = self.rows.get(r).map_or(0, |row| row.cells.len());
                        out.extend((0..cells).map(|c| (r, c)));
                    }
                }
                Some(Place::Cells { row, from, to }) => {
                    out.extend((from..=to).map(|c| (row as usize, c as usize)));
                }
                _ => {}
            }
        }
        out
    }
}

impl DocumentTree {
    /// Whether the content of `c` is fixed: by its own lock, or by that of a
    /// control it stands in.
    pub fn content_is_locked(&self, c: &PlacedControl) -> bool {
        /* Every key asks for the control it is in: only what is around that
        is read (issue #1144). */
        let found = self.controls_touching(&c.start, &c.start);
        let Some(own) = found.iter().position(|f| f.site == c.site) else {
            return c.control.content_locked;
        };
        /* From `c` outwards; a group leaves the free controls in it free. */
        let mut free = false;
        for f in found[..=own].iter().rev() {
            let around = at_or_before(&f.start, &c.start) && at_or_before(&c.end, &f.end);
            let Some(k) = around.then(|| ContentControl::parse(f.xml)).flatten() else {
                continue;
            };
            if k.content_locked && !(free && k.kind == ControlKind::Group) {
                return true;
            }
            free |= !k.content_locked;
        }
        false
    }

    /// Whether what comes in front of the block at `at` (one behind the last:
    /// at the end) comes into locked content.
    pub fn gap_is_locked(&self, at: &BlockPath) -> bool {
        let Some((blocks, k)) = self.blocks_around(at) else {
            return false;
        };
        let place = |k: usize| crate::block_path_in(&at.steps[..at.steps.len() - 1], k as u32);
        let start = |k: usize| Some(first_pos(blocks.get(k)?, &mut place(k).steps));
        let end = |k: usize| Some(last_pos(blocks.get(k)?, &mut place(k).steps));
        let beside = k.checked_sub(1).and_then(end).zip(start(k));
        /* At an end of the container only what is around all of it counts. */
        let ends = || start(0).zip(end(blocks.len().checked_sub(1)?));
        let around = |c: &PlacedControl| match &c.site {
            ControlSite::Run { .. } => false,
            ControlSite::Block { block, .. } => beside.is_some() || block.parent() != at.parent(),
            _ => true,
        };
        beside.clone().or_else(ends).is_some_and(|(a, b)| {
            let mut controls = self.content_controls_at(&a, &b).into_iter();
            controls
                .find(around)
                .is_some_and(|c| self.content_is_locked(&c))
        })
    }

    /// Whether the lock of a content control is in the way of `change`. Of
    /// several, the innermost control says why.
    pub fn lock_refusal(&self, change: Touch<'_>) -> Option<ControlRefusal> {
        let mut found = Vec::new();
        walk(
            self.blocks.iter(),
            Reach::default(),
            &mut Vec::new(),
            &mut found,
        );
        if !found.iter().any(|f| may_lock(f.xml)) {
            return None;
        }
        /* The free controls behind (that is, in) the group at `i`. */
        let free_in_group = |i: usize, c: &ContentControl| -> Vec<&Found<'_>> {
            if c.kind != ControlKind::Group {
                return Vec::new();
            }
            found[i + 1..]
                .iter()
                .take_while(|f| at_or_before(&f.start, &found[i].end))
                .filter(|f| at_or_before(&f.end, &found[i].end))
                .filter(|f| ContentControl::parse(f.xml).is_some_and(|c| !c.content_locked))
                .collect()
        };
        let locks = found
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, f)| may_lock(f.xml));
        match change {
            Touch::Characters(targets) | Touch::Paragraphs(targets) => {
                let paragraphs = matches!(change, Touch::Paragraphs(_));
                for (i, f) in locks {
                    let hit: Vec<&RangeTarget> = reached(targets, f)
                        .iter()
                        .filter(|t| reaches_into(t, f, paragraphs))
                        .collect();
                    if hit.is_empty() {
                        continue;
                    }
                    let Some(c) = ContentControl::parse(f.xml).filter(|c| c.content_locked) else {
                        continue;
                    };
                    let free = free_in_group(i, &c);
                    let freed = |t: &&RangeTarget| {
                        let mut free = free.iter();
                        free.any(|inner| holds_target(inner, t, paragraphs))
                    };
                    if !hit.iter().all(freed) {
                        return Some(ControlRefusal::ContentLocked);
                    }
                }
                None
            }
            Touch::Table(path, change) => {
                let block = self.block_at(path)?;
                let site = Site {
                    path,
                    table: block.as_table()?,
                    first: first_pos(block, &mut path.steps.clone()),
                    last: last_pos(block, &mut path.steps.clone()),
                };
                let change = site.settled(change);
                for (i, f) in locks {
                    let Some(place) = site.place(f) else {
                        continue;
                    };
                    let (changes, takes) = (site.changes(place, change), site.takes(place, change));
                    if !changes && !takes {
                        continue;
                    }
                    let Some(c) = ContentControl::parse(f.xml) else {
                        continue;
                    };
                    let freed = || {
                        let all = site.whole(change);
                        free_in_group(i, &c).iter().any(|inner| {
                            site.place(inner)
                                .is_some_and(|place| site.holds_all(place, all))
                        })
                    };
                    if c.content_locked && changes && !freed() {
                        return Some(ControlRefusal::ContentLocked);
                    }
                    if c.control_locked && takes {
                        return Some(ControlRefusal::ControlLocked);
                    }
                }
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "control_locks_tests.rs"]
mod tests;
