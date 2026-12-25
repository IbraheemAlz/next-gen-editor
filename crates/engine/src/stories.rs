//! Issue #368 — the document's STORIES: the body, every header and footer
//! part, every footnote / endnote, and the text boxes anchored in any of
//! them, each addressed by a [`StoryRef`].
//!
//! A story is a block list of its own; a path or an offset inside it means
//! nothing outside it. Everything that edits or resolves a story other
//! than the body therefore works on a tree ROOTED in it
//! ([`DocumentTree::story_tree`]: the story's blocks plus the document-wide
//! resources an edit reads) with the body's own functions, and writes the
//! blocks back ([`DocumentTree::with_story_blocks`]) — the editor's story
//! adapter and the revision resolver share both, so a tracked change in a
//! header is recorded, listed and resolved by the code the body uses.

use std::collections::HashSet;

use crate::nesting::{MAX_TEXT_BOX_NESTING, for_each_paragraph_nested};
use crate::{
    Block, BlockPath, DocumentTree, HeaderFooterRefs, InlineKind, InlineObject, NoteAnchor,
    NoteContainer, NoteKind, NotePosition, NoteType, PageGeometry, PathStep, TextBoxStory,
    block_at_descend, emu_to_pt, walk_block_note_refs,
};

/// The part of the document a story belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum StoryRoot {
    #[default]
    Body,
    /// The header part with this relationship id ([`DocumentTree::headers`]).
    Header(String),
    /// The footer part with this relationship id ([`DocumentTree::footers`]).
    Footer(String),
    /// The note story with this `w:id` ([`DocumentTree::note_stories`]).
    Note(NoteKind, i32),
}

/// One story: its part and, for a text box, the chain of boxes down to it
/// — each hop `(host, at)` the paragraph the box is anchored in (rooted in
/// the story before it, the part for the first) and its anchor byte.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct StoryRef {
    pub root: StoryRoot,
    pub boxes: Vec<(BlockPath, u32)>,
}

impl StoryRef {
    /// The document body.
    pub fn body() -> Self {
        Self::default()
    }

    /// The story of `root` itself (no text box).
    pub fn of(root: StoryRoot) -> Self {
        Self {
            root,
            boxes: Vec::new(),
        }
    }

    pub fn is_body(&self) -> bool {
        self.root == StoryRoot::Body && self.boxes.is_empty()
    }
}

/// The text boxes anchored in `blocks` (table cells included), in document
/// order: host paragraph, anchor byte, story blocks.
fn text_boxes_in<'a>(blocks: &[&'a Block]) -> Vec<(BlockPath, u32, &'a [Block])> {
    let mut out = Vec::new();
    for_each_paragraph_nested(blocks.iter().copied(), &mut |path, p| {
        let mut boxes: Vec<&InlineObject> = p
            .inline_objects
            .iter()
            .filter(|io| matches!(io.kind, InlineKind::TextBox { .. }))
            .collect();
        crate::sort::by_key(&mut boxes, |io| io.at);
        for io in boxes {
            if let InlineKind::TextBox { story, .. } = &io.kind {
                out.push((path.clone(), io.at, story.body.as_slice()));
            }
        }
    });
    out
}

/// `at` with its blocks, then every text box inside it (each followed by
/// the boxes inside THAT one, down to the model's nesting bound).
pub(crate) fn push_story<'a>(
    at: StoryRef,
    blocks: Vec<&'a Block>,
    out: &mut Vec<(StoryRef, Vec<&'a Block>)>,
) {
    let inner = if (at.boxes.len() as u32) < MAX_TEXT_BOX_NESTING {
        text_boxes_in(&blocks)
    } else {
        Vec::new()
    };
    out.push((at.clone(), blocks));
    for (host, anchor, body) in inner {
        let mut boxed = at.clone();
        boxed.boxes.push((host, anchor));
        push_story(boxed, body.iter().collect(), out);
    }
}

/// A COPY of a story's blocks for a part of its own ("Link to Previous" off
/// forks the inherited header): the text, its formatting and its pending
/// changes, without the block-level envelopes that identify the original (a
/// content control's `w:id`, a bookmark), as in a clipboard copy.
fn forked_story(mut blocks: Vec<Block>) -> Vec<Block> {
    for b in &mut blocks {
        match b {
            Block::Paragraph(p) => {
                p.body_xml = None;
                p.source_markup = None;
            }
            Block::Table(t) => t.body_xml = None,
        }
    }
    blocks
}

