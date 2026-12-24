//! Issue #138 — the stories no page flow stands behind, as pages of their own:
//! a header or footer, and the text of a table cell. The wrap loop
//! ([`crate::wrap`]) reads finished pages; this is what it reads for such a
//! story, in the story's own space (its text begins at `x = 0`, `y = 0`).
//!
//! An object counts where it is painted, so a logo of a letterhead that is
//! placed from the page cuts the lines beside it. In a cell only what stands IN
//! the cell counts, measured from its column and its text: an object placed from
//! the page is somewhere else for every row, and a cell is laid out before its
//! page is known. The row is as high as such an object needs
//! ([`cell_content_height`]).

use crate::boxes::{
    FloatAnchorRef, FloatBox, FloatGlyph, FloatOffsetPx, HeaderFooterBox, LayoutBlock, PageBox,
    ParagraphBox, Size, stacked_height,
};
use crate::floats::{collect_paragraph_floats, resolve_page_floats, story_frame_page};
use crate::page::Margins;
use engine::{FloatAlign, HRelativeFrom, VRelativeFrom};

/// Where a header or a footer stands on its pages.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandPlace {
    pub is_header: bool,
    pub page: Size,
    pub margins: Margins,
    /// From the page's edge to the band.
    pub offset: f32,
    pub page_number: u32,
    pub scale: f32,
}

impl BandPlace {
    /// The place of the header (or footer) of `page`.
    pub fn on(page: &PageBox, is_header: bool) -> Self {
        Self {
            is_header,
            page: page.size,
            margins: page.margins,
            offset: match is_header {
                true => page.header_offset,
                false => page.footer_offset,
            },
            page_number: page.page_number,
            scale: page.scale,
        }
    }

    /// How wide its text is.
    pub fn text_width(&self) -> f32 {
        self.page.width - self.margins.left - self.margins.right
    }
}

/// The laid-out `blocks` of a header or footer as a page, with every object
/// anchored in them.
pub fn band_frame_page(blocks: Vec<LayoutBlock>, place: &BandPlace) -> PageBox {
    let mut page = story_frame_page(Vec::new(), place.page, place.page_number);
    page.scale = place.scale;
    page.margins = place.margins;
    let band = Some(HeaderFooterBox {
        blocks: blocks.into(),
        source_rid: None,
    });
    let top = if place.is_header {
        page.header_offset = place.offset;
        page.header = band;
        page.header_band_top()
    } else {
        page.footer_offset = place.offset;
        page.footer = band;
        page.footer_band_top()
    };
    let mut floats = resolve_page_floats(&page);
    for f in &mut floats {
        for at in [&mut f.origin, &mut f.frame_origin] {
            at.x -= place.margins.left;
            at.y -= top;
        }
    }
    let band = page.header.take().or_else(|| page.footer.take());
    page.blocks = band.map(|b| b.blocks.into_vec()).unwrap_or_default();
    page.margins = Margins::uniform(0.0);
    page.floats = floats;
    page
}

/// The laid-out `blocks` of a cell whose text is `width` wide as a page, with
/// the objects that stand in the cell.
pub fn cell_frame_page(blocks: Vec<LayoutBlock>, width: f32, scale: f32) -> PageBox {
    let floats = cell_objects(&blocks, width);
    let size = Size { width, height: 0.0 };
    let mut page = story_frame_page(blocks, size, 1);
    page.scale = scale;
    page.floats = floats;
    page
}

/// Whether an object stands in the cell its anchor is in, and keeps text away.
/// The inner and the outer side are those of a page.
fn stands_in_cell(f: &FloatGlyph) -> bool {
    let of_the_page = |at: FloatOffsetPx| {
        matches!(
            at,
            FloatOffsetPx::Align(FloatAlign::Inside | FloatAlign::Outside)
        )
    };
    let at = &f.spec;
    f.wrap.cuts_text()
        && !at.hidden
        && at.simple_pos.is_none()
        && matches!(at.h_frame, HRelativeFrom::Column | HRelativeFrom::Character)
        && matches!(at.v_frame, VRelativeFrom::Paragraph | VRelativeFrom::Line)
        && !of_the_page(at.h_offset)
        && !of_the_page(at.v_offset)
}

fn objects_of(p: &ParagraphBox) -> impl Iterator<Item = &FloatGlyph> {
    let runs = p.lines.iter().flat_map(|l| &l.runs);
    runs.flat_map(|r| &r.glyphs)
        .filter_map(|g| g.float.as_deref())
}

/// The objects that stand in a cell whose text is `width` wide, anchored in
/// the paragraphs of its own (a table in it has cells of its own).
fn cell_objects(blocks: &[LayoutBlock], width: f32) -> Vec<FloatBox> {
    let mut out = Vec::new();
    let size = Size { width, height: 0.0 };
    let mut page = None;
    for (block, b) in blocks.iter().enumerate() {
        let LayoutBlock::Paragraph(p) = b else {
            continue;
        };
        if !objects_of(p).any(stands_in_cell) {
            continue;
        }
        let page = page.get_or_insert_with(|| story_frame_page(Vec::new(), size, 1));
        let anchor = || FloatAnchorRef::Body { block, cell: None };
        let mut found = Vec::new();
        collect_paragraph_floats(page, p, 0.0, 0.0, 0.0, width, &anchor, &mut found);
        let found = found.into_iter().zip(objects_of(p));
        out.extend(found.filter(|(_, f)| stands_in_cell(f)).map(|(at, _)| at));
    }
    out
}

/// `(top, bottom)` of what an object takes of a cell, the room text keeps
/// from it included.
fn takes(f: &FloatBox) -> (f32, f32) {
    let (at, size) = f.painted_rect();
    let below = f.wrap.dist_bottom.max(0.0);
    (at.y, at.y + size.height + below)
}

/// How high the `blocks` of a cell are whose text is `width` wide: its stacked
/// text ([`stacked_height`]), or the objects that reach below it.
pub fn cell_content_height(blocks: &[LayoutBlock], width: f32) -> f32 {
    let objects = cell_objects(blocks, width);
    let bottoms = objects.iter().map(|f| takes(f).1);
    bottoms.fold(stacked_height(blocks), f32::max)
}

/// Whether a cut at `y` goes through an object of the cell.
pub(crate) fn cuts_an_object(blocks: &[LayoutBlock], width: f32, y: f32) -> bool {
    let objects = cell_objects(blocks, width);
    objects
        .iter()
        .map(takes)
        .any(|(top, end)| top < y && end > y)
}
