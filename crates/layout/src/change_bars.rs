//! Issue #47 — the bars in the margin beside changed lines.
//!
//! Which lines changed says [`crate::ReviewMarks::changed`] on each
//! paragraph's box, so the body, table cells, headers, footers, notes and text
//! boxes all have bars by the one walk below. A pure function of the laid-out
//! page, like its border and its line numbers ([`crate::decor`]): the engine
//! says how they look once the pages are final, both painters ask for them.
//!
//! Lines that changed one after the other share a bar, whatever the spacing
//! between them; an unchanged line parts it. A bar stands beside the column of
//! text, never beside a cell or a text box: whoever looks down the margin sees
//! every change of the page.

use crate::boxes::{FloatBox, LayoutBlock, PageBox, ParagraphBox, TableBox, TableCellBox};

/// How far from the text a bar stands, in points.
const DISTANCE_PT: f32 = 24.0;

/// How far a bar keeps from line numbers, in points.
const CLEAR_PT: f32 = 6.0;

/// The bars of one page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChangeBars {
    pub color: [u8; 4],
    /// `(x, y, width, height)`, page-relative.
    pub bars: Vec<(f32, f32, f32, f32)>,
}

/// How the bars of a page look.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChangeBarStyle {
    pub color: [u8; 4],
    /// Points.
    pub width: f32,
    /// Right of the text, not left of it.
    pub right: bool,
}

/// What a page knows of its bars ([`crate::PageDecor`]): how they look, once it
/// has a changed line. Where they stand is looked up by whoever shows the page
/// ([`PageBox::change_bars`]).
///
/// It makes no page another one: the first change of a document gives it to all
/// of them, and those without a changed line are what they were. Whether two
/// pages show the same bars says [`PageBox::same_change_bars`].
#[derive(Debug, Clone, Copy, Default)]
pub struct ChangeBarLook(Option<ChangeBarStyle>);

impl PartialEq for ChangeBarLook {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Let `page` show the bars of its changed lines.
pub fn mark_changed_lines(page: &mut PageBox, style: ChangeBarStyle) {
    page.decor.change_bars = ChangeBarLook(Some(style));
}

impl PageBox {
    /// The bars of the page, to paint them or to find the one that was
    /// clicked. Reads every line of it, those of its header and footer too: not
    /// to be asked of all pages on the way of a key (issue #1389).
    pub fn change_bars(&self) -> ChangeBars {
        let Some(style) = self.decor.change_bars.0 else {
            return ChangeBars::default();
        };
        let width = style.width * self.scale;
        let mut bars = Vec::new();
        for (band, lines) in flows(self) {
            let x = beside(self, band, style.right, width);
            let rects = lines.bars().into_iter();
            bars.extend(rects.map(|(top, bottom)| (x, top, width, bottom - top)));
        }
        /* No bars are the same in every look. */
        if bars.is_empty() {
            return ChangeBars::default();
        }
        ChangeBars {
            color: style.color,
            bars,
        }
    }

    /// Whether `other`, a page with the same lines, shows the same bars. The
    /// lines are read only where the bars would look different.
    pub fn same_change_bars(&self, other: &Self) -> bool {
        let [a, b] = [self, other].map(|page| page.decor.change_bars.0);
        a == b || self.change_bars() == other.change_bars()
    }
}

/// Something changed at the end of the page's text that is no part of any
/// paragraph: the section that ends there (issue #967).
pub fn mark_end(page: &mut PageBox) {
    fn last(block: &mut LayoutBlock) -> Option<&mut ParagraphBox> {
        match block {
            LayoutBlock::Paragraph(p) => Some(p),
            LayoutBlock::Table(t) => {
                let cell = t.rows.last_mut()?.cells.last_mut()?;
                last(cell.content.last_mut()?)
            }
        }
    }
    const END: (u32, u32) = (u32::MAX - 1, u32::MAX - 1);
    if let Some(p) = page.blocks.last_mut().and_then(last) {
        let marks = p.review_mark.get_or_insert_default();
        if !marks.changed.contains(&END) {
            marks.changed.push(END);
        }
    }
}

/// The flows of `page` with the band each stands in: the lines of one are
/// above each other.
fn flows(page: &PageBox) -> Vec<(engine::ColumnBand, Lines)> {
    let mut flows: Vec<(engine::ColumnBand, Lines)> = Vec::new();
    for (i, block) in page.blocks.iter().enumerate() {
        let band = page.column_band_of(i);
        let at = flows.iter().position(|(b, _)| b.x == band.x);
        let at = at.unwrap_or_else(|| {
            flows.push((band, Lines::default()));
            flows.len() - 1
        });
        flows[at].1.block(block, page.margins.top, f32::MAX, false);
    }
    let whole = engine::ColumnBand {
        x: 0.0,
        width: page.size.width - page.margins.left - page.margins.right,
    };
    let mut story = |blocks: &[LayoutBlock], top: f32, band: engine::ColumnBand| {
        let mut lines = Lines::default();
        for block in blocks {
            lines.block(block, top, f32::MAX, false);
        }
        flows.push((band, lines));
    };
    if let Some(hf) = &page.header {
        story(&hf.blocks, page.header_band_top(), whole);
    }
    if let Some(hf) = &page.footer {
        story(&hf.blocks, page.footer_band_top(), whole);
    }
    for band in [&page.endnotes, &page.footnotes] {
        for note in &band.entries {
            let column = engine::ColumnBand {
                x: note.origin.x,
                width: note.width,
            };
            story(&note.blocks, band.y + note.origin.y, column);
        }
    }
    for float in &page.floats {
        let mut lines = Lines::default();
        lines.float(float, 0.0, f32::MAX);
        flows.push((whole, lines));
    }
    flows
}

/// Where the bar of `band` begins: [`DISTANCE_PT`] from its text, but no
/// further than half the way to the next column or to the page's edge. Where
/// line numbers stand it is outside of them.
fn beside(page: &PageBox, band: engine::ColumnBand, right: bool, width: f32) -> f32 {
    let left = page.margins.left;
    let (from, to) = (left + band.x, left + band.right());
    let regions = page.decor.columns.iter().chain(&page.footnotes.columns);
    let columns = regions.flat_map(|region| region.layout.bands());
    let room = if right {
        let others = columns.map(|c| left + c.x).filter(|&x| x >= to);
        others.fold(page.size.width, f32::min) - to
    } else {
        let others = columns.map(|c| left + c.right()).filter(|&x| x <= from);
        from - others.fold(0.0, f32::max)
    };
    let numbers = page.decor.line_numbers.iter();
    let reach = numbers
        .map(|n| match right {
            true => n.line.origin.x + n.line.width - to,
            false => from - n.line.origin.x,
        })
        .filter(|reach| (0.0..=room).contains(reach))
        .map(|reach| reach + CLEAR_PT * page.scale)
        .fold(0.0, f32::max);
    let away = (DISTANCE_PT * page.scale).min(room / 2.0).max(reach);
    let middle = if right { to + away } else { from - away };
    (middle - width / 2.0).clamp(0.0, (page.size.width - width).max(0.0))
}

/// Every line of a flow: its top, its bottom, whether it changed.
#[derive(Default)]
struct Lines(Vec<(f32, f32, bool)>);

impl Lines {
    /// The lines of `block`, which stands in a container whose content begins
    /// at `top` and shows nothing below `limit`; `changed`: every one of them
    /// changed.
    fn block(&mut self, block: &LayoutBlock, top: f32, limit: f32, changed: bool) {
        match block {
            LayoutBlock::Paragraph(p) => self.paragraph(p, top + p.origin.y, limit, changed),
            LayoutBlock::Table(t) => self.table(t, top + t.origin.y, limit, changed),
        }
    }

