//! Issues #983 / #1192 — a dropped letter, as the flow sees it.
//!
//! The letter is a paragraph of its own in front of the one it opens: a box
//! WITHOUT height whose one line is as high as the lines it stands beside and
//! as wide as what it takes of the column (engine-wasm
//! `DropCapCarry::into_frame`). So its box does not say what room it needs,
//! this module does:
//!
//! * the letter stands whole on its page, or goes to the next one with its
//!   text (measured in Word: it never hangs into the bottom margin);
//! * the paragraphs behind a text of fewer lines run beside it: it cuts them
//!   as a floating object does ([`cuts`], read by [`crate::wrap::derive_plan`]);
//! * a paragraph that has no room beside it goes to the next column or page
//!   ([`WrapCutout::MOVES_ON`]);
//! * what cannot run beside it (a table, another letter, the endnotes) begins
//!   below it ([`bottom_over`]).

use crate::boxes::{LayoutBlock, LineBox, PageBox, ParagraphBox};
use crate::wrap::WrapCutout;
use std::collections::BTreeMap;

impl ParagraphBox {
    /// The line of a dropped letter; `None` for any other paragraph.
    pub fn dropped_letter(&self) -> Option<&LineBox> {
        let line = self.lines.last()?;
        (self.size.height == 0.0 && line.height > 0.0).then_some(line)
    }
}

impl LayoutBlock {
    pub fn is_dropped_letter(&self) -> bool {
        let p = self.as_paragraph();
        p.is_some_and(|p| p.dropped_letter().is_some())
    }

    /// How far down the block reaches from its origin: its height, a dropped
    /// letter's line.
    pub fn depth(&self) -> f32 {
        let letter = self.as_paragraph().and_then(ParagraphBox::dropped_letter);
        letter.map_or(self.size().height, |l| l.origin.y + l.height)
    }
}

/// What a letter in the text takes of its flow: `[x0, x1]` and its bottom, in
/// the coordinates its box has. `None` for a letter in the margin, which is in
/// nobody's way, and for every other block.
fn takes(block: &LayoutBlock) -> Option<([f32; 2], f32)> {
    let p = block.as_paragraph()?;
    let line = p.dropped_letter()?;
    let reach = line.segments.first()?;
    (reach.x1 > 0.0 && reach.x0 < p.size.width).then(|| {
        let bottom = p.origin.y + line.origin.y + line.height;
        ([p.origin.x + reach.x0, p.origin.x + reach.x1], bottom)
    })
}

/// The bottom of the lowest letter of `blocks` that stands over `x0 .. x1`.
pub(crate) fn bottom_over(blocks: &[LayoutBlock], x0: f32, x1: f32) -> Option<f32> {
    let over = blocks
        .iter()
        .filter_map(takes)
        .filter(|([a, b], _)| *a < x1 && *b > x0);
    over.map(|(_, bottom)| bottom).reduce(f32::max)
}

/// Which blocks of a finished page are letters that reach below their own
/// text ([`crate::PageDecor::letters`]).
pub(crate) fn that_reach_down(blocks: &[LayoutBlock]) -> Vec<usize> {
    let pairs = blocks.windows(2).enumerate();
    pairs
        .filter(|(_, pair)| {
            let own = pair[1].origin().y + pair[1].size().height;
            takes(&pair[0]).is_some_and(|(_, bottom)| bottom > own + LAST_LINE)
        })
        .map(|(i, _)| i)
        .collect()
}

/// A letter ends with a line: one that begins this little above its bottom is
/// the next.
const LAST_LINE: f32 = 0.5;

/// What the letters of `page` cut out of the paragraph that is its block
/// `at`, in the space of the lines it has there. A letter's own text is cut
/// where it is laid out.
pub(crate) fn cuts(page: &PageBox, at: usize) -> impl Iterator<Item = WrapCutout> {
    let p = page.blocks.get(at).and_then(LayoutBlock::as_paragraph);
    let letters = page.decor.letters.iter();
    let others = letters.filter(move |&&i| i != at && i + 1 != at);
    others.filter_map(move |&i| {
        let (p, letter) = (p?, page.blocks.get(i)?);
        let ([x0, x1], bottom) = takes(letter)?;
        let (x, top) = (p.origin.x, p.origin.y + p.text_top());
        let cut = WrapCutout {
            x0: x0 - x,
            x1: x1 - x,
            y0: letter.origin().y - top,
            y1: bottom - LAST_LINE - top,
        };
        let beside = cut.x0 < p.size.width && cut.x1 > 0.0;
        (beside && cut.intersects_band(0.0, p.text_height())).then_some(cut)
    })
}

/// Where a paragraph begins: its page and, for its column, its left edge.
pub(crate) type Place = (usize, f32);

/// The paragraphs that letters cut, by id, and where they begin.
pub(crate) fn beside(pages: &[PageBox]) -> BTreeMap<u32, Place> {
    let mut found = BTreeMap::new();
    let pages = pages.iter().enumerate();
    for (pi, page) in pages.filter(|(_, page)| !page.decor.letters.is_empty()) {
        for (i, block) in page.blocks.iter().enumerate() {
            if let Some(p) = block.as_paragraph()
                && cuts(page, i).next().is_some()
            {
                let place = (pi, p.origin.x);
                found.entry(p.source_paragraph_id).or_insert(place);
            }
        }
    }
    found
}

/// Where paragraph `id` begins.
pub(crate) fn begins(pages: &[PageBox], id: u32) -> Option<Place> {
    pages.iter().enumerate().find_map(|(pi, page)| {
        let mut all = page.blocks.iter().filter_map(LayoutBlock::as_paragraph);
        let p = all.find(|p| p.source_paragraph_id == id)?;
        Some((pi, p.origin.x))
    })
}
