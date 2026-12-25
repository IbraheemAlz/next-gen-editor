//! Issue #922 — what the engine asks of every laid-out page again and again,
//! read off a page once.
//!
//! A caret, a click and a repaint each need to know which pages they are
//! about. Reading that off the pages costs as much as the document is long;
//! these few numbers per page answer it.

use super::*;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

/// Where in the body a paragraph is: its top-level block and, inside a table,
/// the row of the outermost one.
type Place = (u32, Option<u32>);

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PageFacts {
    /// Names this very page: a page that is laid out again gets another name,
    /// so whoever has seen the name has seen the page.
    pub(super) stamp: u64,
    /// The page's body lines and their glyphs, tables not counted.
    pub(super) lines: u32,
    pub(super) glyphs: u32,
    /// The first and the last top-level block on the page.
    pub(super) blocks: Option<(u32, u32)>,
    /// What of the text in front goes on here.
    goes_on: GoesOn,
    /// The page's body lines, and the space they answer a click in, lie
    /// between these depths, counted from the page's top edge.
    reach: (f32, f32),
    /// A picture of the body, or whatever else is selected like one, stands on
    /// the page: in a line, beside the text or in a text box.
    pub(super) pictures: bool,
    /// Issue #602 — what of its header's and footer's drawings is in the body.
    band_drawings: Vec<layout::BandDrawing>,
    /// Where the page's body begins and ends ([`PageBox::body_top`]) as of its
    /// last layout. A letter in the header that moves no text leaves it.
    pub(super) body: (f32, f32),
}

/// What a page has to do with the block the page in front ends in. Its rows
/// are told by their number in the table; a paragraph counts as one row, 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct GoesOn {
    /// The first row in front whose text goes on here: the rest of a row cut
    /// at the page's end, or of a cell merged over rows.
    text: Option<u32>,
    /// The first row in front that reaches as far as here, be it without text:
    /// what is left of a merged cell may stand behind the page.
    tied: Option<u32>,
}

/// A name no page has.
pub(super) fn new_name() -> u64 {
    static NAMES: AtomicU64 = AtomicU64::new(1);
    NAMES.fetch_add(1, Ordering::Relaxed)
}

impl PageFacts {
    /// The page does not look as it did.
    pub(super) fn rename(&mut self) {
        self.stamp = new_name();
    }

    /// What they say, whatever the page is called, and wherever its body began
    /// when its header was last read.
    #[cfg(test)]
    pub(super) fn unnamed(&self) -> Self {
        Self {
            stamp: 0,
            body: (0.0, 0.0),
            ..self.clone()
        }
    }
}

/// `Painted.band_drawings` of the pages `facts` are of.
pub(super) fn band_drawings(facts: &[PageFacts]) -> Vec<bridge::BandDrawing> {
    let mut out = Vec::new();
    for (page, f) in facts.iter().enumerate() {
        out.extend(f.band_drawings.iter().map(|d| bridge::BandDrawing {
            page: page as u32,
            area: if d.header {
                bridge::HeaderFooterArea::Header
            } else {
                bridge::HeaderFooterArea::Footer
            },
            rect: BridgeRect {
                x: d.origin.x,
                y: d.origin.y,
                w: d.size.width,
                h: d.size.height,
            },
        }));
    }
    out
}

/// The facts of `pages`, whose blocks are at `paths`.
pub(super) fn facts_of(pages: &[PageBox], paths: &[Vec<EngineBlockPath>]) -> Vec<PageFacts> {
    let mut facts = Vec::with_capacity(pages.len());
    extend(&mut facts, pages, paths, 0..pages.len());
    facts
}

