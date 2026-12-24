//! Issue #1041 — a manual page break as Word makes one (Ctrl+Enter, measured
//! in Word for the web): the paragraph is split as Enter splits it, and a
//! paragraph of its own that holds nothing but the break goes between the two
//! halves, also when one of them is empty.

use crate::text_input::PAGE_BREAK;
use crate::{
    Block, BlockPath, DocumentTree, LogicalPos, ParaProperties, PathStep, ReviewStamp,
    insert_block_after_path_in_top, recompute_paragraph_props,
};

impl DocumentTree {
    /// The paragraph with the page break behind the paragraph at `head`: it
    /// takes the direct spacing of `head` and nothing else of it (no style, no
    /// list, no alignment or indent, no character formatting). With `review`
    /// all of it is recorded as inserted. A `head` that is no paragraph leaves
    /// the tree as it is.
    pub fn insert_page_break_behind(
        &self,
        head: &BlockPath,
        review: Option<ReviewStamp<'_>>,
    ) -> Self {
        let (Some(beside), [container @ .., PathStep::Block(idx)]) =
            (self.paragraph_at_path(head), head.steps.as_slice())
        else {
            return self.clone();
        };
        let own = &beside.direct_overrides;
        let mut line = self.new_paragraph();
        line.direct_overrides = ParaProperties {
            spacing: own.spacing,
            spacing_zero: own.spacing_zero,
            auto_spacing: own.auto_spacing,
            line_height: own.line_height,
            ..ParaProperties::default()
        };
        recompute_paragraph_props(&mut line, &self.styles, &self.style_defaults);
        line.dirty = true;
        if let Some(stamp) = review {
            line.mark_revisions = vec![crate::tracked::mark_change(
                crate::RevisionKind::Insert,
                stamp.author,
                stamp.date,
            )];
        }
        let minted = line.clone();
        let slot = idx + 1;
        let mut blocks = self.blocks.clone();
        if insert_block_after_path_in_top(&mut blocks, head, Block::Paragraph(line)).is_none() {
            return self.clone();
        }
        let mut out = self.with_blocks(blocks);
        out.remap_block_splice(container, slot, 0, 1);
        let mut steps = container.to_vec();
        steps.push(PathStep::Block(slot));
        let at = LogicalPos::new(BlockPath { steps }, 0);
        let text = PAGE_BREAK.to_string();
        let out = match review {
            Some(stamp) => {
                out.tracked_insert_text(at, &text, stamp.author.into(), stamp.date.into())
            }
            None => out.insert_text(at, &text),
        };
        out.with_minted_list_markers(Some(&minted))
    }
}
