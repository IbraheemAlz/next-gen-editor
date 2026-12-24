//! Which block of the document each block on a page comes from.
//!
//! The paginator cuts blocks, moves them (a keep-with-next chain goes to the
//! next page with its follower, issue #95) and sets them again (balanced
//! columns, issue #1056). What stays with every piece is the id of its
//! paragraphs, handed out in document order: a table's are the ones of its
//! cells. So the paths are read off the finished pages, never predicted while
//! the blocks are pushed.

use layout::{LayoutBlock, PageBox, ParagraphBox};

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

    /// Give `paths` an entry for each of `pages` that has none yet.
    pub(crate) fn follow(&self, pages: &[PageBox], paths: &mut Vec<Vec<EngineBlockPath>>) {
        let more = pages.get(paths.len()..).unwrap_or_default();
        paths.extend(self.of_pages(more));
    }

    /// Issue #922 — what of it `blocks`, the page being filled, needs.
    pub(crate) fn of_blocks(&self, blocks: &[LayoutBlock]) -> Self {
        let starts = first_id(blocks).map_or(&[][..], |id| {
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
            if let Some(id) = first_id(std::slice::from_ref(b)) {
                let after = self.starts.partition_point(|&(first, _)| first <= id);
                if let Some(&(_, block)) = self.starts[..after].last() {
                    at = block;
                }
            }
            EngineBlockPath::top(at)
        };
        pages
            .iter()
            .map(|page| page.blocks.iter().map(&mut path_of).collect())
            .collect()
    }
}

/// The id of the first paragraph in `blocks`, at any depth.
fn first_id(blocks: &[LayoutBlock]) -> Option<u32> {
    blocks.iter().find_map(|b| match b {
        LayoutBlock::Paragraph(p) => {
            (p.source_paragraph_id != ParagraphBox::NO_SOURCE_ID).then_some(p.source_paragraph_id)
        }
        LayoutBlock::Table(t) => t.rows.iter().find_map(|row| {
            let mut cells = row.cells.iter();
            let in_row = cells.find_map(|cell| first_id(&cell.content))?;
            Some(row.first_paragraph + in_row)
        }),
    })
}
