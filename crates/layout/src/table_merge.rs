//! Vertically merged cells (`<w:vMerge>`): a `Restart` cell and the
//! `Continue` cells below it at the same grid column are one cell, whose
//! content, fill and lines the first of them has.
//!
//! - [`fit_merged_cells`] / [`recompute_vmerge_spans`] / [`align_cells`] —
//!   the rows make room for a merged cell's content, the cell is as tall as
//!   the rows it covers, and its content stands at its place in all of them.
//! - [`row_units`] — the rows such cells tie together.
//! - [`part_rows`] / [`part_merged_cells`] — a page break inside such a group:
//!   the cells merged across it go on below it, with the same fill and lines,
//!   and the content that has no room above (issues #91 / #1053 / #168). A
//!   picture and its line go on together, be it that nothing of the cell stays
//!   above; the rows break where they do without it (issue #1359, measured in
//!   Word).
//!
//! Every function is a bounded pass over its input, like those of
//! [`crate::table_split`].

use core::ops::Range;
use std::borrow::Cow;

use engine::VMergeRole;

use crate::boxes::{GapRule, LayoutBlock, Point, TableCellBox, TableRowBox, stacked_height};
use crate::story_wrap::{begins_with_an_object, cut_above_objects};
use crate::table_border::grow_below;
use crate::table_split::{
    RowSplit, SplitRule, raised, restack_rows, shows, split_content, split_row_in_cells,
    top_aligned,
};

/// Rounding between a height that was made to hold a content and the sum of
/// the rows it became (layout units).
const ROUNDING: f32 = 0.01;

/// Whether `row` continues the vertical merge that starts at grid column
/// `col` (a cell spanning over `col` from the left does not start there).
fn continues_merge(row: &TableRowBox, col: u32) -> bool {
    row.cells
        .binary_search_by_key(&col, |c| c.grid_col)
        .is_ok_and(|i| row.cells[i].v_merge == VMergeRole::Continue)
}

/// The rows below row `r` that continue the merge its cell at grid column
/// `col` starts, as an exclusive end.
fn merge_end(rows: &[TableRowBox], r: usize, col: u32) -> usize {
    let below = rows[r + 1..].iter();
    r + 1 + below.take_while(|row| continues_merge(row, col)).count()
}

/// Which cell (row, cell index) of the rows `above` starts the vertical
/// merge that goes on below them at `grid_col`.
pub(crate) fn merge_start(above: &[TableRowBox], grid_col: u32) -> Option<(usize, usize)> {
    above.iter().enumerate().rev().find_map(|(r, row)| {
        let i = row.cells.iter().position(|a| a.grid_col == grid_col)?;
        (row.cells[i].v_merge != VMergeRole::Continue).then_some((r, i))
    })
}

fn height_of(rows: &[TableRowBox]) -> f32 {
    rows.iter().fold(0.0, |h, r| h + r.size.height)
}

/// The groups of the table's rows as `[start, end)` ranges, in order,
/// covering every row exactly once. A row is its own unit unless a vertical
/// merge ties it to its neighbours; overlapping / chained merges fold into
/// one unit.
pub(crate) fn row_units(rows: &[TableRowBox]) -> Vec<(usize, usize)> {
    let span_end = |r: usize| {
        if !rows[r].cells.facts().starts_merge {
            return r + 1;
        }
        let starts = rows[r].cells.iter();
        starts
            .filter(|c| c.v_merge == VMergeRole::Restart)
            .map(|c| merge_end(rows, r, c.grid_col))
            .fold(r + 1, usize::max)
    };
    let mut out = Vec::new();
    let mut s = 0usize;
    while s < rows.len() {
        let mut e = s + 1;
        let mut r = s;
        while r < e {
            e = e.max(span_end(r));
            r += 1;
        }
        out.push((s, e));
        s = e;
    }
    out
}

/// Issue #1053 — the rows a merged cell covers are as high as their own
/// cells ask; what its content needs beyond them makes the LAST of them
/// higher. An exact height stays what it is, and the content is cut where the
/// cell ends ([`TableRowBox::clips`]). The rows are stacked again.
pub fn fit_merged_cells(rows: &mut [TableRowBox]) {
    let mut merges: Vec<(usize, usize, usize)> = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        for (i, c) in row.cells.iter().enumerate() {
            if c.v_merge == VMergeRole::Restart {
                merges.push((merge_end(rows, r, c.grid_col), r, i));
            }
        }
    }
    /* By their last row: the rows above it are final when it is asked. */
    merges.sort_unstable();
    for (end, r, i) in merges {
        let cell = &rows[r].cells[i];
        let needs = cell.content_height() + cell.padding_top + cell.padding_bottom;
        let more = needs - height_of(&rows[r..end - 1]);
        let last = &mut rows[end - 1];
        if more > last.size.height && !last.exact_height {
            last.size.height = more;
            for c in &mut last.cells {
                c.size.height = more;
            }
        }
    }
    restack_rows(rows);
}

