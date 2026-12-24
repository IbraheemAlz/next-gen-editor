//! Issue #91 — pure row-split helpers for the paginator's table path.
//!
//! The paginator ([`crate::paginate::Paginator`]) decides *where* a table
//! breaks; this module owns the box surgery:
//!
//! - [`split_row_in_cells`] — the continuation of ONE row inside its
//!   cells: every cell's content is cut at the deepest line boundary
//!   within the budget (paragraphs at a line, nested tables like one of the
//!   body, issue #159), the tail cells re-based so
//!   hit-testing still maps to the model (`content_offset`). Issue #91
//!   reached it only for rows taller than a page ([`SplitRule::AnyCell`]);
//!   issue #155 also cuts a row that merely does not fit the rest of the
//!   page — Word's default "allow row to break across pages" — under the
//!   stricter [`SplitRule::EveryCell`].
//! - [`crate::table_merge`] owns the rows that vertical merges tie together
//!   and what a cut makes of a merged cell.
//!
//! Every function is a bounded single pass over its input — no loop in
//! here can fail to terminate; progress is the caller's contract (see
//! the `push_table_split` docs).

use std::borrow::Cow;

use crate::boxes::{
    GapRule, LayoutBlock, ParagraphBox, Point, Size, TableBox, TableCellBox, TableRowBox,
};
use crate::para_border;
use crate::story_wrap::{cell_content_height, cuts_an_object};
use crate::table_border::close_last_row;
use crate::table_merge::{part_rows, recompute_vmerge_spans, whole_rows};

/// Whether `blocks` place anything: a hidden paragraph's box does not (issue
/// #857).
pub(crate) fn shows(blocks: &[LayoutBlock]) -> bool {
    blocks.iter().any(|b| !b.is_collapsed())
}

/// Deepest bottom edge of a cell's stacked content — where its text ends,
/// the last paragraph's space-after left out ([`crate::stacked_height`] counts
/// it).
fn content_bottom(blocks: &[LayoutBlock]) -> f32 {
    blocks
        .iter()
        .map(|b| b.origin().y + b.size().height)
        .fold(0.0_f32, f32::max)
}

/// How many lines of `p` stay above a break that leaves `room` for it and the
/// space `after` it.
///
/// Issue #172 — as many as widow and orphan control lets stay there, as in the
/// text beside the table. Issue #879 — where all of them have room and the
/// space after the last one has not, that line goes on together with its
/// space, and counts like one that had none.
fn lines_that_stay(p: &ParagraphBox, room: f32, after: f32) -> usize {
    let n = p.lines.len();
    let fit = crate::paginate::lines_within(p, room);
    if fit == n && after <= 0.0 {
        return n;
    }
    p.lines_above(fit.min(n.saturating_sub(1)))
}

