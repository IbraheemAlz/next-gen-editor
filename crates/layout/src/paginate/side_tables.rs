//! Issue #185 — the tables beside the text of the page being filled
//! ([`crate::table_beside`]).
//!
//! * One measured from its paragraph that ends below the page's text goes on
//!   to the next page with it, whole; one measured from the page or its margins
//!   stays on the page.
//! * A table in the flow does not lie over it: it begins below.

use super::*;
use crate::boxes::FloatBox;
use crate::floats::NoteBandKeepOut;
use crate::table_beside::{self, Joined, SideTable, site_of};

/// The tables that wait, each with the id of its paragraph.
pub(super) type Beside = Vec<(u32, SideTable)>;

/// Whether `b` is (the first part of) the paragraph `id`.
fn is_paragraph(b: &LayoutBlock, id: u32) -> bool {
    b.as_paragraph()
        .is_some_and(|p| p.source_paragraph_id == id)
}

impl Paginator<'_> {
    /// `tables` stand on the page on which the paragraph with the id `anchor`,
    /// the next block to come, begins.
    pub fn stand_beside(&mut self, anchor: u32, tables: Vec<SideTable>) {
        let tables = tables.into_iter().map(|t| (anchor, t));
        self.beside.extend(tables);
    }

    /// Whether a table so high has room on a page of its own.
    pub fn holds_whole(&self, height: f32) -> bool {
        let role = self.page_role();
        let taken = self.header_intrusion(role) + self.footer_intrusion(role);
        height <= self.geometry.content_height() - taken
    }

    /// Whether a table measured from `block`, which begins at the cursor, ends
    /// below the text of this page while the next one has more room for it.
    pub(super) fn tables_move_on(&self, block: &LayoutBlock) -> bool {
        let Some(p) = block.as_paragraph().filter(|_| !self.beside.is_empty()) else {
            return false;
        };
        let id = p.source_paragraph_id;
        let own = self.beside.iter().filter(|(anchor, _)| *anchor == id);
        let foot = own.filter_map(|(_, t)| t.below_text()).reduce(f32::max);
        foot.is_some_and(|foot| p.text_top() + foot > self.body_budget())
            && !self.cur_blocks.iter().any(|b| is_paragraph(b, id))
            && self.keep_chain(p.least_above_break()).productive
    }

    /// A table in the flow comes: the cursor goes below the tables beside the
    /// text it would lie over, past each of them once.
    pub(super) fn go_below_tables(&mut self, block: &LayoutBlock) {
        if self.beside.is_empty() {
            return;
        }
        let mut page = crate::floats::story_frame_page(
            Vec::new(),
            Size {
                width: self.geometry.width,
                height: self.geometry.height,
            },
            self.current_formatted_page_no(),
        );
        page.margins = self.current_page_margins();
        let margin = (page.margins.left, page.margins.top);
        let mut stand: Vec<FloatBox> = Vec::new();
        for (id, t) in &self.beside {
            let anchor = self.cur_blocks.iter().find(|b| is_paragraph(b, *id));
            if let Some(b) = anchor
                && let Some(p) = b.as_paragraph()
            {
                let band = self.columns.column(b.column_in(&self.columns));
                let site = site_of(p, band, margin);
                stand.push(t.place.float(&page, t.table.size, &site, 0));
            }
        }
        let x0 = margin.0 + self.current_column_origin_x() + block.placement_dx();
        let x1 = x0 + block.size().width;
        let first = block.size().height.min(self.body_budget().max(1.0));
        while let Some(i) = stand.iter().position(|f| {
            let top = margin.1 + self.cur_y;
            f.origin.x < x1
                && x0 < f.origin.x + f.size.width
                && f.origin.y < top + first
                && top < f.origin.y + f.size.height
        }) {
            let f = stand.swap_remove(i);
            let bottom = f.origin.y + f.size.height + f.wrap.dist_bottom - margin.1;
            let down = bottom - self.cur_y;
            self.cur_y += down;
            self.cur_below += down;
        }
    }

    /// The tables whose paragraphs are among `blocks`, those of the page being
    /// closed, stand in front of them from here on.
    pub(super) fn tables_join(
        &mut self,
        blocks: &mut Vec<LayoutBlock>,
        regions: &mut [ColumnRegion],
        letters: &mut [usize],
    ) -> Vec<Joined> {
        let mut joined: Vec<Joined> = Vec::new();
        for (id, side) in std::mem::take(&mut self.beside) {
            let Some(at) = blocks.iter().position(|b| is_paragraph(b, id)) else {
                self.beside.push((id, side));
                continue;
            };
            blocks.insert(at, LayoutBlock::Table(side.table));
            for region in regions.iter_mut().filter(|r| r.first_block > at) {
                region.first_block += 1;
            }
            for letter in letters.iter_mut().filter(|i| **i >= at) {
                *letter += 1;
            }
            for j in joined.iter_mut() {
                j.block += usize::from(j.block >= at);
                j.anchor += usize::from(j.anchor >= at);
            }
            joined.push(Joined {
                place: side.place,
                block: at,
                anchor: at + 1,
            });
        }
        joined
    }

    /// [`table_beside::place`] on a page whose header and footer have `role`
    /// and whose footnotes keep `notes` free.
    pub(super) fn place_tables(
        &mut self,
        page: &mut PageBox,
        joined: Vec<Joined>,
        role: HeaderRole,
        notes: Option<NoteBandKeepOut>,
    ) {
        if joined.is_empty() {
            return;
        }
        let limits = table_beside::Limits {
            top: page.margins.top + self.header_intrusion(role),
            foot: page.size.height - page.margins.bottom - self.footer_intrusion(role),
            notes,
        };
        for _ in 0..table_beside::place(page, joined, &limits) {
            let at = self.cur_page_index();
            self.watchdog.note(DegradeReason::FloatClampedByNotes, at);
        }
    }

    /// The flow ends: a table whose paragraph never came stands in it.
    pub(super) fn tables_left_over(&mut self) {
        let here = |id: u32| self.cur_blocks.iter().any(|b| is_paragraph(b, id));
        let all = std::mem::take(&mut self.beside);
        let (stay, left): (Beside, Beside) = all.into_iter().partition(|(id, _)| here(*id));
        self.beside = stay;
        for (_, side) in left {
            self.push_block(LayoutBlock::Table(side.table), 0.0, 0.0);
        }
    }
}
