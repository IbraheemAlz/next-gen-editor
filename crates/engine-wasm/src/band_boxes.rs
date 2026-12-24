//! Issue #162 - the text boxes of a header and of a footer.
//!
//! Such a box is an object of the part it is anchored in and shows on every
//! page that shows the part. It is entered where the part is: while the header
//! is being edited, on the page it is edited on. The story of the box says
//! which header that is ([`BandPart`]), so whoever asks which one is open
//! ([`StoryTarget::band`]) gets the same answer in the box as beside it, and
//! the way out of the box leads back into the header, not into the body.

use super::*;
use crate::object_selection::caret_at;
use bridge::HeaderFooterArea;
use engine::{HeaderFooterRole, StoryRef, StoryRoot};

/// A header or a footer: its part, and the kind of page that shows it.
#[derive(Clone, PartialEq, Eq, ::serde::Serialize, ::serde::Deserialize)]
pub(super) struct BandPart {
    pub(super) header: bool,
    pub(super) rid: String,
    pub(super) role: HeaderFooterRole,
}

/// The header or footer being edited, and where.
pub(super) struct Band {
    pub(super) part: BandPart,
    pub(super) page: u32,
    pub(super) section_block: u32,
}

impl BandPart {
    pub(super) fn story_ref(&self) -> StoryRef {
        let rid = self.rid.clone();
        StoryRef::of(match self.header {
            true => StoryRoot::Header(rid),
            false => StoryRoot::Footer(rid),
        })
    }

    pub(super) fn area(&self) -> HeaderFooterArea {
        match self.header {
            true => HeaderFooterArea::Header,
            false => HeaderFooterArea::Footer,
        }
    }

    pub(super) fn is_on(&self, page: &PageBox) -> bool {
        let shown = match self.header {
            true => &page.header,
            false => &page.footer,
        };
        shown.as_ref().and_then(|b| b.source_rid.as_deref()) == Some(&self.rid)
    }
}

impl Band {
    /// The header or footer itself as the story being edited.
    pub(super) fn story(self) -> StoryTarget {
        let Band {
            part: BandPart { header, rid, role },
            page,
            section_block,
        } = self;
        if header {
            StoryTarget::Header {
                rid,
                page,
                section_block,
                role,
            }
        } else {
            StoryTarget::Footer {
                rid,
                page,
                section_block,
                role,
            }
        }
    }
}

impl StoryTarget {
    /// The header or footer being edited: this story, or the one its text box
    /// stands in.
    pub(super) fn band(&self) -> Option<Band> {
        let (part, page, section_block) = match self {
            StoryTarget::Header {
                rid,
                page,
                section_block,
                role,
            } => (part_of(true, rid, *role), page, section_block),
            StoryTarget::Footer {
                rid,
                page,
                section_block,
                role,
            } => (part_of(false, rid, *role), page, section_block),
            StoryTarget::TextBox {
                page,
                section_block,
                band: Some(part),
                ..
            } => (part.clone(), page, section_block),
            StoryTarget::Body | StoryTarget::TextBox { .. } | StoryTarget::Note { .. } => {
                return None;
            }
        };
        Some(Band {
            part,
            page: *page,
            section_block: *section_block,
        })
    }

    /// The section shows another part in this place now.
    pub(super) fn set_band_rid(&mut self, now: String) {
        match self {
            StoryTarget::Header { rid, .. }
            | StoryTarget::Footer { rid, .. }
            | StoryTarget::TextBox {
                band: Some(BandPart { rid, .. }),
                ..
            } => *rid = now,
            StoryTarget::Body | StoryTarget::TextBox { .. } | StoryTarget::Note { .. } => {}
        }
    }

    /// The kind of this story on the wire; `None` for the body.
    pub(super) fn wire_area(&self) -> Option<HeaderFooterArea> {
        Some(match self {
            StoryTarget::Body => return None,
            StoryTarget::Header { .. } => HeaderFooterArea::Header,
            StoryTarget::Footer { .. } => HeaderFooterArea::Footer,
            StoryTarget::TextBox { .. } => HeaderFooterArea::TextBox,
            StoryTarget::Note { kind, .. } => match kind {
                engine::NoteKind::Footnote => HeaderFooterArea::Footnote,
                engine::NoteKind::Endnote => HeaderFooterArea::Endnote,
            },
        })
    }

    /// The name of this story on the wire (`BridgeStoryRef::rid`,
    /// `ImageRect::story_rid`): that of its region in the screen reader's
    /// mirror. Empty for the body.
    pub(super) fn wire_rid(&self) -> String {
        match self {
            StoryTarget::Body => String::new(),
            StoryTarget::Header { rid, .. } | StoryTarget::Footer { rid, .. } => rid.clone(),
            StoryTarget::Note { id, .. } => id.to_string(),
            StoryTarget::TextBox {
                host,
                at,
                inner,
                band,
                ..
            } => {
                let in_part = text_box_story_rid(host, *at, inner.as_ref());
                match band {
                    Some(part) => format!("{}:{in_part}", part.rid),
                    None => in_part,
                }
            }
        }
    }

