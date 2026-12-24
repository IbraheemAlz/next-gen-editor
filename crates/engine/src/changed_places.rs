//! Issue #47 — where a paragraph changed: the lines with a bar beside them.
//!
//! In All Markup the paragraph's own tracked changes say it. Simple Markup
//! shows them as accepted, so nothing in the paragraph tells any more: there
//! the lens ([`crate::ReviewLens`]) leaves [`Paragraph::changed`] on the
//! document it shows.

use std::collections::HashMap;

use crate::revision_refs::{RevisionEntry, RevisionSlot};
use crate::stories::StoryRef;
use crate::{Block, BlockPath, DocumentTree, LogicalPos, Paragraph, PathStep, ResolveMap};

/// The whole paragraph, its mark included.
pub const ALL_CHANGED: (u32, u32) = (0, u32::MAX);

impl Paragraph {
    /// The places of its text tracked changes touched. `(n, n)`: something
    /// went there, or the mark (at the text's end) or the section it ends
    /// changed.
    pub fn changed_places(&self) -> Vec<(u32, u32)> {
        let end = self.text.len() as u32;
        let mut out = self.changed.clone();
        out.extend(self.revisions.iter().map(|r| (r.start, r.end)));
        let at_end = !self.mark_revisions.is_empty() || self.section_change().is_some();
        out.extend(at_end.then_some((end, end)));
        out.extend(self.props_change().map(|_| ALL_CHANGED));
        out
    }
}

/// A changed place: the paragraph and the bytes of its text.
type Place = (BlockPath, (u32, u32));

/// Leave on `shown`, the document `doc` is with its changes decided (`map`
/// has the way), where they were.
pub(crate) fn mark(doc: &DocumentTree, shown: &mut DocumentTree, map: &ResolveMap) {
    let mut found: HashMap<StoryRef, Vec<Place>> = HashMap::new();
    for entry in doc.revision_entries() {
        if let Some(story) = map.story_after(shown, &entry.at.story) {
            let places = places_after(doc, shown, map, &entry);
            found.entry(story).or_default().extend(places);
        }
    }
    for (story, places) in found {
        if story.is_body() {
            for (path, bytes) in places {
                if let Some((PathStep::Block(top), rest)) = path.steps.split_first()
                    && let Some(block) = shown.blocks.get_mut(*top as usize)
                    && let Some(p) = crate::paragraph_in_block_mut(block, rest, false)
                {
                    p.changed.push(bytes);
                }
            }
            continue;
        }
        let Some(mut blocks) = shown.story_blocks(&story) else {
            continue;
        };
        for (path, bytes) in places {
            if let Some(p) = paragraph_in(&mut blocks, &path) {
                p.changed.push(bytes);
            }
        }
        if let Some(marked) = shown.with_story_blocks(&story, blocks) {
            *shown = marked;
        }
    }
}

/// Where in `shown` the change `entry` of `doc` is.
fn places_after(
    doc: &DocumentTree,
    shown: &DocumentTree,
    map: &ResolveMap,
    entry: &RevisionEntry<'_>,
) -> Vec<Place> {
    let (story, path) = (&entry.at.story, &entry.at.path);
    let place = |path: &BlockPath, offset| {
        let at = LogicalPos::new(path.clone(), offset);
        map.after(shown, story, &at).pos
    };
    match entry.at.slot {
        RevisionSlot::Text(_) => {
            let start = place(path, entry.revision.start);
            let end = place(path, entry.revision.end);
            let to = match end.path == start.path {
                true => end.offset,
                false => start.offset,
            };
            vec![(start.path, (start.offset, to))]
        }
        RevisionSlot::Mark(_) => {
            let end = entry.paragraph.map_or(0, |p| p.text.len() as u32);
            let at = place(path, end);
            vec![(at.path, (at.offset, at.offset))]
        }
        RevisionSlot::Props => vec![(place(path, 0).path, ALL_CHANGED)],
        RevisionSlot::Section | RevisionSlot::BodySection => {
            /* A section is the body's. */
            let end = doc.section_ends_at(path);
            let at = end.map(|end| place(&end.path, end.offset));
            at.into_iter()
                .map(|at| (at.path, (at.offset, at.offset)))
                .collect()
        }
        RevisionSlot::Row { row, .. } => {
            let cells = row_paragraphs(doc, story, path, row);
            if entry.revision.kind.removes_text(true) {
                /* The row is gone: one place, beside where it was. */
                let first = cells.first().map(|path| place(path, 0));
                let at = first.map(|at| (at.path, (at.offset, at.offset)));
                return at.into_iter().collect();
            }
            let cells = cells.iter();
            cells
                .map(|path| (place(path, 0).path, ALL_CHANGED))
                .collect()
        }
        RevisionSlot::Table => {
            let tree = crate::resolve_map::tree(doc, story);
            let table = tree.as_ref().and_then(|tree| tree.table_at_path(path));
            let rows = 0..table.map_or(0, |t| t.rows.len()) as u32;
            rows.flat_map(|row| row_paragraphs(doc, story, path, row))
                .map(|path| (place(&path, 0).path, ALL_CHANGED))
                .collect()
        }
        /* The bar stands beside the row, whichever of its cells it is. */
        RevisionSlot::RowProps { row } | RevisionSlot::CellProps { row, .. } => {
            let cells = row_paragraphs(doc, story, path, row).into_iter();
            cells
                .map(|path| (place(&path, 0).path, ALL_CHANGED))
                .collect()
        }
    }
}

fn paragraph_in<'a>(blocks: &'a mut [Block], path: &BlockPath) -> Option<&'a mut Paragraph> {
    let (PathStep::Block(top), rest) = path.steps.split_first()? else {
        return None;
    };
    crate::paragraph_in_block_mut(blocks.get_mut(*top as usize)?, rest, false)
}

/// The paragraphs of row `row` of the table at `table` of the story `story`.
fn row_paragraphs(
    doc: &DocumentTree,
    story: &StoryRef,
    table: &BlockPath,
    row: u32,
) -> Vec<BlockPath> {
    let tree = match story.is_body() {
        true => std::borrow::Cow::Borrowed(doc),
        false => match doc.story_tree(story) {
            Some(tree) => std::borrow::Cow::Owned(tree),
            None => return Vec::new(),
        },
    };
    let Some(cells) = tree
        .table_at_path(table)
        .and_then(|t| t.rows.get(row as usize))
        .map(|r| &r.cells)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (col, cell) in cells.iter().enumerate() {
        let col = col as u32;
        let at = table.clone().push(PathStep::Cell { row, col });
        crate::nesting::for_each_paragraph_nested(&cell.blocks, &mut |inner, _| {
            let mut path = at.clone();
            path.steps.extend(inner.steps);
            out.push(path);
        });
    }
    out
}