impl DocumentTree {
    /// Every story of the document with its blocks, in the order the
    /// review pane lists them: the body, the headers and footers (section
    /// by section, `first` / `default` / `even`, then parts no section
    /// refers to), the footnotes and endnotes in reference order — each
    /// story ahead of the text boxes anchored in it, so the REVERSE order
    /// reaches a text box before the paragraph hosting it. A note no
    /// reference reaches is left out: it is painted nowhere and the writer
    /// drops it ([`Self::all_note_reference_anchors`]).
    pub(crate) fn stories(&self) -> Vec<(StoryRef, Vec<&Block>)> {
        let mut out = Vec::new();
        push_story(StoryRef::body(), self.blocks.iter().collect(), &mut out);
        for rid in self.part_rids_in_order(&self.headers, |h, _| h) {
            let blocks = self.headers[rid].iter().collect();
            let at = StoryRef::of(StoryRoot::Header(rid.to_owned()));
            push_story(at, blocks, &mut out);
        }
        for rid in self.part_rids_in_order(&self.footers, |_, f| f) {
            let blocks = self.footers[rid].iter().collect();
            let at = StoryRef::of(StoryRoot::Footer(rid.to_owned()));
            push_story(at, blocks, &mut out);
        }
        for anchor in self.referenced_notes_in_order() {
            let Some(story) = self.note_story(anchor) else {
                continue;
            };
            if story.note_type != NoteType::Normal {
                continue;
            }
            let at = StoryRef::of(StoryRoot::Note(anchor.kind, story.id));
            push_story(at, story.body.iter().collect(), &mut out);
        }
        out
    }

    /// The addresses of [`Self::stories`], in its order.
    pub fn story_refs(&self) -> Vec<StoryRef> {
        self.stories().into_iter().map(|(at, _)| at).collect()
    }

