//! Issues #47 / #67 — the four views of the Review tab.
//!
//! All Markup is the document as it is stored, every change marked. The other
//! three show ANOTHER document: Simple Markup and No Markup the one with every
//! change accepted, Original the one with every change rejected. Which document
//! that is says the resolver Accept All and Reject All go through
//! ([`DocumentTree::resolve_revisions_mapped`]), and the notes it takes give
//! the way between the two ([`ResolveMap`]). So deleted text, rows and
//! paragraph marks take no room, a paragraph without its mark runs on in the
//! next one, numbers and section breaks are those of the shown document, and
//! whoever reads the shown document (layout, carets, find, the clipboard, the
//! screen reader, the word count) agrees with the page without knowing of
//! views.
//!
//! A view changes nothing: the document, the undo history and the file stay
//! as they are.

use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};

use crate::revision_refs::RevisionPick;
use crate::stories::{StoryRef, StoryRoot};
use crate::{
    Block, BlockPath, DocumentTree, LogicalPos, PlacedAt, RangeTarget, Reach, ResolveMap, Shared,
};

/// How the page shows tracked changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum ReviewView {
    /// Insertions coloured, deletions struck, a bar beside each changed line.
    /// The stored document itself, so the only one that is 0.
    #[default]
    AllMarkup,
    /// As if every change were accepted, a bar beside each changed line.
    SimpleMarkup,
    /// As if every change were accepted.
    NoMarkup,
    /// As if every change were rejected.
    Original,
}

impl ReviewView {
    /// The decision this view shows as taken on every change; `None`: it
    /// shows the changes.
    pub fn resolution(self) -> Option<bool> {
        match self {
            Self::AllMarkup => None,
            Self::SimpleMarkup | Self::NoMarkup => Some(true),
            Self::Original => Some(false),
        }
    }

    /// A bar stands beside every changed line.
    pub fn shows_bars(self) -> bool {
        matches!(self, Self::AllMarkup | Self::SimpleMarkup)
    }
}

/// A document through a view: what it shows, and the way there and back.
#[derive(Debug, Clone)]
pub struct ReviewLens {
    shown: Arc<DocumentTree>,
    map: ResolveMap,
    /// The parts beside the body that have a page.
    parts: OnceLock<HashSet<StoryRoot>>,
}

impl ReviewLens {
    /// `doc` through `view`; `None` when that is `doc` itself.
    pub fn new(doc: &DocumentTree, view: ReviewView) -> Option<Self> {
        let accept = view.resolution().filter(|_| doc.has_revisions())?;
        let (mut shown, map) = doc.resolve_revisions_mapped(accept, &RevisionPick::All);
        if view == ReviewView::SimpleMarkup {
            crate::changed_places::mark(doc, &mut shown, &map);
        }
        Some(Self {
            shown: Arc::new(shown),
            map,
            parts: OnceLock::new(),
        })
    }

    /// This lens, where it shows the same as `before`, made of the very same
    /// blocks and parts (issue #1148). A view is made anew for every edit, and
    /// who keeps something of a page asks by identity what an edit changed:
    /// a paragraph with a tracked change nobody touched did not.
    pub fn sharing(mut self, before: &ReviewLens) -> Self {
        fn part<T: PartialEq>(now: &mut Shared<T>, then: &Shared<T>) {
            if now == then {
                *now = then.clone();
            }
        }
        let shown = Arc::make_mut(&mut self.shown);
        let before = &*before.shown;
        shown.blocks = std::mem::take(&mut shown.blocks).sharing(&before.blocks);
        /* A table that is not the same shares its rows (issue #1071). */
        let (new, old) = shown.blocks.changed_since(&before.blocks);
        if new.len() == old.len() {
            for (i, was) in new.zip(before.blocks.range(old)) {
                if let (Block::Table(was), Some(Block::Table(_))) = (was, shown.blocks.get(i))
                    && let Some(Block::Table(now)) = shown.blocks.get_mut(i)
                {
                    now.rows = std::mem::take(&mut now.rows).sharing(&was.rows);
                }
            }
        }
        part(&mut shown.headers, &before.headers);
        part(&mut shown.footers, &before.footers);
        part(&mut shown.footnote_stories, &before.footnote_stories);
        part(&mut shown.endnote_stories, &before.endnote_stories);
        self
    }

    /// The document the view shows.
    pub fn shown(&self) -> &Arc<DocumentTree> {
        &self.shown
    }

    /// The shown story the stored story `at` is; `None` when the view does
    /// not show it.
    pub fn story_shown(&self, at: &StoryRef) -> Option<StoryRef> {
        let story = self.map.story_after(&self.shown, at)?;
        self.shown.story_blocks(&story).is_some().then_some(story)
    }

    /// Whether a page shows the stored story `at`: a note whose reference is
    /// in deleted text, or the header of a section that is none here, has
    /// none, though the document still holds it.
    pub fn has_page(&self, at: &StoryRef) -> bool {
        let Some(story) = self.story_shown(at) else {
            return false;
        };
        let parts = || {
            let doc = &self.shown;
            let notes = doc.note_references().into_iter().filter_map(|r| {
                let id = i32::try_from(r.anchor.id).ok()?;
                Some(StoryRoot::Note(r.anchor.kind, id))
            });
            let bands = doc.painted_hf_parts().into_iter().map(|p| {
                let rid = p.rid.to_owned();
                match p.header {
                    true => StoryRoot::Header(rid),
                    false => StoryRoot::Footer(rid),
                }
            });
            notes.chain(bands).collect()
        };
        story.root == StoryRoot::Body || self.parts.get_or_init(parts).contains(&story.root)
    }

    /// The stored story that shows as `at`.
    pub fn story_stored(&self, at: &StoryRef) -> StoryRef {
        self.map.story_before(at)
    }

    /// Where the position `pos` of the stored story `story` shows.
    pub fn shown_pos(&self, story: &StoryRef, pos: &LogicalPos) -> PlacedAt {
        self.map.after(&self.shown, story, pos)
    }

    /// The position of the stored story `story` that shows as `pos`.
    pub fn stored_pos(&self, story: &StoryRef, pos: &LogicalPos, reach: Reach) -> LogicalPos {
        self.map.before(story, pos, reach)
    }

    /// What the view shows of `targets`, parts of the stored story `story`
    /// ([`ResolveMap::targets_after`]).
    pub fn shown_targets(&self, story: &StoryRef, targets: &[RangeTarget]) -> Vec<RangeTarget> {
        self.map.targets_after(&self.shown, story, targets)
    }

    /// The shown rows of the stored rows `rows` (first, last) of the table at
    /// `table` ([`ResolveMap::rows_after`]).
    pub fn shown_rows(
        &self,
        story: &StoryRef,
        table: &BlockPath,
        rows: (u32, u32),
    ) -> Option<(BlockPath, (u32, u32))> {
        self.map.rows_after(&self.shown, story, table, rows)
    }

    /// The stored rows that show as `rows` ([`ResolveMap::rows_before`]).
    pub fn stored_rows(
        &self,
        story: &StoryRef,
        table: &BlockPath,
        rows: (u32, u32),
    ) -> (BlockPath, (u32, u32)) {
        self.map.rows_before(story, table, rows)
    }
}