/// Cut one cell's content at the deepest line boundary within `budget`
/// (content-box-relative). Whole blocks whose bottom fits stay in the
/// head at their own origins; the first block that does not is cut: a
/// paragraph at a line, a nested table where [`split_nested`] says (nothing
/// of either may have room). The tail keeps the original gaps between the
/// blocks after the cut. The third value is the input index of the tail's
/// first block (a cut block repeats its own index — both halves are one
/// block of the model).
///
/// Issue #821 — a cut BETWEEN two blocks shares their gap, as on Word's
/// page (10 pt after, 20 before: 10 above the break and 10 below it): the
/// upper one's space-after stays above and the tail opens with what the
/// lower one asks for beyond it (`gap`). A first block that places nothing
/// takes its whole space-before along; a cut inside a paragraph opens the
/// tail at `y = 0`.
///
/// Issues #172 / #879 — a paragraph parts where its widow control lets it, and
/// ends above the break only where its space-after has room too
/// ([`lines_that_stay`]). `text_only` waives both: any line stays that has room,
/// and the space is cut at the page's end, as it is outside a table.
///
/// Issues #648 / #823 — a border box the cut runs through stays open on
/// both sides of it.
pub(crate) fn split_cell_blocks(
    blocks: &[LayoutBlock],
    budget: f32,
    gap: GapRule,
    text_only: bool,
) -> (Vec<LayoutBlock>, Vec<LayoutBlock>, usize) {
    /* Where block `j` stands when it opens the tail whole. Issue #857 — the
    block above it is the last one that shows. */
    let lead = |j: usize| match blocks[..j].iter().rev().find(|b| !b.is_collapsed()) {
        Some(above) => gap.added_before(above.flow_spacing().1, blocks[j].flow_spacing().0),
        None => blocks[j].origin().y,
    };
    let mut head: Vec<LayoutBlock> = Vec::new();
    let mut tail: Vec<LayoutBlock> = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        let origin = b.origin();
        let h = b.size().height;
        let after = if text_only { 0.0 } else { b.flow_spacing().1 };
        /* Issue #857 — a hidden paragraph takes no room: it never opens
        the tail. */
        if b.is_collapsed() || origin.y + h + after <= budget {
            head.push(b.clone());
            continue;
        }
        let mut tail_first = i;
        /* The cut block: what of it lands in the tail. */
        let cut_tail = match b {
            LayoutBlock::Paragraph(p) => {
                let room = budget - origin.y;
                let (hd, tl) = if text_only {
                    crate::paginate::split_paragraph_at_line(p, room)
                } else {
                    let stay = lines_that_stay(p, room, after);
                    crate::paginate::split_paragraph_at_line_index(p, stay)
                };
                let y = if hd.is_some() { 0.0 } else { lead(i) };
                head.extend(hd.map(LayoutBlock::Paragraph));
                /* No tail: every line fit (the box only overran by trailing
                spacing) and the paragraph went whole. */
                if tl.is_none() {
                    tail_first = i + 1;
                }
                tl.map(|mut tl| {
                    tl.origin = Point { x: origin.x, y };
                    LayoutBlock::Paragraph(tl)
                })
            }
            LayoutBlock::Table(t) => {
                let parts = split_nested(t, budget - origin.y, gap, !text_only);
                let (above, below) = match parts {
                    Some((above, below)) => (Some(above), below),
                    None => (None, Some(t.clone())),
                };
                let y = if above.is_some() { 0.0 } else { lead(i) };
                head.extend(above.map(LayoutBlock::Table));
                if below.is_none() {
                    tail_first = i + 1;
                }
                below.map(|mut t| {
                    t.origin.y = y;
                    LayoutBlock::Table(t)
                })
            }
        };
        let mut y = 0.0;
        if let Some(mut c) = cut_tail {
            para_border::cut_apart(LayoutBlock::last_shown(&mut head), &mut c);
            y = c.origin().y + c.size().height;
            tail.push(c);
        }
        let mut prev_bottom = origin.y + h;
        for (j, rest) in blocks.iter().enumerate().skip(i + 1) {
            let mut c = rest.clone();
            if tail.is_empty() && c.is_collapsed() {
                tail_first += 1;
                head.push(c);
                continue;
            }
            let o = c.origin();
            if tail.is_empty() {
                /* The cut fell between two blocks, maybe two members of one
                border box. */
                para_border::cut_apart(LayoutBlock::last_shown(&mut head), &mut c);
                y = lead(j);
            } else {
                y += (o.y - prev_bottom).max(0.0);
            }
            prev_bottom = o.y + rest.size().height;
            c.set_origin(Point { x: o.x, y });
            y += c.size().height;
            tail.push(c);
        }
        return (head, tail, tail_first);
    }
    (head, tail, blocks.len())
}

/// Issue #159 — cut a nested table where `avail` ends, like one of the body
/// ([`part_rows`]), but without copies of its heading rows: Word repeats them
/// in no nested table. The part below is `None` when only the height of a row
/// had no room. `None`: not one line has.
///
/// On a page of the outer row's own (it cannot `may_move` on) a row that must
/// not be split is split rather than clipped with all that stands below it.
fn split_nested(
    t: &TableBox,
    avail: f32,
    gap: GapRule,
    may_move: bool,
) -> Option<(TableBox, Option<TableBox>)> {
    let mut above = t.rows.clone();
    if !may_move && let Some(row) = above.get_mut(whole_rows(&t.rows, avail)) {
        row.cant_split = false;
    }
    let all = 0..above.len();
    let cut = part_rows(&mut above, all, avail, gap, may_move)?;
    let goes_on = cut < above.len();
    let (above, below) = table_parts(t, above, cut);
    Some((above, goes_on.then_some(below)))
}

