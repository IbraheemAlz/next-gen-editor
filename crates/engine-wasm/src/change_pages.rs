//! Issue #1206 — on which page a tracked change begins: what its card in the
//! review pane says of the place.

use super::*;
use crate::comment_marks::PageLines;
use crate::review_view::shown_place;
use engine::{ReviewLens, StoryRef};

/// Whether `line` is in row `row` of the table at `table`.
fn in_row(line: &LineGeom, table: &[BridgePathStep], row: u32) -> bool {
    let mut steps = line.path.steps.iter();
    table.iter().all(|s| steps.next() == Some(s))
        && matches!(steps.next(), Some(BridgePathStep::Cell { row: r, .. }) if *r == row)
}

impl Engine {
    /// Give the changes of the body the page they begin on, counted like the
    /// pages of the status bar. One behind the pages laid out so far gets
    /// none: a list lays out nothing.
    pub(super) fn say_pages(&mut self, changes: &mut [RevisionOut]) {
        self.in_view(|e| {
            let target = e.band_target();
            if e.ensure_layout_snapshot(e.scale(), false, target).is_err() {
                return;
            }
            let order = e.layout_snapshot.borrow().as_ref().map(|s| s.order(0.0));
            let Some(order) = order else { return };
            let lens = e.lens();
            /* The changes of a page come one after another. */
            let mut near = None;
            for change in changes.iter_mut().filter(|c| c.story.is_none()) {
                let page = e.page_of(change, lens.as_deref(), &order, &mut near);
                change.page = page.map(|p| p as u32 + 1);
            }
        });
    }

    /// The page `change` begins on, where the view (`lens`) shows it.
    fn page_of(
        &self,
        change: &RevisionOut,
        lens: Option<&ReviewLens>,
        order: &page_facts::PageOrder,
        near: &mut PageLines,
    ) -> Option<usize> {
        let mut at = BridgeLogicalPos {
            path: change.path.clone(),
            offset: change.start,
        };
        let mut row = change.row;
        if let Some(lens) = lens {
            let body = StoryRef::default();
            match row {
                Some(r) => {
                    let table = bridge_to_engine_path(at.path);
                    let (table, rows) = lens.shown_rows(&body, &table, (r, r))?;
                    at.path = engine_to_bridge_path(table);
                    row = Some(rows.0);
                }
                None => at = shown_place(lens, &body, &at).0,
            }
        }
        let depth = at.path.steps.len();
        at.path
            .steps
            .extend(row.map(|row| BridgePathStep::Cell { row, col: 0 }));
        let pages = {
            let snap = self.layout_snapshot.borrow();
            snap.as_ref()?.pages_between(order, &at.path, &at.path)?
        };
        let first = pages.start;
        if pages.len() == 1 {
            return Some(first);
        }
        /* A long paragraph, or a row the page ends in. */
        let lines = self.lines_on(pages, near)?;
        let line = match row {
            Some(row) => lines
                .iter()
                .find(|l| in_row(l, &at.path.steps[..depth], row)),
            None => caret_line(lines, &at, LineHint::Following),
        };
        Some(line.map_or(first, |l| l.column.page()))
    }
}

#[cfg(test)]
#[path = "change_pages_tests.rs"]
mod change_pages_tests;