/// Add the facts of the pages in `range` to those of all pages in front of it.
pub(super) fn extend(
    facts: &mut Vec<PageFacts>,
    pages: &[PageBox],
    paths: &[Vec<EngineBlockPath>],
    range: Range<usize>,
) {
    let mut above = last_text(facts, pages, paths);
    for i in range {
        let page = &pages[i];
        let placed = placed_on(pages, paths, i);
        let goes_on = goes_on(above, &placed);
        above = last_place(&placed).or(above);
        let tops = || placed.iter().filter_map(|(_, p)| lazy_nav::top_block_of(p));
        let mut reach = layout::Reach::default();
        for (block, _) in &placed {
            reach.take(block, page.margins.top);
        }
        let lines = page
            .blocks
            .iter()
            .filter_map(LayoutBlock::as_paragraph)
            .flat_map(|p| &p.lines);
        facts.push(PageFacts {
            stamp: new_name(),
            lines: lines.clone().count() as u32,
            glyphs: lines
                .flat_map(|l| &l.runs)
                .map(|r| r.glyphs.len() as u32)
                .sum(),
            blocks: tops().min().zip(tops().max()),
            goes_on,
            reach: (reach.top, reach.bottom),
            pictures: holds_pictures(page),
            band_drawings: page.band_drawings(),
            body: (page.body_top(), page.body_bottom()),
        });
    }
}

/// Whether [`Engine::image_geometry`] finds something of the body on `page`.
fn holds_pictures(page: &PageBox) -> bool {
    fn in_block(block: &LayoutBlock) -> bool {
        match block {
            LayoutBlock::Paragraph(p) => {
                let runs = p.lines.iter().flat_map(|l| &l.runs);
                runs.flat_map(|r| r.glyphs.iter())
                    .any(|g| g.inline_picture.is_some())
            }
            LayoutBlock::Table(t) => {
                let cells = t.rows.iter().flat_map(|r| &r.cells);
                cells.flat_map(|c| &c.content).any(in_block)
            }
        }
    }
    let of_body = |f: &layout::FloatBox| matches!(f.anchor, layout::FloatAnchorRef::Body { .. });
    page.floats.iter().any(of_body) || page.blocks.iter().any(in_block)
}

/// Add the facts the last layout had of the pages behind: the same pages,
/// whose blocks may be `by` further on, behind text that may be another.
pub(super) fn append(
    facts: &mut Vec<PageFacts>,
    known: Vec<PageFacts>,
    pages: &[PageBox],
    paths: &[Vec<EngineBlockPath>],
    by: i64,
) {
    let mut above = last_text(facts, pages, paths);
    let mut seam = true;
    for mut page in known {
        if by != 0 {
            let moved = |b: u32| (i64::from(b) + by).max(0) as u32;
            page.blocks = page.blocks.map(|(a, b)| (moved(a), moved(b)));
        }
        if seam {
            let placed = placed_on(pages, paths, facts.len());
            page.goes_on = goes_on(above, &placed);
            if last_place(&placed).is_some() {
                above = None;
                seam = false;
            }
        }
        facts.push(page);
    }
}

/// A block on a page and where it is in the document.
type Placed<'a> = (&'a LayoutBlock, &'a EngineBlockPath);

/// The blocks of page `i`. One without a path (endnotes) is nothing a caret
/// is in.
fn placed_on<'a>(
    pages: &'a [PageBox],
    paths: &'a [Vec<EngineBlockPath>],
    i: usize,
) -> Vec<Placed<'a>> {
    let blocks = pages[i].blocks.iter();
    blocks.zip(paths.get(i).into_iter().flatten()).collect()
}

/// A block that has text on a page, where it is in the document, and its last
/// row there.
type LastPlace<'a> = (&'a EngineBlockPath, u32);

/// Where the text of the blocks `placed` on a page ends. `None` for a page
/// without text, or with the copies of heading rows alone.
fn last_place<'a>(placed: &[Placed<'a>]) -> Option<LastPlace<'a>> {
    let row = |block: &LayoutBlock| match block {
        LayoutBlock::Table(t) => t.own_rows().last().map(|r| r.source_row),
        LayoutBlock::Paragraph(_) => Some(0),
    };
    let places = placed.iter().rev();
    places
        .filter_map(|(block, path)| Some((*path, row(block)?)))
        .next()
}

/// The last text of the pages `facts` are of.
fn last_text<'a>(
    facts: &[PageFacts],
    pages: &'a [PageBox],
    paths: &'a [Vec<EngineBlockPath>],
) -> Option<LastPlace<'a>> {
    let own = (0..facts.len()).rev();
    own.map(|i| placed_on(pages, paths, i))
        .find_map(|placed| last_place(&placed))
}