    fn paragraph(&mut self, p: &ParagraphBox, top: f32, limit: f32, changed: bool) {
        let places = p.review_mark.as_ref().map_or(&[][..], |m| &m.changed);
        for (i, line) in p.lines.iter().enumerate() {
            /* A line reaches up to the next one, the last one as far as the
            places its box was given ([`crate::ReviewMarks`]). */
            let from = if i == 0 { 0 } else { line.source_start };
            let to = p.lines.get(i + 1).map_or(u32::MAX, |l| l.source_start);
            let touched = places.iter().any(|&(a, b)| match a == b {
                true => from <= a && a < to,
                false => a < to && b > from,
            });
            let y = top + line.origin.y;
            if y < limit {
                let bottom = (y + line.height).min(limit);
                self.0.push((y, bottom, changed || touched));
            }
        }
    }

    fn table(&mut self, t: &TableBox, top: f32, limit: f32, changed: bool) {
        for row in &t.rows {
            let y = top + row.origin.y;
            let limit = match row.exact_height {
                true => limit.min(y + row.size.height),
                false => limit,
            };
            /* The cell its merge starts in has the text. */
            let merged = |c: &&TableCellBox| c.v_merge != engine::VMergeRole::Continue;
            for cell in row.cells.iter().filter(merged) {
                let top = y + cell.origin.y + cell.padding_top;
                if let Some(turn) = cell.turn {
                    /* Issue #1061 — turned lines stand beside each other: all
                    of them are one line of the page. */
                    let mut own = Lines::default();
                    for block in &cell.content {
                        own.block(block, 0.0, f32::INFINITY, changed || row.changed);
                    }
                    let any = own.0.iter().any(|l| l.2);
                    let bottom = (top + turn.length).min(limit);
                    if top < limit {
                        self.0.push((top, bottom, any));
                    }
                    continue;
                }
                for block in &cell.content {
                    self.block(block, top, limit, changed || row.changed);
                }
            }
        }
    }

    /// The lines of a text box, placed from `top` on, and of the boxes in it.
    fn float(&mut self, float: &FloatBox, top: f32, limit: f32) {
        let (Some(tb), Some((at, size)), false) =
            (&float.text_box, float.text_box_content_rect(), float.hidden)
        else {
            return;
        };
        let top = top + at.y;
        let limit = limit.min(top + size.height);
        for block in &tb.blocks {
            self.block(block, top, limit, false);
        }
        for inner in &tb.floats {
            self.float(inner, top, limit);
        }
    }

    /// `(top, bottom)` of each run of changed lines.
    fn bars(mut self) -> Vec<(f32, f32)> {
        engine::sort::by(&mut self.0, |a, b| a.0.total_cmp(&b.0));
        let mut out: Vec<(f32, f32)> = Vec::new();
        let mut parted = true;
        for (top, bottom, changed) in self.0 {
            let last = out.last_mut();
            if !changed {
                /* A line beside the bar's own (another cell, the other side
                of a float) does not part it. */
                parted |= last.is_none_or(|bar| top >= bar.1);
            } else if let Some(bar) = last.filter(|_| !parted) {
                bar.1 = bar.1.max(bottom);
            } else {
                out.push((top, bottom));
                parted = false;
            }
        }
        out
    }
}

#[cfg(test)]
#[path = "change_bars_tests.rs"]
mod tests;
