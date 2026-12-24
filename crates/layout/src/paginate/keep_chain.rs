//! Issue #87 — "Keep with next": what goes on to the next column or page with
//! a block that has no room, because it asks to stand on the same page.
//!
//! The chain is the trailing run of the current column: paragraphs that say so
//! and, issue #1310, tables whose last row does ("Source: ..." below a table).
//! Of a table only the rows at its end go along that keep with the next one, as
//! in front of any other page break (issue #156), under copies of its heading
//! rows; one whose rows all keep is a link of the chain like a paragraph.

use super::*;
use crate::boxes::TableCellBox;
use crate::table_merge::begins_above;
use crate::table_split::shows;

/// What goes on together at the end of the current column.
pub(super) struct KeepChain {
    /// The first block of the page that goes along, or part of it (`len`: there
    /// is none).
    pub(super) start: usize,
    /// It is a table, and its rows from this one on go.
    rows: Option<usize>,
    /// Something above stays in the column, so what moves lands higher up on a
    /// fresher one than it leaves. Without that the chain (or the block that
    /// has no room, when there is no chain) opens the column already, and a
    /// move could only repeat.
    pub(super) productive: bool,
}

/// How much of `block` a page has to take at least.
pub(super) fn least_above_break(block: &LayoutBlock) -> f32 {
    match block {
        LayoutBlock::Paragraph(p) => p.least_above_break(),
        LayoutBlock::Table(t) => {
            let first = table_cut::heading_rows(&t.rows) + 1;
            t.rows.iter().take(first).map(|r| r.size.height).sum()
        }
    }
}

/// Whether there is something to read in `rows`.
fn reads(rows: &[TableRowBox]) -> bool {
    let own = |c: &&TableCellBox| c.v_merge != engine::VMergeRole::Continue;
    let mut cells = rows.iter().flat_map(|r| &r.cells).filter(own);
    cells.any(|c| shows(&c.content))
}