    /// The keys of `parts` (the header or the footer map), the ones the
    /// sections refer to first, in section order; `pick` takes that map's
    /// refs out of a section's `(header, footer)` pair.
    fn part_rids_in_order<'a>(
        &'a self,
        parts: &'a crate::Parts<String, Vec<Block>>,
        pick: impl Fn(&'a HeaderFooterRefs, &'a HeaderFooterRefs) -> &'a HeaderFooterRefs,
    ) -> Vec<&'a str> {
        if parts.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<&'a str> = Vec::with_capacity(parts.len());
        let mut seen: HashSet<&'a str> = HashSet::new();
        for props in self.section_props() {
            let refs = pick(&props.header_refs, &props.footer_refs);
            for rid in [&refs.first, &refs.default, &refs.even]
                .into_iter()
                .flatten()
            {
                if parts.contains_key(rid) && seen.insert(rid) {
                    out.push(rid);
                }
            }
        }
        let mut rest: Vec<&'a str> = parts
            .keys()
            .map(String::as_str)
            .filter(|rid| !seen.contains(rid))
            .collect();
        rest.sort_unstable();
        out.extend(rest);
        out
    }

    /// Every note a reference reaches, footnotes before endnotes, each in
    /// reference order (notes only an unpainted header / footer part refers
    /// to last, by id).
    fn referenced_notes_in_order(&self) -> Vec<NoteAnchor> {
        if self.footnote_stories.is_empty() && self.endnote_stories.is_empty() {
            return Vec::new();
        }
        let mut seen = HashSet::new();
        let mut out: Vec<NoteAnchor> = self
            .note_references()
            .into_iter()
            .map(|r| r.anchor)
            .filter(|a| seen.insert(*a))
            .collect();
        let mut rest: Vec<NoteAnchor> = self
            .all_note_reference_anchors()
            .into_iter()
            .filter(|a| !seen.contains(a))
            .collect();
        rest.sort_unstable_by_key(|a| a.id);
        out.extend(rest);
        crate::sort::by_key(&mut out, |a| a.kind == NoteKind::Endnote);
        out
    }

    /// The blocks of the story at `at`; `None` when it is gone.
    pub fn story_blocks(&self, at: &StoryRef) -> Option<Vec<Block>> {
        if !at.boxes.is_empty() {
            return Some(self.text_box_of(at)?.1.body.clone());
        }
        match self.part_blocks(&at.root) {
            Some(part) => Some(part.to_vec()),
            None => (at.root == StoryRoot::Body).then(|| self.blocks.iter().cloned().collect()),
        }
    }

    /// The blocks of the header, footer or note `root`; `None` for the body.
    fn part_blocks(&self, root: &StoryRoot) -> Option<&[Block]> {
        match root {
            StoryRoot::Body => None,
            StoryRoot::Header(rid) => self.headers.get(rid).map(Vec::as_slice),
            StoryRoot::Footer(rid) => self.footers.get(rid).map(Vec::as_slice),
            StoryRoot::Note(kind, id) => Some(&self.note_stories(*kind).get(id)?.body),
        }
    }

    /// The text boxes `at` goes through, outermost first, each with its
    /// story; empty when one of them is gone.
    fn text_boxes_to(&self, at: &StoryRef) -> Vec<(&InlineObject, &TextBoxStory)> {
        let mut found: Vec<(&InlineObject, &TextBoxStory)> = Vec::new();
        for (host, byte) in &at.boxes {
            let next = (|| {
                let (&PathStep::Block(n), inner) = host.steps.split_first()? else {
                    return None;
                };
                let n = n as usize;
                let block = match (found.last(), &at.root) {
                    (Some((_, story)), _) => story.body.get(n),
                    (None, StoryRoot::Body) => self.blocks.get(n),
                    (None, part) => self.part_blocks(part)?.get(n),
                }?;
                block_at_descend(block, inner)?
                    .as_paragraph()?
                    .inline_objects
                    .iter()
                    .find_map(|io| match &io.kind {
                        InlineKind::TextBox { story, .. } if io.at == *byte => {
                            Some((io, story.as_ref()))
                        }
                        _ => None,
                    })
            })();
            match next {
                Some(next) => found.push(next),
                None => return Vec::new(),
            }
        }
        found
    }

    /// The text box `at` ends in: its width in EMU and its story.
    fn text_box_of(&self, at: &StoryRef) -> Option<(i64, &TextBoxStory)> {
        let (io, story) = self.text_boxes_to(at).pop()?;
        match io.kind {
            InlineKind::TextBox { width_emu, .. } => Some((width_emu, story)),
            _ => None,
        }
    }

    /// Issue #1019 — what a text box gives text that names no colour: its
    /// shape's own text colour, and the colour it stands on, that of the
    /// nearest box around it that is filled with one.
    pub fn text_box_look(&self, at: &StoryRef) -> (Option<[u8; 4]>, Option<[u8; 4]>) {
        let boxes = self.text_boxes_to(at);
        let shape = |io: &InlineObject| {
            let drawing = io.drawing.as_deref()?;
            drawing.shapes.iter().find(|s| s.own_story).cloned()
        };
        let color = boxes.last().and_then(|(io, _)| shape(io)?.text_color);
        let ground = boxes.iter().rev().find_map(|(io, story)| {
            let fill = shape(io).map_or(story.fill, |s| s.ground());
            fill.filter(|&[_, _, _, alpha]| alpha != 0)
        });
        (color, ground)
    }

    /// The page the story at `at` stands on, its side margins as far apart as
    /// the story is wide: a header or a footer spans the text area of the
    /// (first) section that shows it, whatever that section's columns; a note
    /// one of the columns it stands in (issue #1176); a text box is as wide as
    /// its frame leaves between its insets, as it is laid out.
    fn story_page(&self, at: &StoryRef) -> PageGeometry {
        let named = |refs: &HeaderFooterRefs, rid: &String| {
            [&refs.first, &refs.default, &refs.even]
                .into_iter()
                .flatten()
                .any(|r| r == rid)
        };
        let section = match &at.root {
            StoryRoot::Header(rid) => self.section_props().find(|s| named(&s.header_refs, rid)),
            StoryRoot::Footer(rid) => self.section_props().find(|s| named(&s.footer_refs, rid)),
            StoryRoot::Body | StoryRoot::Note(..) => None,
        };
        let block = match (&at.root, at.boxes.first()) {
            (StoryRoot::Body, Some((host, _))) => match host.steps.first() {
                Some(PathStep::Block(n)) => Some(*n),
                _ => None,
            },
            (StoryRoot::Note(kind, id), _) => self.block_with_note(*kind, *id),
            _ => None,
        };
        let last = || self.derive_section(&self.body_section, 0, 0);
        let mut section = match (section, block) {
            (Some(props), _) => self.derive_section(props, 0, 0),
            (None, Some(n)) => self.section_for_block(n),
            (None, None) => last(),
        };
        let mut page = section.page_geometry();
        if let StoryRoot::Note(kind, _) = at.root {
            /* Endnotes stand behind the last section, unless this one keeps
            its own. */
            let props = self.resolved_note_props(kind, Some(&section));
            if kind == NoteKind::Endnote && props.position != NotePosition::SectEnd {
                section = last();
                page = section.page_geometry();
            }
            page.width = page.margin_left + page.margin_right + section.note_width(kind, 1.0);
        }
        if let Some((width, story)) = self.text_box_of(at) {
            let insets = story.inset_left_emu.saturating_add(story.inset_right_emu);
            page.width = emu_to_pt(width.saturating_sub(insets)).max(1.0);
            page.margin_left = 0.0;
            page.margin_right = 0.0;
        }
        page
    }

    /// The first block of the body that refers to a note, in a document of
    /// several sections (in any other, every note stands on the same page).
    fn block_with_note(&self, kind: NoteKind, id: i32) -> Option<u32> {
        self.section_props().nth(1)?;
        let mut refs = Vec::new();
        self.blocks
            .iter()
            .position(|b| {
                walk_block_note_refs(b, 0, NoteContainer::Body, None, &mut refs);
                refs.drain(..)
                    .any(|r| r.anchor.kind == kind && i64::from(r.anchor.id) == i64::from(id))
            })
            .map(|n| n as u32)
    }

    /// A tree rooted in `blocks` that edits like this document: what the
    /// stories of a document share rides along ([`Self::take_shared`]); the
    /// parts, media, notes and comments of the document stay behind (no path
    /// of theirs means anything here).
    pub fn rooted_in(&self, blocks: Vec<Block>) -> Self {
        let mut tree = DocumentTree::from_blocks(blocks);
        tree.take_shared(self);
        tree
    }

    /// Take from `from` what all stories of a document share. The ONE list
    /// for both directions of a story edit: out to the story's own tree
    /// ([`Self::rooted_in`]), and back with what the edit added to it
    /// ([`Self::with_story_edit`]): the style of the table it inserted, the
    /// list definition it made, the picture it put in. A part that is missing on one of the two ways
    /// is lost for the whole document, so the list is exhaustive: a new field
    /// of the document does not compile until it says where it belongs.
    fn take_shared(&mut self, from: &DocumentTree) {
        let DocumentTree {
            styles,
            table_styles,
            char_styles,
            styles_dirty,
            style_defaults,
            style_run_defaults,
            default_char_style,
            line_number_style,
            numbering,
            theme,
            charts,
            settings,
            media,
            hidden_shown,
            /* The document's own; a story edit does not touch it. */
            blocks: _,
            body_section: _,
            headers: _,
            footers: _,
            footnote_stories: _,
            endnote_stories: _,
            footnote_props: _,
            endnote_props: _,
            notes_dirty: _,
            comment_defs: _,
            comment_ranges: _,
            deleted_comments: _,
            decided_revision_ids: _,
            hf_dirty: _,
            hf_copied_from: _,
            settings_dirty: _,
            document_root_attrs: _,
            part_root_attrs: _,
            document_envelope: _,
            source_package: _,
        } = from;
        self.styles = styles.clone();
        self.table_styles = table_styles.clone();
        self.char_styles = char_styles.clone();
        self.styles_dirty = *styles_dirty;
        self.style_defaults = style_defaults.clone();
        self.style_run_defaults = style_run_defaults.clone();
        self.default_char_style = default_char_style.clone();
        self.line_number_style = line_number_style.clone();
        self.numbering = numbering.clone();
        self.theme = theme.clone();
        self.charts = charts.clone();
        self.settings = settings.clone();
        self.media = media.clone();
        self.hidden_shown = *hidden_shown;
    }

    /// "Link to Previous" off: this document with a header (or footer) of its
    /// own that starts as a copy of `from`, and the new part's id. The copy
    /// remembers `from` ([`Self::hf_copied_from`]); an unknown `from` gives an
    /// empty part.
    pub fn with_copied_part(&self, header: bool, from: &str) -> (Self, String) {
        let parts = if header { &self.headers } else { &self.footers };
        let (mut out, rid) = match parts.get(from) {
            Some(blocks) => self.with_part_of(header, forked_story(blocks.clone())),
            None => self.with_blank_part(header),
        };
        out.hf_copied_from.insert(rid.clone(), from.to_owned());
        (out, rid)
    }

    /// This document with an empty header (or footer) more, and its id.
    pub(crate) fn with_blank_part(&self, header: bool) -> (Self, String) {
        let style = if header { "Header" } else { "Footer" };
        let (doc, empty) = self.with_paragraph_styled(style);
        doc.with_part_of(header, vec![Block::Paragraph(empty)])
    }

    fn with_part_of(&self, header: bool, blocks: Vec<Block>) -> (Self, String) {
        let rid = self.fresh_hf_rid();
        let out = if header {
            self.with_updated_header_part(&rid, blocks)
        } else {
            self.with_updated_footer_part(&rid, blocks)
        };
        (out, rid)
    }

    /// The parts the header or footer `rid` was copied from, the nearest
    /// first: a copy of a copy is of the package's part too.
    pub fn copied_from<'a>(&'a self, rid: &str) -> impl Iterator<Item = &'a str> {
        let from = |rid: &str| self.hf_copied_from.get(rid).map(String::as_str);
        /* At most one step per record: a snapshot could hold a circle. */
        std::iter::successors(from(rid), move |rid| from(rid)).take(self.hf_copied_from.len())
    }

    /// This document with the story at `at` as `edited`, a changed copy of
    /// its tree ([`Self::story_tree`]), left it: the blocks go back into
    /// their part (at least one paragraph, so the caret keeps a home and a
    /// `<w:hdr>` stays valid), and what the edit added to the shared parts
    /// reaches the document. `None` when the story is gone.
    pub fn with_story_edit(&self, at: &StoryRef, edited: &DocumentTree) -> Option<Self> {
        let renamed = edited.beside_undefined_names(self);
        let edited = renamed.as_ref().unwrap_or(edited);
        let mut blocks: Vec<Block> = edited.blocks.iter().cloned().collect();
        if blocks.is_empty() {
            blocks.push(Block::Paragraph(edited.new_paragraph()));
        }
        let mut out = self.with_story_blocks(at, blocks)?;
        out.take_shared(edited);
        /* Issues #1224 / #1299 — a style changed in the story is on every page. */
        Some(match self.styles.same(&edited.styles) {
            true => out,
            false => out.with_styles_applied(),
        })
    }

    /// The story at `at` as a tree of its own ([`Self::rooted_in`]); `None`
    /// when it is gone. It says nothing of the page the story stands on
    /// ([`Self::story_tree_on_page`]).
    pub fn story_tree(&self, at: &StoryRef) -> Option<Self> {
        self.story_blocks(at).map(|blocks| self.rooted_in(blocks))
    }

    /// Issue #809 — [`Self::story_tree`] on a page as wide as the story, for
    /// what asks how much room there is ([`Self::text_area_at`]: the width of
    /// a table or a picture). Apart from it, because finding the page may walk
    /// the document, and every caret move reads a story's tree many times.
    pub fn story_tree_on_page(&self, at: &StoryRef) -> Option<Self> {
        let mut tree = self.story_tree(at)?;
        tree.body_section.geometry = self.story_page(at);
        Some(tree)
    }

    /// This document with the blocks of the story at `at` replaced, the
    /// part (or the text box) marked dirty for the writer; `None` when the
    /// story is gone.
    pub fn with_story_blocks(&self, at: &StoryRef, blocks: Vec<Block>) -> Option<Self> {
        if at.boxes.is_empty() {
            return Some(match &at.root {
                StoryRoot::Body => self.with_blocks(blocks.into_iter().collect()),
                StoryRoot::Header(rid) => self.with_updated_header_part(rid, blocks),
                StoryRoot::Footer(rid) => self.with_updated_footer_part(rid, blocks),
                StoryRoot::Note(kind, id) => self.with_updated_note_story(*kind, *id, blocks),
            });
        }
        let edit = |_: &DocumentTree| DocumentTree::from_blocks(blocks);
        if at.root == StoryRoot::Body {
            return self.with_text_box_story_edit(&at.boxes, edit);
        }
        let part = StoryRef::of(at.root.clone());
        let host = DocumentTree::from_blocks(self.story_blocks(&part)?);
        let edited = host.with_text_box_story_edit(&at.boxes, edit)?;
        self.with_story_blocks(&part, edited.blocks.into_iter().collect())
    }
}

#[cfg(test)]
#[path = "stories_tests.rs"]
mod tests;
