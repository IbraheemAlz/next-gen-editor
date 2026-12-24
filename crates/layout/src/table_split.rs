//! Issue #91 — pure row-split helpers for the paginator's table path.
//!
//! The paginator ([`crate::paginate::Paginator`]) decides *where* a table
//! breaks; this module owns the box surgery:
//!
//! - [`row_units`] — the indivisible row groups. A vertical merge
//!   (`Restart` + the `Continue` cells below it) is one unit: breaking
//!   it would leave the merged cell's box hanging past its fragment.
//! - [`split_row_in_cells`] — the continuation of ONE row inside its
//!   cells: every cell's content is cut at the deepest line boundary
//!   within the budget (paragraphs at a line, nested tables move whole —
//!   nested-table splitting is a follow-up), the tail cells re-based so
//!   hit-testing still maps to the model (`content_offset`). Issue #91
//!   reached it only for rows taller than a page ([`SplitRule::AnyCell`]);
//!   issue #155 also cuts a row that merely does not fit the rest of the
//!   page — Word's default "allow row to break across pages" — under the
//!   stricter [`SplitRule::EveryCell`].
//! - [`restub_continuation`] / [`recompute_vmerge_spans`] — when a cut
//!   lands inside a merge group (only on the degraded paths: a group, or
//!   a single row, taller than a page), the fragment that inherits the
//!   group's `Continue` cells gets a stub cell to paint the merged
//!   region's frame, and every `Restart` cell's height is re-derived from
//!   the rows it spans *inside its own fragment*.
//!
//! Every function is a bounded single pass over its input — no loop in
//! here can fail to terminate; progress is the caller's contract (see
//! the `push_table_split` docs).

use std::borrow::Cow;

use crate::boxes::{
    GapRule, LayoutBlock, ParagraphBox, Point, TableCellBox, TableRowBox, stacked_height,
};
use crate::para_border;

/// Whether `row` continues the vertical merge that starts at grid column
/// `col` (a cell spanning over `col` from the left does not start there).
fn continues_merge(row: &TableRowBox, col: u32) -> bool {
    row.cells
        .binary_search_by_key(&col, |c| c.grid_col)
        .is_ok_and(|i| matches!(row.cells[i].v_merge, engine::VMergeRole::Continue))
}

/// The rows below row `r` that continue the merge its cell at grid column
/// `col` starts, as an exclusive end.
fn merge_end(rows: &[TableRowBox], r: usize, col: u32) -> usize {
    let below = rows[r + 1..].iter();
    r + 1 + below.take_while(|row| continues_merge(row, col)).count()
}

/// Exclusive end row of every vertical merge that starts in row `r`
/// (`r + 1` when none does).
fn vmerge_span_end(rows: &[TableRowBox], r: usize) -> usize {
    rows[r]
        .cells
        .iter()
        .filter(|c| matches!(c.v_merge, engine::VMergeRole::Restart))
        .map(|c| merge_end(rows, r, c.grid_col))
        .fold(r + 1, usize::max)
}

/// The table's indivisible row groups as `[start, end)` ranges, in
/// order, covering every row exactly once. A row is its own unit unless
/// a vertical merge ties it to its neighbours; overlapping / chained
/// merges fold into one unit.
pub(crate) fn row_units(rows: &[TableRowBox]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut s = 0usize;
    while s < rows.len() {
        let mut e = s + 1;
        let mut r = s;
        while r < e {
            e = e.max(vmerge_span_end(rows, r));
            r += 1;
        }
        out.push((s, e));
        s = e;
    }
    out
}

/// Deepest bottom edge of a cell's stacked content — where its text ends,
/// the last paragraph's space-after left out ([`stacked_height`] counts
/// it).
fn content_bottom(blocks: &[LayoutBlock]) -> f32 {
    blocks
        .iter()
        .map(|b| b.origin().y + b.size().height)
        .fold(0.0_f32, f32::max)
}

/// Issue #879 — how many lines of `p` stay above the break when all of them
/// have room there and the space after the last one has not: that line goes
/// on together with its space, under widow control the one above it too, and
/// a paragraph that would leave less behind goes whole (`0`).
fn lines_above_without_space(p: &ParagraphBox) -> usize {
    let least = if p.flow.widow_control { 2 } else { 1 };
    let above = p.lines.len().saturating_sub(least);
    if above < least { 0 } else { above }
}

