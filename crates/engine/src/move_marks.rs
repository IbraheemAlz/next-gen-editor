//! Issue #302 — the marks of a moved passage that stand between two blocks
//! (`<w:moveFromRangeStart/>` in front of a moved paragraph). The block beside
//! them keeps them ([`BodyPassthrough`]), at any depth of tables.

use crate::nesting::MAX_TABLE_NESTING;
use crate::{Block, BodyFragment, BodyPassthrough, DocumentTree, TableRow};

fn around(block: &Block) -> Option<&BodyPassthrough> {
    match block {
        Block::Paragraph(p) => p.body_xml.as_deref(),
        Block::Table(t) => t.body_xml.as_deref(),
    }
}

fn blocks_of(row: &TableRow) -> impl Iterator<Item = &Block> {
    row.cells.iter().flat_map(|c| c.blocks.iter())
}

/// Every piece of markup beside `block` and the blocks inside it.
fn visit(block: &Block, depth: u32, see: &mut dyn FnMut(&[u8])) {
    for f in around(block)
        .iter()
        .flat_map(|b| b.before.iter().chain(&b.after))
    {
        if let BodyFragment::Verbatim { xml } = f {
            see(xml);
        }
    }
    if let Block::Table(t) = block
        && depth < MAX_TABLE_NESTING
    {
        for inner in t.rows.iter().flat_map(blocks_of) {
            visit(inner, depth + 1, see);
        }
    }
}

fn holds(block: &Block, depth: u32, goes: &dyn Fn(&[u8]) -> bool) -> bool {
    let mut found = false;
    visit(block, depth, &mut |xml| found |= goes(xml));
    found
}

fn drop_in(block: &mut Block, depth: u32, goes: &dyn Fn(&[u8]) -> bool) {
    let around = match block {
        Block::Paragraph(p) => &mut p.body_xml,
        Block::Table(t) => &mut t.body_xml,
    };
    if let Some(b) = around.as_deref_mut() {
        let stays = |f: &BodyFragment| !matches!(f, BodyFragment::Verbatim { xml } if goes(xml));
        b.before.retain(stays);
        b.after.retain(stays);
        if b.is_empty() {
            *around = None;
        }
    }
    let Block::Table(t) = block else {
        return;
    };
    for k in 0..t.rows.len() {
        let inside = depth < MAX_TABLE_NESTING
            && t.rows
                .get(k)
                .is_some_and(|row| blocks_of(row).any(|b| holds(b, depth + 1, goes)));
        if !inside {
            continue;
        }
        t.dirty = true;
        if let Some(row) = t.rows.get_mut(k) {
            for b in row.cells.iter_mut().flat_map(|c| c.blocks.iter_mut()) {
                drop_in(b, depth + 1, goes);
            }
        }
    }
}

impl DocumentTree {
    /// Every piece of markup that stands between two blocks.
    pub(crate) fn markup_between_blocks(&self, see: &mut dyn FnMut(&[u8])) {
        for block in self.blocks.iter() {
            visit(block, 0, see);
        }
    }

    /// Take out the pieces of it that `goes` names; a block without one is
    /// not touched.
    pub(crate) fn drop_between_blocks(&mut self, goes: &dyn Fn(&[u8]) -> bool) {
        for k in 0..self.blocks.len() {
            if self.blocks.get(k).is_some_and(|b| holds(b, 0, goes))
                && let Some(block) = self.blocks.get_mut(k)
            {
                drop_in(block, 0, goes);
            }
        }
    }
}
