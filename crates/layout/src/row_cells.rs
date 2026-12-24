//! Issue #1071 — the cells of a laid-out table row, shared between everybody
//! who holds the row.
//!
//! A key typed in a table of thousands of rows changes one of them. The
//! others stand in the last layout, on a page and in the layout being made:
//! they are shared like the glyphs of a line ([`crate::LineRuns`]), and copied
//! by the one who changes them (a row cut at a page end, a field's value).
//!
//! What a walk over all rows asks of each before it goes into its cells is
//! kept with them ([`RowFacts`]).

use crate::boxes::{LayoutBlock, ParagraphBox, TableCellBox};
use engine::VMergeRole;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, OnceLock};

/// A `Vec<TableCellBox>` that is cheap to clone. Writing through it copies
/// the cells first when someone else holds them too: a pass over a whole
/// table looks before it writes.
#[derive(Debug, Clone, Default)]
pub struct RowCells(Arc<Cells>);

#[derive(Debug, Clone, Default)]
struct Cells {
    cells: Vec<TableCellBox>,
    facts: OnceLock<RowFacts>,
}

/// What the cells of a row hold, found once.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RowFacts {
    /// The lines of their paragraphs, those of a cell that goes on a vertical
    /// merge left out.
    pub lines: u64,
    /// A vertical merge starts in the row, or goes on into it.
    pub starts_merge: bool,
    pub continues_merge: bool,
    /// The text refers to a note, itself or in a text box.
    pub notes: bool,
    /// The text holds a floating object.
    pub floats: bool,
    pub fields: bool,
    /// How far up and down the cells and their lines reach, from the top of
    /// the row.
    pub reach: Reach,
}

impl RowFacts {
    fn of(cells: &[TableCellBox]) -> Self {
        let mut facts = Self::default();
        for cell in cells {
            facts.starts_merge |= cell.v_merge == VMergeRole::Restart;
            facts.continues_merge |= cell.v_merge == VMergeRole::Continue;
            let (top, bottom) = (cell.origin.y, cell.origin.y + cell.size.height);
            facts.reach.add(top, bottom);
            for block in &cell.content {
                if cell.turn.is_some() {
                    /* Issue #1061 — its lines run along the cell. */
                    let (at, size) = (block.origin(), block.size());
                    let [_, y0, _, y1] = cell.content_transform().map_rect([
                        at.x,
                        at.y,
                        at.x + size.width,
                        at.y + size.height,
                    ]);
                    facts.reach.add(y0, y1);
                } else {
                    facts.reach.take(block, top + cell.padding_top);
                }
            }
        }
        facts.read(cells, true);
        facts
    }

    fn read(&mut self, cells: &[TableCellBox], shown: bool) {
        for cell in cells {
            let shown = shown && cell.v_merge != VMergeRole::Continue;
            for block in &cell.content {
                match block {
                    LayoutBlock::Paragraph(p) => self.read_text(p, shown),
                    LayoutBlock::Table(t) => {
                        t.rows.iter().for_each(|row| self.read(&row.cells, shown));
                    }
                }
            }
        }
    }

    fn read_text(&mut self, p: &ParagraphBox, shown: bool) {
        self.fields |= !p.fields.is_empty();
        if !shown {
            return;
        }
        self.lines += p.lines.len() as u64;
        for glyph in p.lines.iter().flat_map(|l| &l.runs).flat_map(|r| &r.glyphs) {
            self.floats |= glyph.float.is_some();
            self.notes |= glyph.inline_note_anchor.is_some() || glyph.float.is_some();
        }
    }
}

/// The depths between which some blocks and their lines lie, and the space
/// the lines answer a click in: never less than what the walk over the lines
/// makes of them (engine-wasm `document_geometry`).
#[derive(Debug, Clone, PartialEq)]
pub struct Reach {
    pub top: f32,
    pub bottom: f32,
}

impl Default for Reach {
    fn default() -> Self {
        Self {
            top: f32::INFINITY,
            bottom: f32::NEG_INFINITY,
        }
    }
}

impl Reach {
    fn add(&mut self, top: f32, bottom: f32) {
        self.top = self.top.min(top);
        self.bottom = self.bottom.max(bottom);
    }

    /// `block`, stacked from `y`.
    pub fn take(&mut self, block: &LayoutBlock, y: f32) {
        /// The walk adds the same numbers up in another order.
        const ROUNDING: f32 = 0.1;
        let y = y + block.origin().y;
        match block {
            LayoutBlock::Paragraph(p) => {
                let space = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
                self.add(
                    y - space(p.flow.space_before),
                    y + p.size.height + space(p.flow.space_after),
                );
                for line in &p.lines {
                    let top = y + line.origin.y;
                    self.add(top, top + line.height);
                }
            }
            LayoutBlock::Table(t) => {
                for row in &t.rows {
                    let (y, own) = (y + row.origin.y, &row.cells.facts().reach);
                    self.add(y + own.top - ROUNDING, y + own.bottom + ROUNDING);
                }
            }
        }
    }
}

impl RowCells {
    /// Whether the two are the very same cells, not merely equal ones.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn facts(&self) -> &RowFacts {
        self.0.facts.get_or_init(|| RowFacts::of(&self.0.cells))
    }

    /// Move the cells and their lines sideways: `change` touches nothing that
    /// [`RowFacts`] speak of.
    pub fn shift(&mut self, change: impl FnMut(&mut TableCellBox)) {
        Arc::make_mut(&mut self.0).cells.iter_mut().for_each(change);
        debug_assert_eq!(*self.facts(), RowFacts::of(self));
    }
}

/// The same cells, or cells that are equal box by box.
impl PartialEq for RowCells {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other) || self.0.cells == other.0.cells
    }
}

impl Deref for RowCells {
    type Target = Vec<TableCellBox>;
    fn deref(&self) -> &Vec<TableCellBox> {
        &self.0.cells
    }
}

impl DerefMut for RowCells {
    fn deref_mut(&mut self) -> &mut Vec<TableCellBox> {
        let own = Arc::make_mut(&mut self.0);
        own.facts.take();
        &mut own.cells
    }
}

impl From<Vec<TableCellBox>> for RowCells {
    fn from(cells: Vec<TableCellBox>) -> Self {
        Self(Arc::new(Cells {
            cells,
            facts: OnceLock::new(),
        }))
    }
}

impl FromIterator<TableCellBox> for RowCells {
    fn from_iter<I: IntoIterator<Item = TableCellBox>>(cells: I) -> Self {
        cells.into_iter().collect::<Vec<_>>().into()
    }
}

impl<'a> IntoIterator for &'a RowCells {
    type Item = &'a TableCellBox;
    type IntoIter = std::slice::Iter<'a, TableCellBox>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.cells.iter()
    }
}

impl<'a> IntoIterator for &'a mut RowCells {
    type Item = &'a mut TableCellBox;
    type IntoIter = std::slice::IterMut<'a, TableCellBox>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}
