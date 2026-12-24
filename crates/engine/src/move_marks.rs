//! Issue #302 — the marks of a moved passage that stand between two blocks
//! (`<w:moveFromRangeStart/>` in front of a moved paragraph), and (issue
//! #1312) between two rows or two cells of a table. What stands beside them
//! keeps them ([`BodyPassthrough`](crate::BodyPassthrough)), at any depth of
//! tables.

use crate::envelope::Enveloped;
use crate::nesting::MAX_TABLE_NESTING;
use crate::{Block, BodyFragment, DocumentTree, TableRow};

/// Whether a piece of markup is one of those that go.
type Goes<'a> = &'a dyn Fn(&[u8]) -> bool;

/// The pieces of markup beside `item`: a block, a row or a cell.
fn see_beside(item: &impl Enveloped, see: &mut dyn FnMut(&[u8])) {
    let around = item.envelope().into_iter();
    for f in around.flat_map(|b| b.before.iter().chain(&b.after)) {
        if let BodyFragment::Verbatim { xml } = f {
            see(xml);
        }
    }
}

/// Every piece of markup beside `block`, and beside what is inside it.
fn visit(block: &Block, depth: u32, see: &mut dyn FnMut(&[u8])) {
    see_beside(block, see);
    if let Block::Table(t) = block
        && depth < MAX_TABLE_NESTING
    {
        t.rows.iter().for_each(|row| visit_row(row, depth, see));
    }
}

fn visit_row(row: &TableRow, depth: u32, see: &mut dyn FnMut(&[u8])) {
    see_beside(row, see);
    for cell in &row.cells {
        see_beside(cell, see);
        for inner in &cell.blocks {
            visit(inner, depth + 1, see);
        }
    }
}

/// Whether `walk` comes to one that `goes`.
fn finds(goes: Goes, walk: impl FnOnce(&mut dyn FnMut(&[u8]))) -> bool {
    let mut found = false;
    walk(&mut |xml| found |= goes(xml));
    found
}

fn drop_beside(item: &mut impl Enveloped, goes: Goes) {
    if !finds(goes, |see| see_beside(item, see)) {
        return;
    }
    let slot = item.slot();
    if let Some(b) = slot.as_deref_mut() {
        let stays = |f: &BodyFragment| !matches!(f, BodyFragment::Verbatim { xml } if goes(xml));
        b.before.retain(stays);
        b.after.retain(stays);
        if b.is_empty() {
            *slot = None;
        }
    }
}

/// Take them out from beside `block` and what is inside it; a row without one
/// is not touched.
fn drop_in(block: &mut Block, depth: u32, goes: Goes) {
    drop_beside(block, goes);
    let Block::Table(t) = block else {
        return;
    };
    if depth >= MAX_TABLE_NESTING {
        return;
    }
    for k in 0..t.rows.len() {
        let holds = |row: &TableRow| finds(goes, |see| visit_row(row, depth, see));
        if !t.rows.get(k).is_some_and(holds) {
            continue;
        }
        (t.dirty, t.source_xml) = (true, None);
        if let Some(row) = t.rows.get_mut(k) {
            drop_beside(row, goes);
            for cell in &mut row.cells {
                drop_beside(cell, goes);
                for inner in &mut cell.blocks {
                    drop_in(inner, depth + 1, goes);
                }
            }
        }
    }
}

impl DocumentTree {
    /// Every piece of markup that stands between two blocks, rows or cells.
    pub(crate) fn markup_between_blocks(&self, see: &mut dyn FnMut(&[u8])) {
        for block in self.blocks.iter() {
            visit(block, 0, see);
        }
    }

    /// Take out the pieces of it that `goes` names; a block without one is
    /// not touched.
    pub(crate) fn drop_between_blocks(&mut self, goes: &dyn Fn(&[u8]) -> bool) {
        for k in 0..self.blocks.len() {
            let holds = |b: &Block| finds(goes, |see| visit(b, 0, see));
            if self.blocks.get(k).is_some_and(holds)
                && let Some(block) = self.blocks.get_mut(k)
            {
                drop_in(block, 0, goes);
            }
        }
    }
}
