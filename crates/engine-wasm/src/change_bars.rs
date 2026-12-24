//! Issue #47 — the bars beside changed lines: which side of the text they
//! stand on and in which colour, on every page the engine lays out (screen
//! and PDF alike), and the event that lets the shell answer a click on one.
//!
//! Where they stand is the layout's ([`layout::change_bars`]), which lines
//! changed the paragraph's ([`engine::Paragraph::changed_places`], stamped by
//! [`crate::paragraph_decor`]).

use crate::{BridgeRect, Engine, EngineBlockPath};
use bridge::Event;
use engine::{DocumentTree, ReviewView, RevisionKind};
use layout::PageBox;
use layout::change_bars::{ChangeBarStyle, mark_changed_lines, mark_end};

/// Word's colours: grey where the changes themselves are marked, red where the
/// bar alone tells of them.
const ALL_MARKUP: ([u8; 4], f32) = ([0x80, 0x80, 0x80, 0xFF], 1.0);
const SIMPLE_MARKUP: ([u8; 4], f32) = ([0xC0, 0x00, 0x00, 0xFF], 1.5);

/// Issue #488 — the colour of a tracked row's cells: Word's light blue for an
/// inserted one, its pink for a deleted one, whatever shading they have.
pub(crate) fn row_tint(row: &engine::TableRow) -> Option<[u8; 4]> {
    /* The latest change is the row's state: one reviewer's row another one
    deleted reads as deleted. */
    row.props.revisions.iter().rev().find_map(|r| match r.kind {
        RevisionKind::Insert | RevisionKind::MoveTo => Some([0xD9, 0xE8, 0xF8, 0xFF]),
        RevisionKind::Delete | RevisionKind::MoveFrom => Some([0xFA, 0xDD, 0xE4, 0xFF]),
        RevisionKind::FormatChange => None,
    })
}

impl Engine {
    /// Give the laid-out `pages` of `doc` the bars their view has. They stand
    /// where a line starts: left of the text, right of it in a right-to-left
    /// section, on the outer side where left and right pages mirror each other.
    pub(crate) fn mark_changed_lines(
        &self,
        pages: &mut [PageBox],
        page_paths: &[Vec<EngineBlockPath>],
        doc: &DocumentTree,
    ) {
        let (color, width) = match self.review.view {
            ReviewView::AllMarkup => ALL_MARKUP,
            ReviewView::SimpleMarkup => SIMPLE_MARKUP,
            ReviewView::NoMarkup | ReviewView::Original => return,
        };
        if !self.has_changes() {
            return;
        }
        if doc.body_section.change.is_some() {
            /* Every other section ends in a paragraph that says so. */
            let last = doc.blocks.len().checked_sub(1);
            let last = last.map(|i| EngineBlockPath::top(i as u32));
            let ends = |paths: &Vec<EngineBlockPath>| paths.last() == last.as_ref();
            let page = page_paths.iter().rposition(ends);
            if let Some(page) = page.and_then(|i| pages.get_mut(i)) {
                mark_end(page);
            }
        }
        let sections = doc.effective_sections();
        let mut section = sections.first();
        for (i, page) in pages.iter_mut().enumerate() {
            let first = page_paths.get(i).and_then(|paths| paths.first());
            if let Some(engine::PathStep::Block(top)) = first.and_then(|p| p.steps.first()) {
                let holds = |s: &&engine::Section| s.start_block <= *top && *top < s.end_block;
                section = sections.iter().find(holds).or(section);
            }
            let right = match doc.settings.mirror_margins {
                true => page.page_number % 2 == 1,
                false => section.is_some_and(|s| s.bidi),
            };
            mark_changed_lines(
                page,
                ChangeBarStyle {
                    color,
                    width,
                    right,
                },
            );
        }
    }

    /// The bars of the pages that have a canvas; `None` when the view has
    /// none. Without any canvas (a test) every page counts.
    pub(crate) fn change_bars_event(&mut self) -> Option<Event> {
        let canvases = self.page_ctxs.iter().map(Option::is_some);
        let canvases: Vec<bool> = canvases.collect();
        let any = canvases.contains(&true);
        self.change_bars_on(|page| !any || canvases.get(page) == Some(&true))
    }

    /// The same for the pages `seen`: a page is read line by line for it, its
    /// header too, which nobody else may have asked for yet (issue #1389).
    pub(crate) fn change_bars_on(&mut self, seen: impl Fn(usize) -> bool) -> Option<Event> {
        if !self.review.view.shows_bars() || !self.has_changes() {
            return None;
        }
        self.in_view(|e| {
            let target_y = Some(e.lazy_layout.min_target_y * e.scale());
            e.ensure_layout_snapshot(e.scale(), false, target_y).ok()?;
            let snapshot = e.layout_snapshot.borrow();
            let mut bars = Vec::new();
            let mut top = 0.0;
            for (page, i) in snapshot.as_ref()?.pages.iter().zip(0..) {
                let marks = seen(i as usize).then(|| page.change_bars());
                let on_page = marks.into_iter().flat_map(|marks| marks.bars);
                bars.extend(on_page.map(|(x, y, width, height)| bridge::ChangeBar {
                    rect: BridgeRect {
                        x,
                        y: top + y,
                        w: width,
                        h: height,
                    },
                    page: i,
                }));
                top += page.size.height + render::scene::PAGE_GAP_PT * e.scale();
            }
            Some(Event::ChangeBars { bars })
        })
    }
}

#[cfg(test)]
#[path = "change_bar_tests.rs"]
mod change_bar_tests;