/// The two parts of `t`, whose `rows` a page break parts in front of row `n`:
/// the table's own lines close the one and open the other.
pub(crate) fn table_parts(
    t: &TableBox,
    mut rows: Vec<TableRowBox>,
    n: usize,
) -> (TableBox, TableBox) {
    let mut below = rows.split_off(n);
    if let Some(first) = below.first_mut() {
        first.open(&t.outer_borders);
    }
    let part = |mut rows: Vec<TableRowBox>| {
        recompute_vmerge_spans(&mut rows);
        close_last_row(&mut rows, &t.outer_borders);
        TableBox {
            origin: t.origin,
            size: Size {
                width: t.size.width,
                height: restack_rows(&mut rows),
            },
            columns: t.columns.clone(),
            rows,
            outer_borders: t.outer_borders.clone(),
            placement_dx: t.placement_dx,
        }
    };
    (part(rows), part(below))
}

/// The outcome of cutting one oversize row inside its cells.
pub(crate) struct RowSplit {
    /// As tall as its tallest cell: down to the space after the last
    /// paragraph that ends above the break (issue #821), never past the room
    /// the page has, and the bottom border that closes it (issue #875).
    pub head: TableRowBox,
    /// `None` when every cell's content fit and only the row's minimum
    /// height overran (the remainder of a `<w:trHeight>` floor is empty
    /// space and is dropped rather than carried as a blank row).
    pub tail: Option<TableRowBox>,
}

/// Which cells must place something for a row cut to be acceptable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SplitRule {
    /// Issue #91 — the row is taller than the room a fresh page offers:
    /// it can never land whole, so ANY cell placing a line is progress.
    AnyCell,
    /// Issue #155 — the row only fails to fit the rest of the page (Word's
    /// default "allow row to break across pages"). The cut is taken only
    /// when EVERY cell that has content keeps at least its first line (or
    /// first block) on this page; otherwise the row moves whole, since a
    /// fresh page may host it better. A cell with no content, and a
    /// vertical-merge `Continue` cell, place nothing and veto nothing.
    EveryCell,
}

/// Issue #155 — a cell's content with its leading `vAlign` offset
/// removed (the layout pass shifts centred / bottom-aligned content down
/// by the slack; content otherwise starts at its first paragraph's
/// space-before, issue #623). The parts of a
/// split row are top-aligned — per-part vertical alignment is issue
/// #158 — so the cut measures the content from the cell's top instead of
/// losing a short centred cell to the tail.
pub(crate) fn top_aligned(blocks: &[LayoutBlock]) -> Cow<'_, [LayoutBlock]> {
    let lead = blocks
        .first()
        .map_or(0.0, |b| b.origin().y - b.flow_spacing().0);
    raised(blocks, lead)
}

/// `blocks` moved up by `lead` (left alone when it is not positive).
pub(crate) fn raised(blocks: &[LayoutBlock], lead: f32) -> Cow<'_, [LayoutBlock]> {
    if lead <= 0.0 {
        return Cow::Borrowed(blocks);
    }
    Cow::Owned(
        blocks
            .iter()
            .map(|b| {
                let mut b = b.clone();
                let o = b.origin();
                b.set_origin(Point {
                    x: o.x,
                    y: o.y - lead,
                });
                b
            })
            .collect(),
    )
}

/// [`split_cell_blocks`] for the whole content of a cell.
///
/// [`SplitRule::AnyCell`] is the last resort, on a page of the row's own. A
/// first paragraph that has no room there for its text AND its spacing would
/// meet the same page again and never land, so its spacing gives way: the
/// space below it is cut at the page's end, and one above it that alone fills
/// the page is left out.
pub(crate) fn split_content(
    content: &[LayoutBlock],
    room: f32,
    rule: SplitRule,
    gap: GapRule,
) -> (Vec<LayoutBlock>, Vec<LayoutBlock>, usize) {
    let cut = split_cell_blocks(content, room, gap, false);
    if rule == SplitRule::EveryCell || shows(&cut.0) {
        return cut;
    }
    let cut = split_cell_blocks(content, room, gap, true);
    let first = content.iter().find(|b| !b.is_collapsed());
    let lead = first.map_or(0.0, |b| b.origin().y);
    if shows(&cut.0) || lead <= 0.0 {
        return cut;
    }
    split_cell_blocks(&raised(content, lead), room, gap, true)
}

