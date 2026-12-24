//! Issue #1080 — where the text of a page stands between its margins
//! (`<w:vAlign>`: [`engine::PageVAlign`]).
//!
//! A page is filled from its top. When the flow leaves it, its text goes to
//! its place ([`Paginator::align_text`]) before anything asks where it stands:
//! the floating objects anchored in it, the lines between its columns, the
//! notes beneath it. Notes at the foot of the page keep theirs and take their
//! room from the text's.
//!
//! Which section says it (ECMA-376 §17.18.101 and [MS-OI29500] 2.1.561):
//! sections that share a page and differ leave its text at the top. "Both"
//! holds for a page that is full, so that its text goes on on the next one,
//! and is one section's alone.

use super::*;
use engine::PageVAlign;

/// What the sections with text on the page being filled say.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct PageAlign {
    /// The active section.
    active: PageVAlign,
    /// Those in front of it on this page, [`PageVAlign::Top`] when they
    /// differ. `None`: the page is the active section's.
    in_front: Option<PageVAlign>,
    /// What is placed still belongs to the section in front
    /// ([`Paginator::turn_page`]).
    front_goes_on: bool,
    /// The page is full: the text goes on on the next one.
    full: bool,
}

/// What two sections on one page make of it.
fn both_say(a: PageVAlign, b: PageVAlign) -> PageVAlign {
    if a == b { a } else { PageVAlign::Top }
}

impl PageAlign {
    /// The active section ends on this page; `here`: with text on it.
    pub(super) fn end_section(&mut self, here: bool) {
        if !std::mem::take(&mut self.front_goes_on) && here {
            let front = self.in_front.unwrap_or(self.active);
            self.in_front = Some(both_say(front, self.active));
        }
    }

    /// The text goes on on the next page: this one is full.
    pub(super) fn fill_page(&mut self) {
        self.full = true;
    }

    /// Leave the page: how its text stands. `here`: the active section has
    /// text on it; `front_goes_on`: the next page is the front one's again.
    pub(super) fn turn(&mut self, here: bool, front_goes_on: bool) -> PageVAlign {
        let alone = self.in_front.is_none();
        let full = std::mem::take(&mut self.full);
        let said = match self.in_front {
            None => self.active,
            Some(front) if here => both_say(front, self.active),
            Some(front) => front,
        };
        self.front_goes_on = front_goes_on;
        if !front_goes_on {
            self.in_front = None;
        }
        match said {
            PageVAlign::Both if !(alone && full) => PageVAlign::Top,
            said => said,
        }
    }
}

impl Paginator<'_> {
    /// `<w:vAlign>` of the active section. For one that starts on a page
    /// already begun, after [`Self::set_section_cursor`].
    pub fn set_vertical_alignment(&mut self, v_align: PageVAlign) {
        self.page_align.active = v_align;
    }

    /// What stands on the page being filled can still move on it when more
    /// joins it. So can the text of a column (issue #1056): a note that comes
    /// with a later one takes room from all of them.
    pub fn text_can_move(&self) -> bool {
        let PageAlign {
            active, in_front, ..
        } = self.page_align;
        !active.is_top()
            || in_front.is_some_and(|v| !v.is_top())
            || self.columns.is_multi() && !self.note_bodies.is_empty()
    }

    /// Put `blocks`, the text of the page being left, and the endnotes below
    /// it where `v_align` says. `columns` are those of a page that has some.
    pub(super) fn align_text(
        &mut self,
        blocks: &mut [LayoutBlock],
        columns: Option<&ColumnLayout>,
        v_align: PageVAlign,
    ) {
        let foot = self.text_foot();
        let mut bottom = blocks_height(blocks);
        if !self.cur_endnotes.is_empty() {
            bottom = bottom.max(self.cur_y);
        }
        let down = match v_align {
            PageVAlign::Top => return,
            PageVAlign::Center => (foot - bottom) / 2.0,
            PageVAlign::Bottom => foot - bottom,
            PageVAlign::Both => return spread(blocks, columns, foot),
        };
        if down > 0.0 {
            for b in blocks {
                lower(b, down);
            }
            for band in &mut self.cur_endnotes {
                band.top += down;
            }
        }
    }
}

fn lower(block: &mut LayoutBlock, down: f32) {
    let Point { x, y } = block.origin();
    block.set_origin(Point { x, y: y + down });
}

/// Spread the blocks of every column until its last one ends at `foot`, the
/// same room between any two. What belongs together stays together: a hidden
/// paragraph and the one above it, the paragraphs of one border box, blocks
/// beside each other (a drop cap and its text).
fn spread(blocks: &mut [LayoutBlock], columns: Option<&ColumnLayout>, foot: f32) {
    for column in 0..columns.map_or(1, ColumnLayout::count) {
        let mut in_column: Vec<&mut LayoutBlock> = blocks
            .iter_mut()
            .filter(|b| columns.is_none_or(|c| b.column_in(c) == column))
            .collect();
        /* How many rooms are above each block. */
        let mut rooms: Vec<usize> = Vec::with_capacity(in_column.len());
        let mut above: Option<&LayoutBlock> = None;
        let (mut count, mut bottom) = (0, 0.0_f32);
        for b in &in_column {
            if !b.is_collapsed() {
                let apart = |above: &LayoutBlock| {
                    b.origin().y >= bottom && para_border::border_join(above, b) == BorderJoin::None
                };
                count += usize::from(above.is_some_and(apart));
                bottom = bottom.max(b.origin().y + b.size().height);
                above = Some(b);
            }
            rooms.push(count);
        }
        let room = (foot - bottom) / count.max(1) as f32;
        if room > 0.0 {
            for (b, rooms) in in_column.iter_mut().zip(rooms) {
                lower(b, room * rooms as f32);
            }
        }
    }
}