/// Derive every `Restart` cell's height from the rows it spans inside this
/// row list, a laid-out table's or a page fragment's: its own row plus the
/// consecutive `Continue` cells below it at the same grid column. The merged
/// cell owns the whole region: its content, its fill and its borders.
pub fn recompute_vmerge_spans(rows: &mut [TableRowBox]) {
    for r in 0..rows.len() {
        for i in 0..rows[r].cells.len() {
            let cell = &rows[r].cells[i];
            if cell.v_merge == VMergeRole::Restart {
                let end = merge_end(rows, r, cell.grid_col);
                let height = rows[r..end].iter().map(|row| row.size.height).sum();
                rows[r].cells[i].size.height = height;
            }
        }
    }
}

/// Move the content of every cell to its vertical place (`<w:vAlign>`, by
/// row and cell index): a merged cell's within all the rows it covers, so
/// once their heights are known ([`recompute_vmerge_spans`]). Content that
/// fills its cell stays at the top.
pub fn align_cells(
    rows: &mut [TableRowBox],
    v_align: impl Fn(usize, usize) -> engine::VerticalAlign,
) {
    for (r, row) in rows.iter_mut().enumerate() {
        for (c, cell) in row.cells.iter_mut().enumerate() {
            let part = match v_align(r, c) {
                engine::VerticalAlign::Top => continue,
                engine::VerticalAlign::Center => 0.5,
                engine::VerticalAlign::Bottom => 1.0,
            };
            /* Turned lines follow each other across the cell. */
            let (room, taken) = match cell.turn {
                Some(_) => (cell.inner_width(), stacked_height(&cell.content)),
                None => (
                    cell.size.height - cell.padding_top - cell.padding_bottom,
                    cell.content_height(),
                ),
            };
            let shift = (room - taken) * part;
            if shift <= 0.0 || cell.v_merge == VMergeRole::Continue {
                continue;
            }
            for block in &mut cell.content {
                let Point { x, y } = block.origin();
                block.set_origin(Point { x, y: y + shift });
            }
        }
    }
}

/// Issues #91 / #1053 — a page break between the rows `cut - 1` and `cut`
/// parts the cells merged across it. Each goes on below it as a cell that
/// looks like the one it began with and holds the content that has no room
/// above, cut at a line boundary under the `rule` of the cut
/// ([`TableCellBox::content_of`] says whose it is). The content stands at the
/// top of both parts (issue #158).
pub(crate) fn part_merged_cells(
    rows: &mut [TableRowBox],
    cut: usize,
    rule: SplitRule,
    gap: GapRule,
) {
    if cut == 0 || cut >= rows.len() {
        return;
    }
    for i in 0..rows[cut].cells.len() {
        let cell = &rows[cut].cells[i];
        if cell.v_merge != VMergeRole::Continue {
            continue;
        }
        let Some((r, s)) = merge_start(&rows[..cut], cell.grid_col) else {
            continue;
        };
        let end = merge_end(rows, r, cell.grid_col);
        let closing = rows[end - 1].closing();
        let room = room_above(rows, r..end, cut, &rows[r].cells[s]);
        let (above, below) = rows.split_at_mut(cut);
        let (from, to) = (&mut above[r], &mut below[0]);
        let (spaced, lower) = (from.spaced, to.border_above - from.border_above);
        let source = from.source_cell(s);
        let start = &mut from.cells[s];
        let mut content = std::mem::take(&mut start.content);
        let mut rest = start.clone();
        grow_below(start, -closing, spaced);
        let mut first = 0;
        if start.turn.is_none()
            && let Cow::Owned(raised) = top_aligned(&content)
        {
            content = raised;
        }
        start.content = content;
        if start.turn.is_some() {
            /* Issue #1061 — turned lines stay above the break, all of them. */
            start.shorten(room - ROUNDING);
            first = start.content.len();
            rest.content = Vec::new();
            rest.turn = None;
        } else if start.content_height() > room {
            let width = start.inner_width();
            (start.content, rest.content, first) =
                split_merged(&start.content, width, room, rule, gap);
        }
        rest.padding_top += lower;
        if spaced {
            rest.gap.top += lower;
        }
        let cell = &mut to.cells[i];
        *cell = TableCellBox {
            origin: cell.origin,
            size: cell.size,
            grid_col: cell.grid_col,
            grid_span: cell.grid_span,
            v_merge: VMergeRole::Restart,
            content_offset: start.content_offset + first as u32,
            content_of: Some(source),
            ..rest
        };
    }
    fit_merged_cells(&mut rows[cut..]);
}

