//! Issue #850 — `Command::GoToPage`: the caret at the start of a page.
//!
//! The page is the PHYSICAL one the status bar counts (1-based), whatever
//! number a restarted section prints on it. Three things make it more than
//! a `SetSelection`:
//!
//! * the page may lie past the lazily laid-out band: it is laid first
//!   through the engine's ONE expansion routine
//!   ([`Engine::lazy_nav_reach_page`], which grows with
//!   `lazy_nav_expand_until`) — so "does this document have a page 40?" is
//!   answered by the layout, never by an estimate;
//! * the first line of a page is a fact of that layout: it may start in the
//!   middle of a paragraph, or follow the header rows a table repeats on
//!   every page (the caret is drawn on their FIRST occurrence, an earlier
//!   page: they are passed over);
//! * an open header / footer, note or text box is left first, exactly as a
//!   click into the body leaves it — but only once the page is known to
//!   exist: a refused command changes nothing (issue #341).

use super::*;

impl Engine {
    /// `Command::GoToPage` (issue #850) — see the module docs. A page the
    /// document does not have answers `OutOfRange` with the real page
    /// count (the layout is complete by then).
    pub(crate) fn do_go_to_page(&mut self, page: u32) -> Event {
        let Some(idx) = page.checked_sub(1) else {
            return Event::error_kind(
                bridge::ErrorKind::OutOfRange,
                "GoToPage: pages are numbered from 1",
            );
        };
        let band_before = self.lazy_layout.min_target_y;
        if let Err(e) = self.lazy_nav_reach_page(idx) {
            return *e;
        }
        let pages = self.laid_page_tops().len();
        if idx as usize >= pages {
            /* The layout is complete now: paint it, so the page count the
            shell shows is the real one from here on. */
            if self.lazy_layout.min_target_y != band_before
                && let Err(e) = self.maybe_repaint_result()
            {
                return *e;
            }
            return Event::error_kind(
                bridge::ErrorKind::OutOfRange,
                format!(
                    "GoToPage: there is no page {page}, the document has {pages} {}",
                    if pages == 1 { "page" } else { "pages" }
                ),
            );
        }
        let left_story = self.story_active();
        if left_story {
            /* Issue #728 — a live composition commits in its own story. */
            self.flush_composition_for_story_switch();
            self.exit_story_to_body();
            /* An EMPTY header takes room only while it is edited (#505),
            and the commit above is an edit: reach the page in the layout
            the reader sees now. */
            if let Err(e) = self.lazy_nav_reach_page(idx) {
                return *e;
            }
        }
        let start = match self.page_start(idx as usize) {
            Ok(start) => start,
            Err(e) => return *e,
        };
        /* As any caret placement. The line hint is `Following` (`apply`
        reset it): at a wrap point the caret is drawn on the line that
        starts there, the page's first one. */
        let reply = match start {
            Some(pos) => self.do_set_selection(
                BridgeLogicalRange {
                    start: pos.clone(),
                    end: pos.clone(),
                },
                pos,
            ),
            None => self.selection_changed(),
        };
        if (left_story || self.lazy_layout.min_target_y != band_before)
            && let Err(e) = self.maybe_repaint_result()
        {
            return *e;
        }
        self.announce(AnnouncementPriority::Polite, format!("Page {page}"));
        reply
    }

    /// The top edge (device px from the document top) of every page laid
    /// so far; empty before the first layout.
    fn laid_page_tops(&self) -> Vec<f32> {
        let gap = render::scene::PAGE_GAP_PT * self.scale();
        let snap = self.layout_snapshot.borrow();
        let mut top = 0.0f32;
        snap.as_ref()
            .map(|s| {
                s.pages
                    .iter()
                    .map(|p| {
                        let this = top;
                        top += p.size.height + gap;
                        this
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The caret position that starts body page `idx` (0-based, laid; past
    /// the last page: that one): the start of the first line on it, in
    /// document order, that the caret is really DRAWN on. [`caret_line`] is
    /// that rule, so a repeated table header row — the same source row as
    /// on the table's first page — is no start. A page without a body line
    /// of its own (the blank page an odd-page section break leaves, a page
    /// that holds only the rest of a note) gives the next line after it,
    /// else the last one before it.
    pub(crate) fn page_start(&self, idx: usize) -> Result<Option<BridgeLogicalPos>, Box<Event>> {
        let start_of = |l: &LineGeom| BridgeLogicalPos {
            path: l.path.clone(),
            offset: l.start_byte,
        };
        self.find_near_page(idx, |laid, pages, geom, in_front| {
            let drawn_here = |l: &&LineGeom| {
                caret_line(geom, &start_of(l), LineHint::Following)
                    .is_some_and(|drawn| core::ptr::eq(drawn, *l))
                    && laid
                        .first_page_at(&l.path)
                        .is_none_or(|first| pages.start <= first)
            };
            let (before, from_here) = geom.split_at(in_front);
            let last = || {
                (pages.end >= laid.pages.len())
                    .then(|| before.iter().rev().find(drawn_here))
                    .flatten()
            };
            let next = from_here.iter().find(drawn_here);
            next.or_else(last).map(start_of)
        })
    }
}
