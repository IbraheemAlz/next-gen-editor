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
    NoteKind, NoteType,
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
        boxes.sort_by_key(|io| io.at);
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
fn push_story<'a>(at: StoryRef, blocks: Vec<&'a Block>, out: &mut Vec<(StoryRef, Vec<&'a Block>)>) {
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
/// changes, without what identifies the original — the source markup
/// (`w14:paraId`) and the block-level envelopes (a content control's `w:id`,
/// a bookmark), as in a clipboard copy.
pub fn forked_story(mut blocks: Vec<Block>) -> Vec<Block> {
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
        parts: &'a std::collections::HashMap<String, Vec<Block>>,
        pick: impl Fn(&'a HeaderFooterRefs, &'a HeaderFooterRefs) -> &'a HeaderFooterRefs,
    ) -> Vec<&'a str> {
        if parts.is_empty() {
            return Vec::new();
        }
        let interior = self
            .blocks
            .iter()
            .filter_map(Block::as_paragraph)
            .filter_map(|p| p.section_end.as_deref());
        let mut out: Vec<&'a str> = Vec::with_capacity(parts.len());
        let mut seen: HashSet<&'a str> = HashSet::new();
        for props in interior.chain(std::iter::once(&self.body_section)) {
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
        out.sort_by_key(|a| a.kind == NoteKind::Endnote);
        out
    }

    /// The blocks of the story at `at`; `None` when it is gone.
    pub fn story_blocks(&self, at: &StoryRef) -> Option<Vec<Block>> {
        let root: Vec<Block> = match &at.root {
            StoryRoot::Body => match at.boxes.split_first() {
                None => return Some(self.blocks.iter().cloned().collect()),
                Some(((host, byte), rest)) => {
                    let body = self.text_box_at(host, *byte)?.body.clone();
                    return DocumentTree::from_blocks(body)
                        .text_box_story_tree(rest)
                        .map(|t| t.blocks.into_iter().collect());
                }
            },
            StoryRoot::Header(rid) => self.headers.get(rid)?.clone(),
            StoryRoot::Footer(rid) => self.footers.get(rid)?.clone(),
            StoryRoot::Note(kind, id) => self.note_stories(*kind).get(id)?.body.clone(),
        };
        if at.boxes.is_empty() {
            return Some(root);
        }
        DocumentTree::from_blocks(root)
            .text_box_story_tree(&at.boxes)
            .map(|t| t.blocks.into_iter().collect())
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
    /// list definition it made. A part that is missing on one of the two ways
    /// is lost for the whole document, so the list is exhaustive: a new field
    /// of the document does not compile until it says where it belongs.
    fn take_shared(&mut self, from: &DocumentTree) {
        let DocumentTree {
            styles,
            table_styles,
            link_styles,
            styles_dirty,
            style_defaults,
            style_run_defaults,
            default_char_style,
            numbering,
            theme,
            charts,
            settings,
            /* The document's own; a story edit does not touch it. */
            blocks: _,
            body_section: _,
            headers: _,
            footers: _,
            media: _,
            footnote_stories: _,
            endnote_stories: _,
            footnote_props: _,
            endnote_props: _,
            notes_dirty: _,
            comment_defs: _,
            comment_ranges: _,
            deleted_comments: _,
            hf_dirty: _,
            settings_dirty: _,
            document_root_attrs: _,
            part_root_attrs: _,
            document_envelope: _,
            source_package: _,
            line_number_style: _,
        } = from;
        self.styles = styles.clone();
        self.table_styles = table_styles.clone();
        self.link_styles = link_styles.clone();
        self.styles_dirty = *styles_dirty;
        self.style_defaults = style_defaults.clone();
        self.style_run_defaults = style_run_defaults.clone();
        self.default_char_style = default_char_style.clone();
        self.numbering = numbering.clone();
        self.theme = theme.clone();
        self.charts = charts.clone();
        self.settings = settings.clone();
    }

    /// This document with the story at `at` as `edited`, a changed copy of
    /// its tree ([`Self::story_tree`]), left it: the blocks go back into
    /// their part (at least one paragraph, so the caret keeps a home and a
    /// `<w:hdr>` stays valid), and what the edit added to the shared parts
    /// reaches the document. `None` when the story is gone.
    pub fn with_story_edit(&self, at: &StoryRef, edited: &DocumentTree) -> Option<Self> {
        let mut blocks: Vec<Block> = edited.blocks.iter().cloned().collect();
        if blocks.is_empty() {
            blocks.push(Block::Paragraph(edited.new_paragraph()));
        }
        let mut out = self.with_story_blocks(at, blocks)?;
        out.take_shared(edited);
        Some(out)
    }

    /// The story at `at` as a tree of its own ([`Self::rooted_in`]); `None`
    /// when it is gone.
    pub fn story_tree(&self, at: &StoryRef) -> Option<Self> {
        self.story_blocks(at).map(|blocks| self.rooted_in(blocks))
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