/// [`split_content`] for a merged cell, whose rows part at `room` whatever it
/// holds: a picture without room there goes on together with its line (issue
/// #1359). On a page of its own that no picture fits, the cut falls as it does.
fn split_merged(
    content: &[LayoutBlock],
    width: f32,
    room: f32,
    rule: SplitRule,
    gap: GapRule,
) -> (Vec<LayoutBlock>, Vec<LayoutBlock>, usize) {
    let room = match rule {
        SplitRule::EveryCell => cut_above_objects(content, width, room),
        SplitRule::AnyCell => room,
    };
    split_content(content, room, rule, gap)
}

/// The room a break in front of row `cut` leaves for the content of `c`, which
/// is merged over `rows`: the line that closes the table is below its last part
/// only.
fn room_above(all: &[TableRowBox], rows: Range<usize>, cut: usize, c: &TableCellBox) -> f32 {
    let closing = all[rows.end - 1].closing();
    let high = height_of(&all[rows.start..cut]);
    high - c.padding_top - (c.padding_bottom - closing) + ROUNDING
}

/// Whether something of the rows above `cut` is there to read when a page
/// break falls there: a row in front of the last one of a merge can be as low
/// as its borders ([`fit_merged_cells`]).
fn shows_above(rows: &[TableRowBox], cut: usize, rule: SplitRule, gap: GapRule) -> bool {
    let shown = |(r, row): (usize, &TableRowBox)| {
        row.cells.iter().any(|c| {
            if c.v_merge == VMergeRole::Continue || !shows(&c.content) {
                return false;
            }
            let end = merge_end(rows, r, c.grid_col);
            if c.v_merge == VMergeRole::None || end <= cut {
                return true;
            }
            let room = room_above(rows, r..end, cut, c);
            if c.turn.is_some() {
                /* Issue #1061 — all of its lines stand above the break. */
                return rule == SplitRule::AnyCell || c.turned_fits(room);
            }
            let content = top_aligned(&c.content);
            shows(&split_merged(&content, c.inner_width(), room, rule, gap).0)
        })
    };
    rows[..cut].iter().enumerate().any(shown)
}

/// Whether nothing of the text of `rows` would be there to read above a break
/// that parts row `k` like this: its cells go on below it, and what they have
/// above it is less than a line.
fn hides_all(rows: &[TableRowBox], k: usize, split: &RowSplit, gap: GapRule) -> bool {
    let has_text = |row: &TableRowBox| {
        let own = |c: &&TableCellBox| c.v_merge != VMergeRole::Continue;
        row.cells.iter().filter(own).any(|c| shows(&c.content))
    };
    if !rows[..=k].iter().any(has_text) {
        return false;
    }
    let mut parted = rows[..k].to_vec();
    parted.push(split.head.clone());
    parted.extend(split.tail.clone().or_else(|| rows.get(k + 1).cloned()));
    !shows_above(&parted, k + 1, SplitRule::AnyCell, gap)
}