/// Issue #91 / #155 — continue a row inside its cells. Each
/// non-`Continue` cell's content is cut at the deepest line boundary that
/// fits `avail` minus the cell's vertical padding; either row is as tall as
/// its tallest cell, the last paragraph's space-after included (issues
/// #623 / #821). `gap` says how two paragraphs' spacing combines. The head
/// is closed by the row's bottom border (issue #875); the tail keeps the
/// room of its top border.
/// Returns `None` when `rule` is not met — no cell ([`SplitRule::AnyCell`])
/// or not every cell with content ([`SplitRule::EveryCell`]) placed
/// anything — the caller then moves the row whole or falls back to
/// atomic placement (`OversizeLine`). Both parts are top-aligned (a
/// `vAlign` offset does not survive the cut — issue #158).
pub(crate) fn split_row_in_cells(
    row: &TableRowBox,
    avail: f32,
    rule: SplitRule,
    gap: GapRule,
) -> Option<RowSplit> {
    /* Issue #875 — the head closes the table part: its bottom border needs
    its room there. */
    let closing = row.closing_room();
    let mut head_cells: Vec<TableCellBox> = Vec::with_capacity(row.cells.len());
    let mut tail_cells: Vec<TableCellBox> = Vec::with_capacity(row.cells.len());
    let mut progressed = false;
    let mut any_tail = false;
    let mut head_h = 0.0_f32;
    let mut tail_h = 0.0_f32;
    for cell in &row.cells {
        if matches!(cell.v_merge, engine::VMergeRole::Continue) {
            head_cells.push(cell.clone());
            tail_cells.push(cell.clone());
            continue;
        }
        let pads = cell.padding_top + cell.padding_bottom;
        let inner = avail - pads - closing;
        if cell.turn.is_some() && shows(&cell.content) {
            /* Issue #1061 — turned lines are not cut: they stand above the
            break, or the row goes on whole. */
            if rule == SplitRule::EveryCell && !cell.turned_fits(inner) {
                return None;
            }
            let mut above = cell.clone();
            above.shorten(inner);
            progressed = true;
            head_h = head_h.max(above.longest_reach().min(inner) + pads);
            let mut below = cell.clone();
            below.content.clear();
            below.turn = None;
            below.content_offset = cell.content_offset + cell.content.len() as u32;
            head_cells.push(above);
            tail_cells.push(below);
            continue;
        }
        let content = top_aligned(&cell.content);
        let width = cell.inner_width();
        /* Issue #138 — a row that has another page to go to is not cut
        through a picture beside its text. */
        if rule == SplitRule::EveryCell && cuts_an_object(&content, width, inner) {
            return None;
        }
        let (head, tail, tail_first) = if inner > 0.0 {
            split_content(&content, inner, rule, gap)
        } else {
            (Vec::new(), content.to_vec(), 0)
        };
        if rule == SplitRule::EveryCell && !shows(&head) && shows(&content) {
            return None;
        }
        if shows(&head) {
            progressed = true;
            head_h = head_h.max(cell_content_height(&head, width).min(inner) + pads);
        }
        if !tail.is_empty() {
            any_tail = true;
            tail_h = tail_h.max(cell_content_height(&tail, width) + pads);
        }
        let mut hc = cell.clone();
        hc.content = head;
        head_cells.push(hc);
        let mut tc = cell.clone();
        tc.content = tail;
        tc.content_offset = cell.content_offset + tail_first as u32;
        tail_cells.push(tc);
    }
    if !progressed && any_tail {
        return None;
    }
    let build = |cells: Vec<TableCellBox>, h: f32| {
        let mut r = row.clone();
        r.cells = cells.into();
        r.size.height = h;
        for c in r.cells.iter_mut() {
            c.size.height = h;
            c.shorten(h - c.padding_top - c.padding_bottom);
        }
        r
    };
    let closed = |mut head: TableRowBox| {
        head.close();
        head
    };
    if !any_tail {
        /* Only the height floor overran (or a space-before given up above):
        the head row fills the budget and nothing continues. A cell's
        content stays where its `vAlign` put it as long as that is inside
        the shorter row. */
        let h = (avail - closing).min(row.size.height).max(head_h);
        for (part, cell) in head_cells.iter_mut().zip(&row.cells) {
            let bottom = content_bottom(&cell.content);
            if cell.turn.is_none() && bottom + cell.padding_top + cell.padding_bottom <= h {
                part.content.clone_from(&cell.content);
            }
        }
        return Some(RowSplit {
            head: closed(build(head_cells, h)),
            tail: None,
        });
    }
    /* Issue #1357 — together the parts are as high as the row is at least; the
    room around each of them comes on top of that. */
    let mut left = 0.0;
    if row.at_least > 0.0 {
        let around = row.closing() + row.beside;
        left = (row.at_least - (head_h - around)).max(0.0);
        tail_h = tail_h.max(left + around);
    }
    let mut tail = build(tail_cells, tail_h);
    tail.at_least = left;
    Some(RowSplit {
        head: closed(build(head_cells, head_h)),
        tail: Some(tail),
    })
}

