//! Issue #185 — a table beside which the text of its page runs
//! (`<w:tblpPr>`).
//!
//! On a finished page it is a block like any other, right in front of the
//! paragraph it belongs to (§17.4.57: the one behind it): painting, clicks,
//! the caret, the PDF and every walk over a page need no rule for it. What is
//! different is how it comes there. It takes no room in the flow: the
//! paginator keeps it (`paginate/side_tables.rs`) until the page on which its
//! paragraph begins is closed, and puts it where the file says then. The text
//! is cut by it as by a floating picture ([`crate::wrap`] reads
//! [`TableBeside::float`]).
//!
//! What cannot stand beside text (higher than a page, notes in its cells, no
//! place it comes to rest at) is laid out in the flow, by whoever hands it out
//! (engine-wasm `floating_table.rs`).

use crate::boxes::{
    FloatAnchorRef, FloatBox, FloatGlyph, FloatOffsetPx, FloatSpec, FloatWrap, LayoutBlock,
    PageBox, ParagraphBox, Point, Size, TableBox,
};
use crate::floats::{AnchorSite, NoteBandKeepOut, clamp_floats_above_band, place_float};
use engine::{ColumnBand, VRelativeFrom};

/// Where the file puts the table.
#[derive(Debug, Clone, PartialEq)]
pub struct TablePlace {
    pub spec: FloatSpec,
    /// The room text keeps around it.
    pub wrap: FloatWrap,
    /// How far what stands at the place reaches past the table's grid, on the
    /// left and on the right ([`crate::resolve_table_placement`]'s `outside`):
    /// its outer lines or, where it is the text of the cells that stands
    /// there, less than nothing.
    pub reach: [f32; 2],
    /// It does not lie over another such table (`<w:tblOverlap>`).
    pub apart: bool,
}

/// A laid-out table that takes no room in the flow.
#[derive(Debug, Clone, PartialEq)]
pub struct SideTable {
    pub table: TableBox,
    pub place: TablePlace,
}

/// Which block of a finished page is such a table, and what of the page it
/// takes from the text. The block stands at the place of `float`.
#[derive(Debug, Clone, PartialEq)]
pub struct TableBeside {
    pub block: usize,
    /// How far the table's grid begins inside `float`: its outer line.
    pub inset: f32,
    pub float: FloatBox,
}

/// The [`FloatBox::at`] of the first table of a paragraph, those behind it
/// count down: no text is so long.
const FIRST: u32 = u32::MAX;
/// So many of one paragraph have a number of their own.
const MOST: u32 = 1 << 16;

/// Whether an object of [`FloatBox::at`] is a table.
pub(crate) fn is_table(at: u32) -> bool {
    at > FIRST - MOST
}

/// A table among the blocks of its page: its place, its block and that of its
/// paragraph.
pub(crate) struct Joined {
    pub place: TablePlace,
    pub block: usize,
    pub anchor: usize,
}

/// What of a page its text and its tables may take, page-relative.
pub(crate) struct Limits {
    /// The top and the bottom of the text.
    pub top: f32,
    pub foot: f32,
    /// The footnotes, which nothing lies over.
    pub notes: Option<NoteBandKeepOut>,
}

/// The frames a paragraph gives a table: `margin` is the page's left and top.
pub(crate) fn site_of(p: &ParagraphBox, band: ColumnBand, margin: (f32, f32)) -> AnchorSite {
    let top = margin.1 + p.origin.y + p.text_top();
    AnchorSite {
        glyph_x: margin.0 + p.origin.x,
        line_top: top,
        line_height: 0.0,
        baseline: top,
        foot: Point::default(),
        para_top: top,
        para_height: p.text_height(),
        column_x: margin.0 + band.x,
        column_w: band.width,
    }
}

impl SideTable {
    /// Of one measured from its paragraph: how far its bottom is from the top
    /// of that one's text.
    pub(crate) fn below_text(&self) -> Option<f32> {
        let y = match self.place.spec.v_offset {
            FloatOffsetPx::Px(y) => y,
            _ => 0.0,
        };
        self.place.by_text().then_some(y + self.table.size.height)
    }
}

impl TablePlace {
    fn by_text(&self) -> bool {
        self.spec.v_frame == VRelativeFrom::Paragraph
    }