/// Cut one cell's content at the deepest line boundary within `budget`
/// (content-box-relative). Whole blocks whose bottom fits stay in the
/// head at their own origins; the first block that does not is a
/// paragraph cut at a line (its head part may be empty) or a nested
/// table that moves whole. The tail keeps the original gaps between the
/// blocks after the cut. The third value is the input index of the tail's
/// first block (a cut paragraph repeats its own index — both halves are one
/// model paragraph).
///
/// Issue #821 — a cut BETWEEN two blocks shares their gap, as on Word's
/// page (10 pt after, 20 before: 10 above the break and 10 below it): the
/// upper one's space-after stays above and the tail opens with what the
/// lower one asks for beyond it (`gap`). A first block that places nothing
/// takes its whole space-before along; a cut inside a paragraph opens the
/// tail at `y = 0`.
///
/// Issue #879 — so a paragraph ends above the break only where its
/// space-after has room too ([`lines_above_without_space`]). `text_only`
/// waives that: the space is then cut at the page's end, as it is outside a
/// table.
///
/// Issues #648 / #823 — a border box the cut runs through stays open on
/// both sides of it.
fn split_cell_blocks(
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
                let (mut hd, mut tl) =
                    crate::paginate::split_paragraph_at_line(p, budget - origin.y);
                if tl.is_none() && after > 0.0 {
                    (hd, tl) = crate::paginate::split_paragraph_at_line_index(
                        p,
                        lines_above_without_space(p),
                    );
                }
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
                let mut t = t.clone();
                t.origin.y = lead(i);
                Some(LayoutBlock::Table(t))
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
fn top_aligned(blocks: &[LayoutBlock]) -> Cow<'_, [LayoutBlock]> {
    let lead = blocks
        .first()
        .map_or(0.0, |b| b.origin().y - b.flow_spacing().0);
    raised(blocks, lead)
}

/// `blocks` moved up by `lead` (left alone when it is not positive).
fn raised(blocks: &[LayoutBlock], lead: f32) -> Cow<'_, [LayoutBlock]> {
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
///
/// [`SplitRule::AnyCell`] is the last resort, on a page of the row's own. A
/// first paragraph that has no room there for its text AND its spacing would
/// meet the same page again and never land, so its spacing gives way: the
/// space below it is cut at the page's end, and one above it that alone fills
/// the page is left out.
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
    /* Issue #857 — a hidden paragraph's box places nothing. */
    let shows = |blocks: &[LayoutBlock]| blocks.iter().any(|b| !b.is_collapsed());
    for cell in &row.cells {
        if matches!(cell.v_merge, engine::VMergeRole::Continue) {
            head_cells.push(cell.clone());
            tail_cells.push(cell.clone());
            continue;
        }
        let pads = cell.padding_top + cell.padding_bottom;
        let inner = avail - pads - closing;
        let content = top_aligned(&cell.content);
        let (head, tail, tail_first) = if inner > 0.0 {
            let mut cut = split_cell_blocks(&content, inner, gap, false);
            if rule == SplitRule::AnyCell && !shows(&cut.0) {
                cut = split_cell_blocks(&content, inner, gap, true);
                let first = content.iter().find(|b| !b.is_collapsed());
                let lead = first.map_or(0.0, |b| b.origin().y);
                if !shows(&cut.0) && lead > 0.0 {
                    cut = split_cell_blocks(&raised(&content, lead), inner, gap, true);
                }
            }
            cut
        } else {
            (Vec::new(), content.to_vec(), 0)
        };
        if rule == SplitRule::EveryCell && !shows(&head) && shows(&content) {
            return None;
        }
        if shows(&head) {
            progressed = true;
            head_h = head_h.max(stacked_height(&head).min(inner) + pads);
        }
        if !tail.is_empty() {
            any_tail = true;
            tail_h = tail_h.max(stacked_height(&tail) + pads);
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
        r.cells = cells;
        r.size.height = h;
        for c in r.cells.iter_mut() {
            c.size.height = h;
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
            if content_bottom(&cell.content) + cell.padding_top + cell.padding_bottom <= h {
                part.content.clone_from(&cell.content);
            }
        }
        return Some(RowSplit {
            head: closed(build(head_cells, h)),
            tail: None,
        });
    }
    Some(RowSplit {
        head: closed(build(head_cells, head_h)),
        tail: Some(build(tail_cells, tail_h)),
    })
}