/// Re-stack `rows` from `y = 0`; returns the total height.
pub fn restack_rows(rows: &mut [TableRowBox]) -> f32 {
    let mut y = 0.0_f32;
    for r in rows.iter_mut() {
        r.origin.y = y;
        y += r.size.height;
    }
    y
}

/// Watchdog progress measure for a table: rows, plus the lines of every
/// cell paragraph. A row continued inside its cells keeps its row count
/// but strictly loses lines, so a legitimate multi-page row never reads
/// as churn. The copies of the heading rows are nothing left to place.
pub(crate) fn table_progress_units(rows: &[TableRowBox]) -> u64 {
    let own = rows.iter().filter(|r| !r.repeated);
    let (count, lines) = own.fold((0_u64, 0_u64), |(n, lines), r| {
        (n + 1, lines + r.cells.facts().lines)
    });
    (count << 32) | (lines & 0xffff_ffff)
}

/// Issues #155 / #160 — the heights, up to `limit`, at which `rows` can be cut:
/// a line or a block of some cell ends there. Ascending, from the top of the
/// first row.
pub(crate) fn cut_depths(rows: &[TableRowBox], limit: f32) -> Vec<f32> {
    let mut depths = Vec::new();
    let mut top = 0.0_f32;
    for row in rows {
        if top > limit {
            break;
        }
        let shown = row
            .cells
            .iter()
            .filter(|c| !matches!(c.v_merge, engine::VMergeRole::Continue));
        for cell in shown {
            let around = top + cell.padding_top + cell.padding_bottom + row.closing_room();
            if cell.turn.is_some() {
                /* Issue #1061 — turned lines all begin at its top. */
                depths.push(around + cell.longest_reach());
                continue;
            }
            for block in top_aligned(&cell.content).iter() {
                let from = around + block.origin().y;
                if from > limit {
                    break;
                }
                match block {
                    LayoutBlock::Paragraph(p) => {
                        depths.extend(p.lines.iter().map(|l| from + l.origin.y + l.height));
                    }
                    LayoutBlock::Table(t) => {
                        let inner = cut_depths(&t.rows, limit - from);
                        depths.extend(inner.into_iter().map(|d| from + d));
                    }
                }
                let (_, after) = block.flow_spacing();
                depths.push(from + block.size().height);
                depths.push(from + block.size().height + after);
            }
        }
        top += row.size.height;
        depths.push(top + row.closing_room());
    }
    depths.retain(|d| *d <= limit);
    engine::sort::by(&mut depths, f32::total_cmp);
    depths.dedup_by(|b, a| *b - *a < CUT_SLACK);
    /* Heights add up in another order in the row than here. */
    for d in &mut depths {
        *d = (*d + CUT_SLACK).min(limit);
    }
    depths
}

/// Two cuts closer than this (layout units) are one.
const CUT_SLACK: f32 = 0.01;

/// Issue #160 — what a cut at some height makes of the notes above it.
pub(crate) enum CutNotes<T> {
    /// Some cell has room for nothing.
    TooHigh,
    /// The notes have their room, whole.
    Whole(T),
    /// They have, but the last one goes on on the next page.
    LastGoesOn(T),
    /// They have not.
    TooDeep,
}

/// Issue #160 — the cut to take of those at `depths` (ascending): as deep as
/// the notes above it fit whole, like the lines of a paragraph; and one deeper
/// when that brings a note (`brings`) which begins under it. In that order the
/// answers of `at` are ascending: too high, whole, one goes on, too deep.
pub(crate) fn cut_with_notes<T>(
    depths: &[f32],
    at: impl Fn(f32) -> CutNotes<T>,
    brings: impl Fn(&T, &T) -> bool,
) -> Option<T> {
    let (mut from, mut to) = (0, depths.len());
    let (mut whole, mut next) = (None, None);
    while from < to {
        let mid = from + (to - from) / 2;
        match at(depths[mid]) {
            CutNotes::TooHigh => from = mid + 1,
            CutNotes::Whole(cut) => {
                whole = Some(cut);
                from = mid + 1;
            }
            CutNotes::LastGoesOn(cut) => {
                next = Some(cut);
                to = mid;
            }
            CutNotes::TooDeep => to = mid,
        }
    }
    match (whole, next) {
        (Some(whole), Some(next)) if brings(&next, &whole) => Some(next),
        (Some(whole), _) => Some(whole),
        (None, next) => next,
    }
}