impl Paginator<'_> {
    /// The chain in front of a block that comes at the cursor and of which a
    /// page takes `least` at least ([`least_above_break`]).
    ///
    /// Issue #1003 — a section that starts in the middle of the page: from
    /// its first column the chain goes on into the section in front, up the
    /// column it ended in. Then everything above it counts as what stays (it
    /// moves to a page of its own); without crossing over, moving on is
    /// productive too as long as the section's columns
    /// [open lower](Self::opens_lower) here than on the next page.
    pub(super) fn keep_chain(&self, least: f32) -> KeepChain {
        /* A bordered table stands half its left line inside the column
        (#875), a centred one further: its column is the one it was placed
        from. */
        let x_of = |b: &LayoutBlock| b.origin().x - b.placement_dx();
        let mut col_x = self.current_column_origin_x();
        let mut start = self.cur_blocks.len();
        let mut rows = None;
        let mut above_in_column = false;
        while let Some(block) = start.checked_sub(1).map(|i| &self.cur_blocks[i]) {
            if start == self.cur_section_start_idx && self.cur_column_index == 0 {
                col_x = x_of(block);
            }
            above_in_column = (x_of(block) - col_x).abs() < 0.001;
            let from = match block {
                _ if !above_in_column => None,
                LayoutBlock::Paragraph(p) => p.keep_next.then_some(0),
                LayoutBlock::Table(t) => self.kept_rows(t, least),
            };
            let Some(from) = from else {
                break;
            };
            start -= 1;
            if from > 0 {
                rows = Some(from);
                break;
            }
        }
        let productive = if start < self.cur_section_start_idx {
            start > 0
        } else {
            (start > 0 && above_in_column) || self.opens_lower()
        };
        KeepChain {
            start,
            rows,
            productive: productive || rows.is_some(),
        }
    }

    /// Issue #1310 — the first of the rows at the end of `t`, a table of this
    /// page, that go on with the block below it; `0` when none of its own stays.
    /// `None`: the last row asks for nothing, or no page holds the rows with
    /// what stands between them and that block and the `least` part of it (the
    /// release rule of issue #156: no page is left short for nothing).
    fn kept_rows(&self, t: &TableBox, least: f32) -> Option<usize> {
        let headings = table_cut::heading_rows(&t.rows);
        let mut from = t.rows.len();
        for &(s, e) in row_units(&t.rows).iter().rev() {
            let rows = &t.rows[s..e];
            let kept = rows.iter().rev().take_while(|r| r.keep_next).count();
            if kept == 0 || e <= headings {
                break;
            }
            /* A break goes between rows that a merged cell ties together too
            (issue #168). */
            let inside = rows.len() - kept;
            if inside > 0 && self.parts_at(rows, inside) {
                from = s + inside;
                break;
            }
            from = s;
        }
        if from == t.rows.len() {
            return None;
        }
        /* What would stay has to be more than heading rows, and more than the
        end of a merged cell without text. */
        let stays = t.rows[..from].get(headings..).is_some_and(reads);
        let from = if stays { from } else { 0 };
        let copies = &t.rows[..if from == 0 { 0 } else { headings }];
        let rows = copies.iter().chain(&t.rows[from..]);
        let high = rows.fold(0.0, |h, r| h + r.size.height);
        let below = self.cur_y - (t.origin.y + t.size.height);
        (high + below.max(0.0) + least <= self.geometry.content_height()).then_some(from)
    }

    /// Whether a break in front of row `cut` of the `group`, which merged cells
    /// tie together, leaves a line above it of each cell that goes on, and
    /// something to read below it.
    fn parts_at(&self, group: &[TableRowBox], cut: usize) -> bool {
        let mut rows = group.to_vec();
        part_merged_cells(&mut rows, cut, SplitRule::EveryCell, self.gap_rule);
        begins_above(&rows, cut) && reads(&rows[cut..])
    }

    /// Take `chain` off the page, in flow order. Empty when the constraint is
    /// released: there is no chain, it already opens the column (there is no
    /// earlier page it could move back from — the constraint is unsatisfiable,
    /// Word drops it too), or the watchdog is at stage (a) or beyond. Releasing
    /// records `KeepChainDropped`.
    pub(super) fn detach_keep_chain(&mut self, chain: KeepChain) -> Vec<LayoutBlock> {
        let KeepChain {
            start,
            rows,
            productive,
        } = chain;
        if start == self.cur_blocks.len() {
            return Vec::new();
        }
        if !productive || self.watchdog.stage() >= DegradeStage::DropOptional {
            let page = self.cur_page_index();
            self.watchdog.note(DegradeReason::KeepChainDropped, page);
            /* Release the flag on the chain so a later block cannot
            re-trigger the same unsatisfiable move. */
            let mut from = rows.unwrap_or(0);
            for b in self.cur_blocks[start..].iter_mut() {
                match b {
                    LayoutBlock::Paragraph(p) => p.keep_next = false,
                    LayoutBlock::Table(t) => {
                        for row in &mut t.rows[from..] {
                            row.keep_next = false;
                        }
                    }
                }
                from = 0;
            }
            return Vec::new();
        }
        let mut chain: Vec<LayoutBlock> = self.cur_blocks.drain(start..).collect();
        if let Some(from) = rows
            && let Some(LayoutBlock::Table(table)) = chain.first_mut()
        {
            let goes = table.rows.len() - from;
            let above = self.part_table(table, from);
            self.cur_blocks.push(LayoutBlock::Table(above));
            /* Issue #1056 — a table cut between columns, kept whole for whoever
            fills them again, ends there too. */
            let last = self.cur_cuts.last_mut().filter(|cut| cut.end == start + 1);
            if let Some(cut) = last
                && let Some(LayoutBlock::Table(mut whole)) = cut.whole.take()
            {
                let stays = whole.rows.len().saturating_sub(goes);
                whole = self.part_table(&mut whole, stays);
                if let Some(cut) = self.cur_cuts.last_mut() {
                    cut.whole = Some(LayoutBlock::Table(whole));
                }
            }
        }
        let stay = self.cur_blocks.len();
        self.cur_cuts.retain(|cut| cut.end <= stay);
        /* Issue #648 — the box the chain continued ends above it now. */
        if let Some(anchor) = self.cur_blocks.last_mut() {
            para_border::close_below(anchor);
        }
        let anchors: Vec<NoteAnchor> = chain
            .iter()
            .flat_map(collect_note_anchors)
            .map(|(a, _)| a)
            .collect();
        self.uncommit_notes(&anchors);
        chain
    }

    /// Cut `table` in front of row `from`: what stays above is the answer, and
    /// `table` is what goes on under its heading rows.
    fn part_table(&self, table: &mut TableBox, from: usize) -> TableBox {
        let mut whole = std::mem::take(table);
        let headings = table_cut::heading_rows(&whole.rows);
        let repeat = whole.rows[..headings].to_vec();
        part_merged_cells(&mut whole.rows, from, SplitRule::EveryCell, self.gap_rule);
        let (above, below) = table_cut::page_parts(whole, from, repeat, true, self.scale);
        *table = below.unwrap_or_default();
        above
    }
}