/// Issue #91 — the first row of a fragment that opens inside a merge
/// group inherits `Continue` cells whose `Restart` stayed behind. Turn
/// each into an empty `Restart` stub so the merged region still paints
/// its frame (borders / shading) on the new page. The stub carries no
/// content: the model cell is a `Continue`, and nothing may hit-test or
/// type into it. It looks like the cell that starts the merge in the rows
/// `above`: the whole region has that one's fill and lines.
pub(crate) fn restub_continuation(row: &mut TableRowBox, above: &[TableRowBox]) {
    for c in row.cells.iter_mut() {
        if matches!(c.v_merge, engine::VMergeRole::Continue) {
            c.v_merge = engine::VMergeRole::Restart;
            c.content.clear();
            if let Some((r, i)) = merge_start(above, c.grid_col) {
                let start = &above[r].cells[i];
                c.borders.clone_from(&start.borders);
                c.table_lines = start.table_lines;
                c.shading = start.shading;
            }
        }
    }
}

/// Which cell (row, cell index) of the rows `above` starts the vertical
/// merge that goes on below them at `grid_col`.
pub(crate) fn merge_start(above: &[TableRowBox], grid_col: u32) -> Option<(usize, usize)> {
    above.iter().enumerate().rev().find_map(|(r, row)| {
        let i = row.cells.iter().position(|a| a.grid_col == grid_col)?;
        let goes_on = matches!(row.cells[i].v_merge, engine::VMergeRole::Continue);
        (!goes_on).then_some((r, i))
    })
}

/// Derive every `Restart` cell's height from the rows it spans inside this
/// row list, a laid-out table's or a page fragment's: its own row plus the
/// consecutive `Continue` cells below it at the same grid column. The merged
/// cell owns the whole region: its content, its fill and its borders.
pub fn recompute_vmerge_spans(rows: &mut [TableRowBox]) {
    for r in 0..rows.len() {
        for i in 0..rows[r].cells.len() {
            let cell = &rows[r].cells[i];
            if !matches!(cell.v_merge, engine::VMergeRole::Restart) {
                continue;
            }
            let end = merge_end(rows, r, cell.grid_col);
            rows[r].cells[i].size.height = rows[r..end].iter().map(|row| row.size.height).sum();
        }
    }
}

/// Re-stack `rows` from `y = 0`; returns the total height.
pub(crate) fn restack_rows(rows: &mut [TableRowBox]) -> f32 {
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
/// as churn.
pub(crate) fn table_progress_units(rows: &[TableRowBox]) -> u64 {
    let mut lines = 0u64;
    for r in rows {
        for c in &r.cells {
            if matches!(c.v_merge, engine::VMergeRole::Continue) {
                continue;
            }
            crate::boxes::for_each_paragraph_in_blocks(&c.content, &mut |p| {
                lines += p.lines.len() as u64;
            });
        }
    }
    ((rows.len() as u64) << 32) | (lines & 0xffff_ffff)
}

/// Issue #155 — an upper bound on the distinct cuts [`split_row_in_cells`]
/// can make in `row`: one per line of every cell paragraph plus one per
/// block. Each shrink step of the paginator's row-part negotiation
/// removes at least one line (or block) from the tallest head cell, so
/// this bounds that loop by construction.
pub(crate) fn row_cut_points(row: &TableRowBox) -> usize {
    let mut n = 0usize;
    for c in &row.cells {
        if matches!(c.v_merge, engine::VMergeRole::Continue) {
            continue;
        }
        n += c.content.len();
        crate::boxes::for_each_paragraph_in_blocks(&c.content, &mut |p| {
            n += p.lines.len();
        });
    }
    n
}
