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
//!
//! A control that goes as a whole, with something around it, may go although
//! its content is locked: that is what `sdtLocked` is for.

use crate::content_control::{
    ContentControl, ControlKind, ControlRefusal, ControlSite, Found, PlacedControl, at_or_before,
    find, first_pos, last_pos, walk,
};
use crate::{
    BlockPath, DocumentTree, GridRect, LogicalPos, PathStep, RangeTarget, Table, TableRow,
    row_extents,
};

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
    RowGone(u32),
    /// A column comes in beside this one and takes half its width.
    ColumnInserted(u32),
    ColumnGone(u32),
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

    /// The change with a table that loses its only row or column gone.
    fn settled(&self, change: TableTouch) -> TableTouch {
        match change {
            TableTouch::RowGone(_) if self.table.rows.len() <= 1 => TableTouch::Gone,
            TableTouch::ColumnGone(_) if self.table.grid_width() <= 1 => TableTouch::Gone,
            c => c,
        }
    }

    /// Whether `change` changes something a control at `place` holds.
    fn changes(&self, place: Place, change: TableTouch) -> bool {
        use TableTouch as C;
        match place {
            Place::Around { .. } => true,
            Place::Rows(a, b) => match change {
                C::Properties | C::Gone => false,
                C::Widths | C::ColumnInserted(_) | C::ColumnGone(_) => true,
                C::Rows(x, y) => overlap((a, b), (x.min(y), x.max(y))),
                C::RowsMoved(x, y) => a < b && overlap((a, b), (x.min(y), x.max(y))),
                C::RowInserted(at) => a < at && at <= b,
                C::RowGone(r) => a <= r && r <= b,
                C::Cells(r) | C::CellsMerged(r) => {
                    let r = r.normalized();
                    overlap((a, b), (r.top, r.bottom))
                }
            },
            Place::Cells { row, from, to } => {
                let cols = grid_cols(self.table.rows.get(row as usize), from, to);
                match change {
                    C::Widths => true,
                    C::ColumnInserted(c) | C::ColumnGone(c) => overlap(cols, (c, c)),
                    C::Cells(r) | C::CellsMerged(r) => {
                        let r = r.normalized();
                        r.top <= row && row <= r.bottom && overlap(cols, (r.left, r.right))
                    }
                    C::Properties
                    | C::Rows(..)
                    | C::RowsMoved(..)
                    | C::RowInserted(_)
                    | C::RowGone(_)
                    | C::Gone => false,
                }
            }
            Place::In { .. } => false,
        }
    }

    /// Whether a control at `place` goes with what `change` takes.
    fn takes(&self, place: Place, change: TableTouch) -> bool {
        use TableTouch as C;
        match (place, change) {
            (Place::Around { alone }, C::Gone) => alone,
            (Place::Around { .. }, _) => false,
            (_, C::Gone) => true,
            (Place::Rows(a, b), C::RowGone(r)) => a == b && a == r,
            (Place::Cells { row, .. }, C::RowGone(r)) => row == r,
            (Place::In { row, cell }, C::RowGone(r)) => {
                /* A cell merged downwards hands its content to the next row. */
                let handed = self.table.merges_starting_in_row(row as usize);
                row == r && !handed.iter().any(|(i, _)| *i == cell as usize)
            }
            (Place::Cells { row, from, to }, C::ColumnGone(c)) => {
                grid_cols(self.table.rows.get(row as usize), from, to) == (c, c)
            }
            (Place::In { row, cell }, C::ColumnGone(c)) => {
                grid_cols(self.table.rows.get(row as usize), cell, cell) == (c, c)
            }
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
                C::RowInserted(at) => a < at && at <= b,
                C::RowGone(r) => a <= r && r <= b,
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

impl DocumentTree {
    /// Whether the content of `c` is fixed: by its own lock, or by that of a
    /// control it stands in.
    pub fn content_is_locked(&self, c: &PlacedControl) -> bool {
        let mut found = Vec::new();
        walk(self.blocks.iter(), &mut Vec::new(), &mut found);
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
        walk(self.blocks.iter(), &mut Vec::new(), &mut found);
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
                        free_in_group(i, &c).iter().any(|inner| {
                            site.place(inner)
                                .is_some_and(|place| site.holds_all(place, change))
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