/// What goes on from `last` on a page with the blocks `page`.
fn goes_on(last: Option<LastPlace<'_>>, page: &[Placed<'_>]) -> GoesOn {
    let Some((path, cut)) = last else {
        return GoesOn::default();
    };
    /* A page of several columns has several parts of it. */
    let parts = page.iter().take_while(|(_, p)| *p == path);
    let mut out = GoesOn::default();
    let mut found = false;
    for (block, _) in parts {
        let (text, tied) = match block {
            LayoutBlock::Paragraph(_) => (Some(0), Some(0)),
            LayoutBlock::Table(t) => {
                let Some(first) = t.own_rows().next() else {
                    /* Copies of heading rows alone: what reached the page
                    reaches the next one. */
                    out.tied.get_or_insert(0);
                    continue;
                };
                let merged = first.cells.iter().filter_map(|c| c.content_of);
                let rows = merged.map(|(row, _)| row);
                (rows_shown(t).min(), rows.chain([first.source_row]).min())
            }
        };
        let from_above = |row: &u32| *row <= cut;
        out.text = out.text.into_iter().chain(text.filter(from_above)).min();
        if !found {
            out.tied = tied.filter(from_above);
            found = true;
        }
    }
    out
}

/// The rows of a table a part of it has text of: its own, and in front of them
/// those of the merged cells that go on in the first of them.
fn rows_shown(t: &TableBox) -> impl Iterator<Item = u32> {
    let first = t.own_rows().next();
    let goes_on = first
        .into_iter()
        .flat_map(|r| r.cells.iter())
        .filter(|c| !c.content.is_empty())
        .filter_map(|c| Some(c.content_of?.0));
    goes_on.chain(t.own_rows().map(|r| r.source_row))
}

fn place_of(path: &BridgeBlockPath) -> Option<Place> {
    let Some(&BridgePathStep::Block { idx }) = path.steps.first() else {
        return None;
    };
    let row = match path.steps.get(1) {
        Some(&BridgePathStep::Cell { row, .. }) => Some(row),
        _ => None,
    };
    Some((idx, row))
}

/// Finds the pages of a place without a look at each of them, and where they
/// stand.
#[derive(Default)]
pub(super) struct PageOrder {
    /// Per page: one past the last block on it or in front of it.
    done: Vec<u32>,
    /// Per page: the first block on it or behind it.
    ahead: Vec<u32>,
    tops: Vec<f32>,
}

impl PageOrder {
    /// All pages that may hold a line of the blocks from `first` to `last`.
    fn pages_for(&self, first: u32, last: u32) -> Range<usize> {
        let start = self.done.partition_point(|&done| done <= first);
        let end = self.ahead.partition_point(|&ahead| ahead <= last);
        start..end.max(start)
    }

    /// The top edge of page `i`, from the document's.
    pub(super) fn top_of(&self, i: usize) -> f32 {
        self.tops.get(i).copied().unwrap_or_default()
    }
}

impl LayoutSnapshot {
    /// Whether page `i` has a line from `from` to `to`.
    fn holds(&self, i: usize, from: Place, to: Place) -> bool {
        let Some((first, last)) = self.facts[i].blocks else {
            return false;
        };
        if last < from.0 || to.0 < first {
            return false;
        }
        let blocks = self.pages[i].blocks.iter().zip(&self.page_paths[i]);
        blocks
            .filter_map(|(shown, path)| Some((shown, lazy_nav::top_block_of(path)?)))
            .filter(|&(_, block)| from.0 <= block && block <= to.0)
            .any(|(shown, block)| match shown {
                LayoutBlock::Paragraph(_) => true,
                LayoutBlock::Table(t) => {
                    let least = from.1.filter(|_| block == from.0).unwrap_or(0);
                    let most = to.1.filter(|_| block == to.0).unwrap_or(u32::MAX);
                    rows_shown(t).any(|row| least <= row && row <= most)
                }
            })
    }