/// [`split_row_in_cells`] for row `k` of `rows`, a group that vertical merges
/// tie together: a merged cell that ends in the row counts with the text that
/// reaches into it, one that goes on below asks for nothing. Neither part of
/// the row holds a merged cell's text: [`part_merged_cells`] gives it to
/// them. Under [`SplitRule::EveryCell`] the row could begin the next page
/// instead: something of it stays here and something goes on.
///
/// `<w:cantSplit/>` keeps the row's own text together; it does not bind a
/// merged cell that merely ends in the row.
fn split_tied_row(
    rows: &[TableRowBox],
    k: usize,
    avail: f32,
    rule: SplitRule,
    gap: GapRule,
) -> Option<RowSplit> {
    let row = &rows[k];
    if row.exact_height {
        return None;
    }
    let goes_on = |c: &TableCellBox| {
        let below = rows.get(k + 1);
        below.is_some_and(|next| continues_merge(next, c.grid_col))
    };
    let mut probe = row.clone();
    for c in &mut probe.cells {
        if goes_on(c) {
            c.v_merge = VMergeRole::Continue;
            c.content.clear();
        } else if c.v_merge == VMergeRole::Continue
            && let Some((r, i)) = merge_start(&rows[..k], c.grid_col)
            && rows[r].cells[i].turn.is_none()
        {
            let start = &rows[r].cells[i];
            let above = height_of(&rows[r..k]) + c.padding_top - start.padding_top;
            c.v_merge = VMergeRole::None;
            c.content = raised(&top_aligned(&start.content), above).into_owned();
            c.padding_bottom = start.padding_bottom;
        }
    }
    let mut split = split_row_in_cells(&probe, avail, rule, gap)?;
    if rule == SplitRule::EveryCell {
        split.tail.as_ref()?;
        let stays = |c: &TableCellBox| {
            c.v_merge != VMergeRole::Continue && stacked_height(&c.content) > 0.0
        };
        if !split.head.cells.iter().any(stays) {
            return None;
        }
    }
    if row.cant_split {
        let mut rest = split.tail.as_ref()?.cells.iter().zip(&row.cells);
        let own = |c: &TableCellBox| c.v_merge != VMergeRole::Continue && c.content_of.is_none();
        if rest.any(|(rest, c)| own(c) && !goes_on(c) && !rest.content.is_empty()) {
            return None;
        }
    }
    for (i, c) in row.cells.iter().enumerate() {
        if c.v_merge != VMergeRole::Continue && !goes_on(c) {
            continue;
        }
        let head = &mut split.head.cells[i];
        head.v_merge = c.v_merge;
        head.content.clone_from(&c.content);
        if let Some(tail) = &mut split.tail {
            tail.cells[i].v_merge = VMergeRole::Continue;
            tail.cells[i].content.clear();
        }
    }
    Some(split)
}

/// Issues #91 / #1053 — cut the rows `group` of a table (one row, or those
/// that vertical merges tie together), which do not fit a page with `avail`
/// left: whole rows as long as they fit ([`whole_rows`]), then the next one
/// inside its cells. `rows` is changed in place (a row that goes on is two
/// rows then); the answer is the first row of the next page.
///
/// `None`: not one line of the rows has room. A page whose rows show nothing
/// is none (issue #168), so rows that do count as the first ones. Where the
/// rows `may_move` on together, each cell of the first one that shows here has
/// to keep a line; on a page of their own any cell will do.
pub(crate) fn part_rows(
    rows: &mut Vec<TableRowBox>,
    group: Range<usize>,
    avail: f32,
    gap: GapRule,
    may_move: bool,
) -> Option<usize> {
    let tied = &rows[group.clone()];
    let k = whole_rows(tied, avail);
    let mut cut = group.start + k;
    let mut rule = SplitRule::EveryCell;
    if cut < group.end {
        let used = height_of(&tied[..k]);
        let above = shows_above(tied, k, rule, gap);
        if !above && !may_move {
            rule = SplitRule::AnyCell;
        }
        match split_tied_row(tied, k, avail - used, rule, gap) {
            Some(split) if rule == SplitRule::AnyCell && hides_all(tied, k, &split, gap) => {
                return None;
            }
            Some(split) => {
                rows[cut] = split.head;
                cut += 1;
                if let Some(tail) = split.tail {
                    rows.insert(cut, tail);
                }
            }
            None if above => {}
            None => return None,
        }
    }
    part_merged_cells(rows, cut, rule, gap);
    Some(cut)
}

/// Whether every cell that a break in front of row `cut` parted
/// ([`part_rows`]) began above it, with a line. One whose first line goes with
/// a picture may begin with nothing (issue #1359).
pub(crate) fn begins_above(rows: &[TableRowBox], cut: usize) -> bool {
    let Some(below) = rows.get(cut) else {
        return false;
    };
    let goes_on = |c: &&TableCellBox| {
        c.v_merge == VMergeRole::Restart && c.content_of.is_some() && shows(&c.content)
    };
    below.cells.iter().filter(goes_on).all(|c| {
        let start = merge_start(&rows[..cut], c.grid_col);
        start.is_some_and(|(r, i)| shows(&rows[r].cells[i].content))
            || begins_with_an_object(&c.content, c.inner_width())
    })
}

/// How many of `rows` fit into `avail` one below the other, the last one with
/// the border that closes the page.
pub(crate) fn whole_rows(rows: &[TableRowBox], avail: f32) -> usize {
    let mut used = 0.0_f32;
    let fits = |r: &&TableRowBox| {
        let bottom = used + r.size.height;
        used = bottom;
        bottom + r.closing_room() <= avail
    };
    rows.iter().take_while(fits).count()
}
