//! Issue #1240 — Alt+Shift+Up / Down: what is selected goes past what stands
//! beside it, paragraphs among the blocks of their container and rows in
//! their table.
//!
//! What cannot be torn apart is passed, and moves, in one piece: a table, the
//! blocks or rows inside a content control the selection is not in, a field
//! over several paragraphs (a table of contents), a drop cap and its text, a
//! line made of several paragraphs whose marks are struck (#1409), rows with a
//! cell merged over them. The edge of a control the selection IS in is a wall like the edge of
//! a cell. At the first and the last place nothing happens.

use std::collections::HashSet;
use std::ops::RangeInclusive;

use crate::envelope::Enveloped;
use crate::page_decor::drop_cap_from_bag;
use crate::paragraph_run::fields_across;
use crate::table_sort::{SortedRows, closes, opens, shared_envelopes};
use crate::tracked_sort::gone;
use crate::{
    Block, BlockPath, DocumentTree, ParagraphRun, ReviewStamp, RunRefusal, SortRefusal, Table,
    TableRow, VMergeRole, mutate_cell_blocks_in_top,
};

/// The units of `places` from `lower` on go in front of the others of them.
#[derive(Debug, PartialEq, Eq)]
struct Pass {
    places: RangeInclusive<usize>,
    lower: usize,
}

impl Pass {
    /// The units of both parts, by their index now, in their new order.
    fn order(&self) -> impl Iterator<Item = usize> + Clone + use<> {
        let (first, last) = (*self.places.start(), *self.places.end());
        (self.lower..=last).chain(first..self.lower)
    }

    /// Where the units `from ..= to`, one of the two parts, stand afterwards.
    fn now(&self, up: bool, (from, to): (usize, usize)) -> (usize, usize) {
        match up {
            true => (*self.places.start(), *self.places.start() + (to - from)),
            false => (*self.places.end() - (to - from), *self.places.end()),
        }
    }

    /// The envelopes around both parts: they stay around their places. One
    /// that begins and ends in the same part goes along with it.
    fn staying<T: Enveloped>(&self, units: &[&T]) -> HashSet<u32> {
        let mut around = shared_envelopes(units.iter().copied());
        if around.is_empty() {
            return around;
        }
        let (first, last) = (*self.places.start(), *self.places.end());
        for part in [&units[first..self.lower], &units[self.lower..=last]] {
            let bodies = || part.iter().filter_map(|u| u.envelope());
            let opened: HashSet<u32> = bodies()
                .flat_map(|b| b.before.iter().filter_map(opens))
                .collect();
            for id in bodies().flat_map(|b| b.after.iter().filter_map(closes)) {
                if opened.contains(&id) {
                    around.remove(&id);
                }
            }
        }
        around
    }
}

/// Per unit: how many envelopes shared with other units are around it, and
/// how many of them run on to the next one.
fn envelopes_over<T: Enveloped>(units: &[&T]) -> Vec<(u32, u32)> {
    let shared = shared_envelopes(units.iter().copied());
    if shared.is_empty() {
        return vec![(0, 0); units.len()];
    }
    let count = |ids: &mut dyn Iterator<Item = u32>| ids.filter(|id| shared.contains(id)).count();
    let mut open = 0u32;
    units
        .iter()
        .map(|u| {
            let body = u.envelope();
            let before = body.iter().flat_map(|b| &b.before);
            let after = body.iter().flat_map(|b| &b.after);
            open += count(&mut before.filter_map(opens)) as u32;
            let around = open;
            open = open.saturating_sub(count(&mut after.filter_map(closes)) as u32);
            (around, open)
        })
        .collect()
}

