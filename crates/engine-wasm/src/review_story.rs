//! Issue #368 — tracked changes across stories, the engine side of the
//! review pane: which story a listed change is in, and what a decision made
//! while a header, footer, note or text box is edited does to that story.
//! Recording goes through the story edits in `lib.rs` (the body's
//! recorders on the story tree), resolving through
//! [`DocumentTree::resolve_revisions`].

use super::*;
use engine::{NoteKind, StoryRef, StoryRoot};

/// The story of a `revisions_snapshot` row outside the body.
#[derive(::serde::Serialize, Debug, Clone, PartialEq)]
pub(crate) struct RevisionStoryOut {
    /// What kind of story, the `SelectionChanged.editing_story` value (a
    /// text box is `TextBox` wherever it is anchored).
    pub(crate) area: bridge::HeaderFooterArea,
    /// The story's id: what `editing_story.rid` carries while it is edited
    /// (a part's relationship id, a note's `w:id`, a body text box's
    /// anchor). A text box in a header, footer or note is prefixed with its
    /// part's.
    pub(crate) rid: String,
    /// A note's mark as printed (`2`, `iv`); absent for every other story
    /// and for a note with a mark of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) marker: Option<String>,
}

/// [`RevisionStoryOut`] of the story at `at`; `None` for the body.
/// `markers`: `DocumentTree::note_markers`.
pub(crate) fn revision_story(
    at: &StoryRef,
    markers: &HashMap<engine::NoteAnchor, String>,
) -> Option<RevisionStoryOut> {
    if at.is_body() {
        return None;
    }
    let boxes: Vec<String> = at
        .boxes
        .iter()
        .map(|(host, byte)| text_box_rid(host, *byte))
        .collect();
    let (area, part) = match &at.root {
        StoryRoot::Body => (bridge::HeaderFooterArea::TextBox, None),
        StoryRoot::Header(rid) => (bridge::HeaderFooterArea::Header, Some(rid.clone())),
        StoryRoot::Footer(rid) => (bridge::HeaderFooterArea::Footer, Some(rid.clone())),
        StoryRoot::Note(NoteKind::Footnote, id) => {
            (bridge::HeaderFooterArea::Footnote, Some(id.to_string()))
        }
        StoryRoot::Note(NoteKind::Endnote, id) => {
            (bridge::HeaderFooterArea::Endnote, Some(id.to_string()))
        }
    };
    let marker = match &at.root {
        StoryRoot::Note(kind, id) if boxes.is_empty() => u32::try_from(*id)
            .ok()
            .and_then(|id| markers.get(&engine::NoteAnchor { kind: *kind, id }))
            .filter(|m| !m.is_empty())
            .cloned(),
        _ => None,
    };
    Some(RevisionStoryOut {
        area: if boxes.is_empty() {
            area
        } else {
            bridge::HeaderFooterArea::TextBox
        },
        rid: part.into_iter().chain(boxes).collect::<Vec<_>>().join("/"),
        marker,
    })
}

impl Engine {
    /// Issue #368 — a review decision can be made while a story is edited,
    /// and it can reach any other story: a resolved body change removes the
    /// reference of the note being edited, moves (or takes) the anchor of
    /// the text box, or shifts the section the header belongs to. The caret
    /// then goes back to the body — or, for a header / footer, stays, its
    /// target re-anchored to a section that shows the part. `before`: the
    /// stories ahead of the decision.
    pub(crate) fn settle_story_after_resolution(&mut self, before: &[engine::StoryRef]) {
        let Some(at) = self.active_story.part() else {
            return;
        };
        let now = self.undo.current().story_refs();
        /* A text box is addressed by its anchor. Resolving only takes boxes
        away or moves them, so as long as every box is where it was, the
        address still names the same one. */
        fn boxes(refs: &[engine::StoryRef]) -> Vec<&engine::StoryRef> {
            refs.iter().filter(|r| !r.boxes.is_empty()).collect()
        }
        let moved = !at.boxes.is_empty() && boxes(before) != boxes(&now);
        if moved || !now.contains(&at) || !self.reanchor_band_story() {
            self.exit_story_to_body();
            self.announce(AnnouncementPriority::Polite, "Returned to document body");
            return;
        }
        self.story_validity_guard();
    }

    /// The header / footer being edited keeps its part when the sections
    /// around it moved: `section_block` is set to the nearest section whose
    /// `(area, role)` slot resolves to it. (`story_validity_guard` alone
    /// would follow the stale index into another section's part.) `false`
    /// when no section shows the part any more; `true` for every other
    /// story.
    fn reanchor_band_story(&mut self) -> bool {
        let (is_header, rid, block, role) = match &self.active_story {
            StoryTarget::Header {
                rid,
                section_block,
                role,
                ..
            } => (true, rid.clone(), *section_block, *role),
            StoryTarget::Footer {
                rid,
                section_block,
                role,
                ..
            } => (false, rid.clone(), *section_block, *role),
            _ => return true,
        };
        let here = self.section_index_of_block(block);
        let home = self.with_cached_sections(|sections| {
            engine::resolve_hf_inheritance(sections)
                .iter()
                .enumerate()
                .filter(|(_, (h, f))| {
                    let refs = if is_header { h } else { f };
                    refs.resolve(role) == Some(rid.as_str())
                })
                .min_by_key(|(i, _)| i.abs_diff(here))
                .and_then(|(i, _)| Some((i, sections.get(i)?.start_block)))
        });
        let Some((i, start)) = home else {
            return false;
        };
        if i != here
            && let StoryTarget::Header { section_block, .. }
            | StoryTarget::Footer { section_block, .. } = &mut self.active_story
        {
            *section_block = start;
        }
        true
    }
}
