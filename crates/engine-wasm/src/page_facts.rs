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
    blocks: Option<(u32, u32)>,
    /// How the page opens.
    opens: Opening,
    /// The first row above the page's own ones that has text here: a cell
    /// merged over rows goes on beside the later ones (issue #1053).
    merged_from: Option<(u32, u32)>,
    /// The page's body lines, and the space they answer a click in, lie
    /// between these depths, counted from the page's top edge.
    reach: (f32, f32),
    /// A picture of the body, or whatever else is selected like one, stands on
    /// the page: in a line, beside the text or in a text box.
    pub(super) pictures: bool,
    /// Issue #602 — what of its header's and footer's drawings is in the body.
    band_drawings: Vec<layout::BandDrawing>,
}

/// What the first text of a page has to do with the last one of the page in
/// front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opening {
    Fresh,
    /// It is the rest of it: of one paragraph, or of one row of a table.
    GoesOn,
    /// And it is all the page has.
    GoesThrough,
    /// The page has the header rows of the table and nothing else: the row in
    /// front of it may go on behind it.
    OnlyHeaders,
}

impl Opening {
    /// Whether the text in front of the page can go on behind it.
    fn passes(self) -> bool {
        matches!(self, Self::GoesThrough | Self::OnlyHeaders)
    }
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

    /// What they say, whatever the page is called.
    #[cfg(test)]
    pub(super) fn unnamed(&self) -> Self {
        Self {
            stamp: 0,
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
        let opens = opening(above, &placed);
        if opens != Opening::OnlyHeaders {
            above = placed.last().copied().or(above);
        }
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
            opens,
            merged_from: placed.iter().filter_map(merged_from).min(),
            reach: (reach.top, reach.bottom),
            pictures: holds_pictures(page),
            band_drawings: page.band_drawings(),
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
            page.merged_from = page.merged_from.map(|(b, row)| (moved(b), row));
        }
        if seam {
            let placed = placed_on(pages, paths, facts.len());
            page.opens = opening(above, &placed);
            if page.opens != Opening::OnlyHeaders && !placed.is_empty() {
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

/// [`PageFacts::merged_from`] of one table: its block and the row.
fn merged_from(&(block, path): &Placed<'_>) -> Option<(u32, u32)> {
    let LayoutBlock::Table(table) = block else {
        return None;
    };
    let cells = table.rows.iter().flat_map(|r| &r.cells);
    let row = cells.filter_map(|c| c.content_of).map(|(row, _)| row).min();
    lazy_nav::top_block_of(path).zip(row)
}

/// The last text of the pages `facts` are of.
fn last_text<'a>(
    facts: &[PageFacts],
    pages: &'a [PageBox],
    paths: &'a [Vec<EngineBlockPath>],
) -> Option<Placed<'a>> {
    let own = facts.iter().enumerate().rev();
    own.filter(|(_, f)| f.opens != Opening::OnlyHeaders)
        .find_map(|(i, _)| placed_on(pages, paths, i).last().copied())
}

/// How a page with the blocks `page` opens behind `last`.
fn opening(last: Option<Placed<'_>>, page: &[Placed<'_>]) -> Opening {
    let Some(last) = last else {
        return Opening::Fresh;
    };
    /* The row the page in front ends in; a paragraph counts as one row. */
    let cut = match last.0 {
        LayoutBlock::Table(t) => t.rows.last().map_or(0, |r| r.source_row),
        LayoutBlock::Paragraph(_) => 0,
    };
    /* The rows of a part of it, repeated header rows left out. */
    let rows = |block: &LayoutBlock| match block {
        LayoutBlock::Table(t) => {
            let own = t.rows.iter().map(|r| r.source_row).filter(|&r| r >= cut);
            own.clone().min().zip(own.max())
        }
        LayoutBlock::Paragraph(_) => Some((cut, cut)),
    };
    /* A page of several columns has several parts. */
    let parts: Vec<_> = page
        .iter()
        .take_while(|(_, path)| *path == last.1)
        .map(|(block, _)| rows(block))
        .collect();
    let whole_page = !parts.is_empty() && parts.len() == page.len();
    let own_rows = || parts.iter().flatten();
    match own_rows().next() {
        Some(&(first, _)) if first == cut => {
            if whole_page && own_rows().all(|&(_, last)| last == cut) {
                Opening::GoesThrough
            } else {
                Opening::GoesOn
            }
        }
        None if whole_page => Opening::OnlyHeaders,
        _ => Opening::Fresh,
    }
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
                    t.rows
                        .iter()
                        .any(|r| least <= r.source_row && r.source_row <= most)
                }
            })
    }

    /// The pages the lines from `start` to `end` are on: every page a repeated
    /// table header row among them is on too. `None` when there are none.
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
        let at = place_of(path)?;
        (0..self.pages.len()).find(|&i| self.holds(i, at, at))
    }

    /// The pages the paragraph at `path` is on, the first time it is shown: a
    /// caret is never drawn in a repeated table header row.
    pub(super) fn pages_at(&self, path: &BridgeBlockPath) -> Option<Range<usize>> {
        let first = self.first_page_at(path)?;
        Some(self.whole(first..first + 1))
    }

    /// `pages` and the ones around them that hold the rest of a paragraph or
    /// of a table row on them, a merged cell's text beside later rows too.
    pub(super) fn whole(&self, mut pages: Range<usize>) -> Range<usize> {
        let merged = |i: usize| {
            let (block, row) = self.facts.get(i)?.merged_from?;
            Some((block, Some(row)))
        };
        loop {
            pages = self.whole_rows(pages);
            let above = pages.clone().filter_map(merged).min();
            let above = above.and_then(|row| (0..pages.start).find(|&i| self.holds(i, row, row)));
            let behind =
                merged(pages.end).is_some_and(|row| pages.clone().any(|i| self.holds(i, row, row)));
            if above.is_none() && !behind {
                return pages;
            }
            pages = above.unwrap_or(pages.start)..pages.end + usize::from(behind);
        }
    }

    /// [`Self::whole`] but for merged cells.
    fn whole_rows(&self, pages: Range<usize>) -> Range<usize> {
        let (mut start, mut end) = (pages.start, pages.end);
        let text = |i: &usize| self.facts[*i].blocks.is_some();
        if let Some(mut at) = (start..end).find(text) {
            while self.facts[at].opens != Opening::Fresh
                && let Some(above) = (0..at).rev().find(text)
            {
                start = start.min(above);
                if !self.facts[above].opens.passes() {
                    break;
                }
                at = above;
            }
        }
        while let Some(next) = (end..self.pages.len()).find(text)
            && self.facts[next].opens != Opening::Fresh
        {
            end = next + 1;
            if !self.facts[next].opens.passes() {
                break;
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