/// What the units `from ..= to` go past, `up` or down; `None` where there is
/// nothing. `joined(n)`: units `n` and `n + 1` hang together; a unit that is
/// `gone` is no neighbour, what stands behind it is.
fn pass<T: Enveloped>(
    units: &[&T],
    (from, to): (u32, u32),
    up: bool,
    joined: impl Fn(usize) -> bool,
    gone: impl Fn(usize) -> bool,
) -> Option<(Pass, (usize, usize))> {
    let last = units.len().checked_sub(1)?;
    let (mut from, mut to) = ((from as usize).min(last), (to as usize).min(last));
    if from > to || (from..=to).all(&gone) {
        return None;
    }
    let over = envelopes_over(units);
    /* The envelopes around all that is selected. */
    let within = over[from..to].iter().map(|(_, on)| *on);
    let level = within.chain([over[from].0, over[to].0]).min()?;
    let one_piece = |n: usize| over[n].1 > level || joined(n);
    while from > 0 && one_piece(from - 1) {
        from -= 1;
    }
    while to < last && one_piece(to) {
        to += 1;
    }
    let mut living = false;
    let places = if up {
        let mut first = from;
        while first > 0 && over[first - 1].1 >= level && (!living || one_piece(first - 1)) {
            first -= 1;
            living |= !gone(first);
        }
        first..=to
    } else {
        let mut end = to;
        while end < last && over[end].1 >= level && (!living || one_piece(end)) {
            end += 1;
            living |= !gone(end);
        }
        from..=end
    };
    let lower = if up { from } else { to + 1 };
    living.then_some((Pass { places, lower }, (from, to)))
}

impl DocumentTree {
    /// The blocks of `run` past what stands above (`up`) or below them, with
    /// what hangs on them, and where they are now. `Ok(None)` when there is
    /// nothing to pass.
    pub fn try_move_blocks(
        &self,
        run: &ParagraphRun,
        up: bool,
    ) -> Result<Option<(Self, ParagraphRun)>, RunRefusal> {
        let Some(blocks) = self.run_container(run) else {
            return Ok(None);
        };
        let fields = fields_over(&blocks);
        let joined = |n: usize| {
            fields[n]
                || is_drop_cap(blocks[n], blocks.get(n + 1).copied())
                || self.one_line(run, n as u32)
        };
        let past = pass(&blocks, (run.from, run.to), up, joined, |_| false);
        let Some((pass, moving)) = past else {
            return Ok(None);
        };
        if blocks[moving.0..=moving.1].iter().any(|b| ends_section(b)) {
            return Err(RunRefusal::SectionBreak);
        }
        let (first, last) = (*pass.places.start(), *pass.places.end());
        if tears_field(&blocks[first..pass.lower]) || tears_field(&blocks[pass.lower..=last]) {
            return Err(RunRefusal::Field);
        }
        let order: Vec<usize> = pass.order().collect();
        let ends_in_table = last + 1 == blocks.len()
            && order
                .last()
                .is_some_and(|n| blocks[*n].as_paragraph().is_none());
        let places = ParagraphRun {
            from: first as u32,
            to: last as u32,
            ..run.clone()
        };
        let around = pass.staying(&blocks);
        let Some(mut out) = self.blocks_in_order(&places, &order, &around) else {
            return Ok(None);
        };
        if !out.keeps_lines(self, &places) {
            return Err(RunRefusal::StruckMark);
        }
        if ends_in_table {
            out.end_with_paragraph(run);
        }
        let (from, to) = pass.now(up, moving);
        let now = ParagraphRun {
            from: from as u32,
            to: to as u32,
            ..run.clone()
        };
        Ok(Some((out, now)))
    }

    /// A document, a story and a cell end with a paragraph (ECMA-376
    /// §17.4.65): an empty one behind the table that is last now.
    fn end_with_paragraph(&mut self, run: &ParagraphRun) {
        let empty = Block::Paragraph(self.new_paragraph());
        if run.container.is_empty() {
            self.blocks.push(empty);
        } else {
            let _ = mutate_cell_blocks_in_top(&mut self.blocks, &run.container, |cell| {
                cell.push(empty);
            });
        }
    }

    /// What the rows `from ..= to` of the table `t` go past.
    fn rows_past(
        t: &Table,
        rows: (u32, u32),
        up: bool,
        gone: impl Fn(&TableRow) -> bool,
    ) -> Option<Pass> {
        let units: Vec<&TableRow> = t.rows.iter().collect();
        let joined = |n: usize| merged_over(units.get(n + 1).copied());
        pass(&units, rows, up, joined, |n| gone(units[n])).map(|(pass, _)| pass)
    }

