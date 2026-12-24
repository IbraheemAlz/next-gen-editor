//! Which block of the document each block on a page comes from.
//!
//! The paginator cuts blocks, moves them (a keep-with-next chain goes to the
//! next page with its follower, issue #95) and sets them again (balanced
//! columns, issue #1056). What stays with every piece is the id of its
//! paragraph, handed out in document order, and of a table the numbers of its
//! rows. So the paths are read off the finished pages, never predicted while
//! the blocks are pushed.

use layout::{LayoutBlock, PageBox, ParagraphBox, TableBox};

use crate::EngineBlockPath;

/// The top-level blocks laid out so far, by the id of their first paragraph.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct BlockPaths {
    starts: Vec<(u32, u32)>,
}

impl BlockPaths {
    /// Block `block` of the body is next; its paragraphs' ids start at `id`.
    /// Called in document order.
    pub(crate) fn begin(&mut self, id: u32, block: u32) {
        debug_assert!(self.starts.last().is_none_or(|last| last.0 <= id));
        self.starts.push((id, block));
    }

    /// The block `b` is, or is a part of.
    fn block_of(&self, b: &LayoutBlock) -> Option<u32> {
        let id = id_of(b)?;
        let after = self.starts.partition_point(|&(first, _)| first <= id);
        Some(self.starts[..after].last()?.1)
    }

    /// Give `paths` an entry for each of `pages` that has none yet.
    pub(crate) fn follow(&self, pages: &[PageBox], paths: &mut Vec<Vec<EngineBlockPath>>) {
        let more = pages.get(paths.len()..).unwrap_or_default();
        paths.extend(self.of_pages(more));
    }

    /// Issue #922 — what of it `blocks`, the page being filled, and `beside`,
    /// the tables beside its text (issue #185), need.
    pub(crate) fn of_blocks<'a>(
        &self,
        blocks: &[LayoutBlock],
        beside: impl Iterator<Item = &'a TableBox>,
    ) -> Self {
        let first = blocks.iter().find_map(id_of);
        let first = first.into_iter().chain(beside.filter_map(id_of_table));
        let starts = first.min().map_or(&[][..], |id| {
            let after = self.starts.partition_point(|&(first, _)| first <= id);
            &self.starts[after.saturating_sub(1)..]
        });
        Self {
            starts: starts.to_vec(),
        }
    }

    /// The same in a document that has so many more blocks and paragraphs in
    /// front.
    pub(crate) fn move_by(&mut self, blocks: i64, ids: i64) {
        let by = |v: u32, by: i64| (i64::from(v) + by).max(0) as u32;
        for (id, block) in &mut self.starts {
            (*id, *block) = (by(*id, ids), by(*block, blocks));
        }
    }

    /// `paths[i][j]` is the path of `pages[i].blocks[j]`. A table without a
    /// paragraph has no id: it counts as the block in front of it.
    fn of_pages(&self, pages: &[PageBox]) -> Vec<Vec<EngineBlockPath>> {
        let mut at = self.starts.first().map_or(0, |&(_, block)| block);
        let mut path_of = |b: &LayoutBlock| {
            if let Some(block) = self.block_of(b) {
                at = block;
            }
            EngineBlockPath::top(at)
        };
        pages
            .iter()
            .map(|page| page.blocks.iter().map(&mut path_of).collect())
            .collect()
    }
}

/// The id of a paragraph of the block of the document that `b`, a block on a
/// page, is or is a part of.
fn id_of(b: &LayoutBlock) -> Option<u32> {
    match b {
        LayoutBlock::Paragraph(p) => own_id(p),
        LayoutBlock::Table(t) => id_of_table(t),
    }
}

fn id_of_table(t: &TableBox) -> Option<u32> {
    let first = t.rows.first()?;
    match first.first_paragraph {
        /* The cells have the numbers of the document. */
        0 => first_in_rows(t),
        id if first.source_row == 0 => Some(id),
        /* Which paragraphs a part of a table shows says little: it may show
        none, and what goes on in it of a cell merged from above has its
        number in another row. In front of its first row is one of them. */
        id => Some(id - 1),
    }
}

fn own_id(p: &ParagraphBox) -> Option<u32> {
    (p.source_paragraph_id != ParagraphBox::NO_SOURCE_ID).then_some(p.source_paragraph_id)
}

/// The id of the first paragraph in the cells of `t`, at any depth.
fn first_in_rows(t: &TableBox) -> Option<u32> {
    let first_in = |b: &LayoutBlock| match b {
        LayoutBlock::Paragraph(p) => own_id(p),
        LayoutBlock::Table(t) => first_in_rows(t),
    };
    t.rows.iter().find_map(|row| {
        let mut blocks = row.cells.iter().flat_map(|cell| &cell.content);
        Some(row.first_paragraph + blocks.find_map(first_in)?)
    })
}