    /// What a table of size `size` takes there; `block` is its paragraph's.
    pub(crate) fn float(
        &self,
        page: &PageBox,
        size: Size,
        site: &AnchorSite,
        block: usize,
    ) -> FloatBox {
        let [left, right] = self.reach;
        let glyph = FloatGlyph {
            rel_id: String::new(),
            width: (size.width + left + right).max(0.0),
            height: size.height,
            framing: Default::default(),
            spec: self.spec,
            wrap: self.wrap.clone(),
            text_box: None,
            drawing: None,
        };
        let anchor = FloatAnchorRef::Body { block, cell: None };
        let mut f = place_float(page, &glyph, site, FIRST, anchor);
        let grid = f.origin.x + left;
        f.origin.x = grid - left.max(0.0);
        f.size.width = size.width + left.max(0.0) + right.max(0.0);
        f
    }
}

fn overlap(a: &FloatBox, b: &FloatBox) -> bool {
    a.origin.x < b.origin.x + b.size.width
        && b.origin.x < a.origin.x + a.size.width
        && a.origin.y < b.origin.y + b.size.height
        && b.origin.y < a.origin.y + a.size.height
}

/// Move `f` below the tables it would lie over, past each at most once, while
/// it stays above `foot`.
fn keep_apart(f: &mut FloatBox, others: &[TableBeside], foot: f32) {
    let mut left: Vec<&FloatBox> = others.iter().map(|t| &t.float).collect();
    while let Some(i) = left.iter().position(|o| overlap(f, o)) {
        let other = left.swap_remove(i);
        let y = other.origin.y + other.size.height;
        if y + f.size.height > foot {
            return;
        }
        f.origin.y = y;
    }
}

/// Put the tables of a page that is closed at their places. The answer: how
/// many find none above the footnotes.
pub(crate) fn place(page: &mut PageBox, joined: Vec<Joined>, limits: &Limits) -> usize {
    let mut stuck = 0;
    let mut stand: Vec<TableBeside> = Vec::with_capacity(joined.len());
    for Joined {
        place,
        block,
        anchor,
    } in joined
    {
        let band = page.column_band_of(anchor);
        let margin = (page.margins.left, page.margins.top);
        let (Some(LayoutBlock::Table(table)), Some(LayoutBlock::Paragraph(p))) =
            (page.blocks.get(block), page.blocks.get(anchor))
        else {
            continue;
        };
        let mut f = place.float(page, table.size, &site_of(p, band, margin), anchor);
        /* What is measured from the text stays above its end, what is
        measured from the page on the sheet; neither goes up for it past the
        place it has. */
        let (least, most) = match place.by_text() {
            true => (limits.top, limits.foot),
            false => (0.0, page.size.height),
        };
        let highest = f.origin.y.min(least);
        f.origin.y = f.origin.y.min(most - f.size.height).max(highest);
        if place.apart {
            keep_apart(&mut f, &stand, most);
        }
        if let Some(notes) = limits.notes {
            stuck += clamp_floats_above_band(std::slice::from_mut(&mut f), notes);
        }
        let same = stand.iter().filter(|t| t.float.anchor == f.anchor).count();
        f.at = FIRST - (same as u32).min(MOST - 1);
        stand.push(TableBeside {
            block,
            inset: place.reach[0].max(0.0),
            float: f,
        });
    }
    page.decor.beside = stand;
    stand_blocks(page);
    stuck
}

/// Every such table of `page` stands where its [`TableBeside::float`] does.
pub(crate) fn stand_blocks(page: &mut PageBox) {
    let beside = std::mem::take(&mut page.decor.beside);
    for t in &beside {
        let (block, _) = t.float.anchor.place();
        let column = page.column_band_of(block).x;
        let (x, y) = (page.margins.left, page.margins.top);
        if let Some(LayoutBlock::Table(table)) = page.blocks.get_mut(t.block) {
            table.origin = Point {
                x: t.float.origin.x + t.inset - x,
                y: t.float.origin.y - y,
            };
            /* Its column is its paragraph's. */
            table.placement_dx = table.origin.x - column;
        }
    }
    page.decor.beside = beside;
}
