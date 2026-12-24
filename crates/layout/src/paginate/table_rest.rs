//! Issue #796 — the rows of a table no page has come to yet.
//!
//! A page takes a few rows of a long table and hands the rest on. What it
//! asks of the rows (which of them vertical merges tie together, whether the
//! table gets shorter from page to page, where each one stands) it asks of
//! those it can reach: the table in the flow holds more rows than a page has
//! room for, the others wait here. So a table of N rows costs N, however many
//! pages it covers.

use super::*;

/// A shorter table stays whole.
const LONG: usize = 64;

/// The rows behind those in the flow, the next one at the end.
#[derive(Default, Clone)]
pub(super) struct TableRest {
    rows: Vec<TableRowBox>,
    /// The lines of their cells ([`table_progress_units`]).
    lines: u64,
}

impl TableRest {
    /// What they add to the progress measure of the rows in the flow.
    pub(super) fn units(&self) -> u64 {
        ((self.rows.len() as u64) << 32) + self.lines
    }

    fn next(&mut self) -> Option<TableRowBox> {
        let row = self.rows.pop()?;
        self.lines -= row.cells.facts().lines;
        Some(row)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

#[cfg(not(test))]
fn stays_whole() -> bool {
    false
}

#[cfg(test)]
fn stays_whole() -> bool {
    WHOLE_TABLES.with(std::cell::Cell::get)
}

#[cfg(test)]
thread_local! {
    /// Test-only: every table is in the flow with all of its rows.
    pub(super) static WHOLE_TABLES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl Paginator<'_> {
    /// A long table comes into the flow: the rows behind the first page wait.
    /// The answer is what waited before, for [`Self::table_done`].
    pub(super) fn table_comes(&mut self, block: &mut LayoutBlock) -> TableRest {
        let before = std::mem::take(&mut self.rest);
        /* Columns that are filled again need their blocks whole. */
        let filled_again = self.keeps_cut_blocks && self.columns.is_multi();
        if let LayoutBlock::Table(t) = block
            && t.rows.len() > LONG
            && !filled_again
            && !stays_whole()
        {
            let mut rows = std::mem::take(&mut t.rows);
            rows.reverse();
            let lines = rows.iter().map(|r| r.cells.facts().lines).sum();
            self.rest = TableRest { rows, lines };
            self.next_rows(t);
        }
        before
    }

    pub(super) fn table_done(&mut self, before: TableRest) {
        debug_assert!(self.rest.is_empty(), "rows that no page got");
        self.rest = before;
    }

    /// Give the table in the flow the rows its next page may ask about: more
    /// than fit any page of the section, and behind them one more group of
    /// rows that merges tie together. So whatever the page takes, something
    /// goes on, and the last group is whole. Rows that keep with the next one
    /// (issue #156) come up to the one that does not, or a page of them.
    pub(super) fn next_rows(&mut self, t: &mut TableBox) {
        if self.rest.is_empty() {
            return;
        }
        let page = self.geometry.content_height() + 1.0;
        let mut height: f32 = t.rows.iter().map(|r| r.size.height).sum();
        let mut behind = false;
        let mut keeps = t.rows.last().is_some_and(|r| r.keep_next);
        while let Some(next) = self.rest.rows.last() {
            if !next.cells.facts().continues_merge {
                if behind {
                    break;
                }
                behind = height > page && (!keeps || height > 2.0 * page);
            }
            let Some(row) = self.rest.next() else {
                break;
            };
            height += row.size.height;
            keeps = row.keep_next;
            t.rows.push(row);
        }
        t.size.height = restack_rows(&mut t.rows);
    }

    /// The table with every row that waits: it is placed as it is.
    pub(super) fn with_rest(&mut self, mut block: LayoutBlock) -> LayoutBlock {
        if let LayoutBlock::Table(t) = &mut block
            && !self.rest.is_empty()
        {
            let mut rest = std::mem::take(&mut self.rest).rows;
            rest.reverse();
            t.rows.append(&mut rest);
            t.size.height = restack_rows(&mut t.rows);
        }
        block
    }
}
