//! Issue #1244 — items pasted into a list are items of that list.
//!
//! Word's option "Merge pasted lists with existing lists", which is on unless
//! somebody switches it off: an item of this document that is put into an item
//! of another of its lists counts there, in the look of that list. How deep the
//! items stand among each other stays; the outermost of them stand where the
//! item does that they go into.
//!
//! A list goes on being its own where it is pasted between lines of text, and
//! so does one that came from another document (issue #970). A numbered heading
//! has its number from its style and is no such item, on neither side.

use crate::numbering::NumberingDefinitions;
use crate::toc::HeadingLevels;
use crate::{Block, BlockPath, DocumentTree, ListItem, Paragraph};

impl DocumentTree {
    /// `pasted`, which goes into the paragraph at `at`, with its items in the
    /// list of that paragraph. `had`: the lists of the document before the
    /// paste; what is not among them came with it.
    pub fn join_list_at(&self, at: &BlockPath, pasted: &mut [Block], had: &NumberingDefinitions) {
        let headings = HeadingLevels::of(self);
        let item = |p: &Paragraph| p.list_item.filter(|_| headings.level(p).is_none());
        let Some(place) = self.paragraph_at_path(at).and_then(item) else {
            return;
        };
        let joins = |p: &Paragraph| {
            let theirs = item(p)?;
            let other = theirs.num_id != place.num_id;
            (other && had.num_instances.contains_key(&theirs.num_id)).then_some(theirs)
        };
        /* A copy that ends at the start of the next line says so with an empty
        paragraph: it is the text behind the paste, not one more item. */
        let whole = match &*pasted {
            [lines @ .., Block::Paragraph(end)] if end.text.is_empty() && !lines.is_empty() => {
                lines
            }
            all => all,
        };
        let theirs = whole.iter().filter_map(Block::as_paragraph);
        let Some(outermost) = theirs.filter_map(joins).map(|item| item.ilvl).min() else {
            return;
        };
        let cascade = self.style_cascade();
        for p in pasted.iter_mut().filter_map(Block::as_paragraph_mut) {
            let Some(theirs) = joins(p) else {
                continue;
            };
            let deeper = theirs.ilvl.saturating_sub(outermost);
            let level = place.ilvl.saturating_add(deeper);
            let ListItem { num_id, ilvl } = place;
            let has = |l: &u8| self.numbering.level_for(num_id, *l).is_some();
            let ilvl = (ilvl..=level).rev().find(has).unwrap_or(ilvl);
            cascade.bind_list(p, &self.style_defaults, Some(ListItem { num_id, ilvl }));
        }
    }
}