    /// The rows `from ..= to` of the table at `table` past the row above
    /// (`up`) or below them. `None` when there is none.
    pub fn try_move_rows(&self, table: &BlockPath, rows: (u32, u32), up: bool) -> Option<Self> {
        let t = self.table_at_path(table)?;
        let pass = Self::rows_past(t, rows, up, |_| false)?;
        let units: Vec<&TableRow> = t.rows.iter().collect();
        let around = pass.staying(&units);
        let order = pass.order().collect();
        let range = pass.places;
        self.rows_in_order(table, &SortedRows { range, order }, &around)
    }

    /// [`Self::try_move_rows`] with review mode on, recorded as a sort is
    /// (`tracked_sort`): the new tree, and where each row stands in it. The
    /// rows that move are struck and come anew, not those they go past, so the
    /// next step of the same rows leaves no second trace. A row that is
    /// deleted already is no neighbour.
    pub fn tracked_move_rows(
        &self,
        table: &BlockPath,
        rows: (u32, u32),
        up: bool,
        review: ReviewStamp<'_>,
    ) -> Result<Option<(Self, Vec<u32>)>, SortRefusal> {
        let t = self.table_at_path(table).ok_or(SortRefusal::NoTable)?;
        let Some(pass) = Self::rows_past(t, rows, up, gone) else {
            return Ok(None);
        };
        if pass.places.clone().any(|r| merged_over(t.rows.get(r))) {
            return Err(SortRefusal::VerticalMerge);
        }
        let order = pass.order().filter(|r| !gone(&t.rows[*r])).collect();
        let took = match up {
            true => pass.lower..pass.places.end() + 1,
            false => *pass.places.start()..pass.lower,
        };
        let range = pass.places;
        self.tracked_rows_in_order(table, SortedRows { range, order }, took, review)
            .map(Some)
    }
}

/// A cell of the row above goes on in `row`.
fn merged_over(row: Option<&TableRow>) -> bool {
    let goes_on = |c: &crate::TableCell| c.props.v_merge == VMergeRole::Continue;
    row.is_some_and(|r| r.cells.iter().any(goes_on))
}

fn ends_section(block: &Block) -> bool {
    block
        .as_paragraph()
        .is_some_and(|p| p.section_end.is_some())
}

/// `block` is the drop cap of the text in `next`.
fn is_drop_cap(block: &Block, next: Option<&Block>) -> bool {
    let frame = |p: &crate::Paragraph| drop_cap_from_bag(&p.props.grab_bag).is_some();
    block.as_paragraph().is_some_and(frame) && next.is_some_and(|b| b.as_paragraph().is_some())
}

/// Per block: a field that begins in it or above it ends below it.
fn fields_over(blocks: &[&Block]) -> Vec<bool> {
    let mut open = Vec::new();
    let mut change = vec![0i64; blocks.len() + 1];
    for (n, block) in blocks.iter().enumerate() {
        let (ends, begins) = block.as_paragraph().map_or((0, 0), fields_across);
        for from in (0..ends).filter_map(|_| open.pop()) {
            change[from] += 1;
            change[n] -= 1;
        }
        open.extend(std::iter::repeat_n(n, begins));
    }
    let running = change[..blocks.len()].iter().scan(0, |over, by| {
        *over += by;
        Some(*over > 0)
    });
    running.collect()
}

/// A field begins or ends in `part` and has its other end elsewhere, or none:
/// moved, it would take in what does not belong to it.
fn tears_field(part: &[&Block]) -> bool {
    let mut open = 0;
    for p in part.iter().filter_map(|b| b.as_paragraph()) {
        let (ends, begins) = fields_across(p);
        if ends > open {
            return true;
        }
        open = open - ends + begins;
    }
    open > 0
}

#[cfg(test)]
#[path = "block_move_tests.rs"]
mod tests;