    /// This text box in `now`, where the part it stands in is one step (issue
    /// #787) or an `update` of its fields away from `was`; `None` when that
    /// took it away.
    pub(super) fn box_after(
        &self,
        was: &DocumentTree,
        now: &DocumentTree,
        update: bool,
    ) -> Option<StoryTarget> {
        let boxes = self.part()?.boxes;
        let mut hops = if update {
            engine::text_box_after_update(was, now, &boxes)?
        } else {
            engine::text_box_after_history_step(was, now, &boxes)?
        }
        .into_iter();
        let (new_host, new_at) = hops.next()?;
        let mut story = self.clone();
        if let StoryTarget::TextBox {
            host,
            at,
            section_block,
            inner,
            band,
            ..
        } = &mut story
        {
            if band.is_none() {
                *section_block = lazy_nav::top_block_of(&new_host).unwrap_or(0);
            }
            (*host, *at, *inner) = (new_host, new_at, hops.next());
        }
        Some(story)
    }
}

fn part_of(header: bool, rid: &str, role: HeaderFooterRole) -> BandPart {
    BandPart {
        header,
        rid: rid.to_string(),
        role,
    }
}

/// The paragraph the object `f` of a page is anchored in, rooted in the header
/// or footer `band`, else in the body (`paths`: the page's blocks). `None` for
/// an object of any other part.
pub(super) fn host_path_in(
    paths: &[EngineBlockPath],
    f: &layout::FloatBox,
    band: Option<&BandPart>,
) -> Option<EngineBlockPath> {
    use layout::FloatAnchorRef as A;
    match (&f.anchor, band.map(|b| b.header)) {
        (A::Body { .. }, None) => float_host_path(paths, f),
        (A::Header { .. }, Some(true)) | (A::Footer { .. }, Some(false)) => Some(band_host_path(f)),
        _ => None,
    }
}

impl Engine {
    /// The part a picture command with an empty `story` is about: the header,
    /// footer or note being edited, also while a text box of it is, else the
    /// body.
    pub(super) fn picture_root(&self) -> StoryRoot {
        self.active_story
            .part()
            .map_or(StoryRoot::Body, |story| story.root)
    }

    /// The story of the text box at `addr` of the part being edited: the
    /// header or the footer, else the body.
    pub(super) fn box_story(&self, (host, at, inner): TextBoxAddr, page: u32) -> StoryTarget {
        let band = self.active_story.band();
        let section_block = match &band {
            Some(band) => band.section_block,
            None => lazy_nav::top_block_of(&host).unwrap_or(0),
        };
        StoryTarget::TextBox {
            host,
            at,
            page,
            section_block,
            inner,
            band: band.map(|b| b.part),
        }
    }

    /// Out of the text box of a header or footer into that part, the caret at
    /// its start. Nothing in any other story.
    pub(super) fn leave_band_box(&mut self) {
        if !matches!(self.active_story, StoryTarget::TextBox { .. }) {
            return;
        }
        let Some(band) = self.active_story.band() else {
            return;
        };
        let said = match band.part.header {
            true => "Editing header",
            false => "Editing footer",
        };
        self.active_story = band.story();
        self.caret_to_story_start();
        self.announce(AnnouncementPriority::Polite, said);
    }

    pub(super) fn caret_to_story_start(&mut self) {
        let doc = self.story_doc();
        let first = doc.and_then(|d| d.path_to_first_paragraph_deep());
        self.selection = Some(caret_at(first.map_or_else(
            || bpos_top(0, 0),
            |path| BridgeLogicalPos {
                path: engine_to_bridge_path(path),
                offset: 0,
            },
        )));
        self.caret_affinity = CaretAffinity::default();
        self.pending_format = None;
    }

    /// Before a command puts something into the header or footer a text box of
    /// which is being edited: what [`Self::settle_band_box`] finds the box
    /// again with. `None` in any other story.
    pub(super) fn band_box_history(&self) -> Option<StoryHistory> {
        let boxed = matches!(
            self.active_story,
            StoryTarget::TextBox { band: Some(_), .. }
        );
        boxed.then(|| self.story_history()).flatten()
    }

    /// [`Self::story_validity_guard`] for the text box of a header or footer:
    /// the part is found again first, as if it were being edited itself, then
    /// the box in it. When the box is gone the caret stays in the part.
    pub(super) fn settle_band_box(&mut self, history: Option<&StoryHistory>) {
        let (story, Some(band)) = (self.active_story.clone(), self.active_story.band()) else {
            return;
        };
        let selection = self.selection.clone();
        let (before, update) = match history {
            Some(StoryHistory::Tree(before)) => (Some(before), false),
            Some(StoryHistory::Updated(before)) => (Some(before), true),
            Some(StoryHistory::Sections(_)) | None => (None, false),
        };
        let was = before.and_then(|doc| doc.story_tree(&band.part.story_ref()));
        let sections = before.map(|doc| StoryHistory::Sections(doc.effective_sections()));
        self.active_story = band.story();
        self.story_validity_guard(sections.as_ref());
        let (Some(band), Some(now)) = (self.active_story.band(), self.story_doc()) else {
            return;
        };
        let boxed = match was {
            Some(was) => story.box_after(&was, &now, update),
            None => Some(story),
        };
        let Some(StoryTarget::TextBox {
            host, at, inner, ..
        }) = boxed
        else {
            return self.caret_to_story_start();
        };
        let boxed = self.box_story((host, at, inner), band.page);
        let there = boxed
            .part()
            .is_some_and(|part| self.undo.current().story_blocks(&part).is_some());
        if !there {
            return self.caret_to_story_start();
        }
        self.active_story = boxed;
        self.selection = selection;
        self.reclamp_selection();
    }
}