    /// The pages the lines from `start` to `end` are on. `None` when there are
    /// none.
    pub(super) fn pages_of(
        &self,
        start: &BridgeBlockPath,
        end: &BridgeBlockPath,
    ) -> Option<Range<usize>> {
        self.pages_between(&self.order(0.0), start, end)
    }

    /// [`Self::pages_of`] for one place of many.
    pub(super) fn pages_between(
        &self,
        order: &PageOrder,
        start: &BridgeBlockPath,
        end: &BridgeBlockPath,
    ) -> Option<Range<usize>> {
        let (from, to) = (place_of(start)?, place_of(end)?);
        let mut pages = order.pages_for(from.0, to.0);
        let first = pages.find(|&i| self.holds(i, from, to))?;
        let last = pages
            .rev()
            .find(|&i| self.holds(i, from, to))
            .unwrap_or(first);
        Some(first..last + 1)
    }

    /// The order the pages stand in, `gap` apart.
    pub(super) fn order(&self, gap: f32) -> PageOrder {
        let mut order = PageOrder::default();
        let (mut done, mut top) = (0, 0.0);
        for (page, facts) in self.pages.iter().zip(&self.facts) {
            done = facts.blocks.map_or(done, |(_, last)| done.max(last + 1));
            order.done.push(done);
            order.tops.push(top);
            top += page.size.height + gap;
        }
        let mut ahead = u32::MAX;
        let from_the_end = self.facts.iter().rev().map(|facts| {
            ahead = facts.blocks.map_or(ahead, |(first, _)| ahead.min(first));
            ahead
        });
        order.ahead = from_the_end.collect();
        order.ahead.reverse();
        order
    }

    /// The first top-level block with a line on one of `pages`.
    pub(super) fn first_block_on(&self, pages: Range<usize>) -> Option<u32> {
        let blocks = self.facts[pages].iter().filter_map(|f| f.blocks);
        blocks.map(|(first, _)| first).min()
    }

    /// The first page the paragraph at `path`, or its table row, is on.
    pub(super) fn first_page_at(&self, path: &BridgeBlockPath) -> Option<usize> {
        self.first_page_of(place_of(path)?)
    }

    fn first_page_of(&self, at: Place) -> Option<usize> {
        (0..self.pages.len()).find(|&i| self.holds(i, at, at))
    }

    /// The pages the paragraph at `path` is on.
    pub(super) fn pages_at(&self, path: &BridgeBlockPath) -> Option<Range<usize>> {
        let first = self.first_page_at(path)?;
        Some(self.whole(first..first + 1))
    }

    /// `pages` and the ones around them that hold the rest of a paragraph, of a
    /// table row or of a merged cell on them.
    pub(super) fn whole(&self, pages: Range<usize>) -> Range<usize> {
        let (mut start, mut end) = (pages.start, pages.end);
        for i in pages.clone() {
            let facts = &self.facts[i];
            if let (Some((block, _)), Some(row)) = (facts.blocks, facts.goes_on.text)
                && let Some(first) = self.first_page_of((block, Some(row)))
            {
                start = start.min(first);
            }
        }
        let placed = |i| placed_on(&self.pages, &self.page_paths, i);
        let ends = pages.rev().find_map(|i| last_place(&placed(i)));
        let Some((path, last)) = ends else {
            return start..end;
        };
        let block = lazy_nav::top_block_of(path);
        for (i, facts) in self.facts.iter().enumerate().skip(end) {
            /* A page without text is no end of anything. */
            let Some((first, _)) = facts.blocks else {
                continue;
            };
            let of_these = |row: u32| Some(first) == block && row <= last;
            if !facts.goes_on.tied.is_some_and(of_these) {
                break;
            }
            if facts.goes_on.text.is_some_and(of_these) {
                end = i + 1;
            }
        }
        start..end
    }

    /// Where the lines of every page lie, from the document's top edge;
    /// `gap` is the room between two pages.
    pub(super) fn reaches(&self, gap: f32) -> impl Iterator<Item = (f32, f32)> {
        let mut top = 0.0_f32;
        self.pages
            .iter()
            .zip(&self.facts)
            .map(move |(page, facts)| {
                let here = top;
                top += page.size.height + gap;
                (here + facts.reach.0, here + facts.reach.1)
            })
    }
}
