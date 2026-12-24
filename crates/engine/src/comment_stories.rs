//! Issue #264 — comments outside the body: in a header, a footer, a note or a
//! text box. The editor makes none there (nor does Word: "New Comment" is
//! grey), but a file can bring them, and they are answered, corrected,
//! resolved and deleted like any other.
//!
//! [`DocumentTree::comment_ranges`] holds the body's only. Out here the marks
//! in the paragraphs ([`SourceMarker::comment`]) are the whole truth: an edit
//! moves them with the text of its story, and the writer puts them back where
//! they stand.

use std::collections::{HashMap, HashSet};

use crate::nesting::for_each_paragraph_nested;
use crate::{
    Block, BlockPath, CommentAnchor, CommentAnchorKind, DocumentTree, LogicalPos, Paragraph,
    SourceMarker, StoryRef, mutate_paragraph_in_top,
};

/// A comment outside the body and the text it is on; `start == end` marks a
/// place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryComment {
    pub id: u32,
    pub story: StoryRef,
    pub start: LogicalPos,
    pub end: LogicalPos,
}

impl CommentAnchor {
    /// The mark as a save writes a new one. `style` is the id of the
    /// document's style for Word's `CommentReference`, when it has one.
    pub fn element(self, style: Option<&str>) -> String {
        let id = self.id;
        match self.kind {
            CommentAnchorKind::RangeStart => format!("<w:commentRangeStart w:id=\"{id}\"/>"),
            CommentAnchorKind::RangeEnd => format!("<w:commentRangeEnd w:id=\"{id}\"/>"),
            CommentAnchorKind::Reference => {
                let mut run = String::from("<w:r>");
                if let Some(style) = style {
                    run.push_str("<w:rPr><w:rStyle w:val=\"");
                    crate::html::escape_attr_into(style, &mut run);
                    run.push_str("\"/></w:rPr>");
                }
                run + &format!("<w:commentReference w:id=\"{id}\"/></w:r>")
            }
        }
    }
}

/// The marks in the paragraphs of `blocks`, in the order of the text.
fn marks<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> Vec<(CommentAnchor, LogicalPos)> {
    let mut found = Vec::new();
    for_each_paragraph_nested(blocks, &mut |path, p| {
        let markup = p.source_markup.as_deref();
        let Some(markup) = markup.filter(|m| m.offsets_valid(p.text.len())) else {
            return;
        };
        for mark in &markup.markers {
            if let Some(anchor) = mark.comment {
                let at = LogicalPos::new(path.clone(), p.snap_offset(mark.at));
                found.push((anchor, at));
            }
        }
    });
    found
}

/// Behind each mark of comment `of` in `p` the same one for `id`, its
/// reference in the document's `style`; without a whole `range` only that.
fn mark_like(p: &mut Paragraph, of: u32, id: u32, range: bool, style: Option<&str>) {
    let Some(markup) = p.source_markup.as_deref_mut() else {
        return;
    };
    for mark in std::mem::take(&mut markup.markers) {
        let twin = mark
            .comment
            .filter(|c| c.id == of && (range || c.kind == CommentAnchorKind::Reference))
            .map(|c| CommentAnchor { id, ..c })
            .map(|comment| SourceMarker {
                xml: comment.element(style).into_bytes(),
                comment: Some(comment),
                ..mark.clone()
            });
        markup.markers.push(mark);
        markup.markers.extend(twin);
    }
}

impl DocumentTree {
    /// The comments outside the body, each once: story by story
    /// ([`Self::story_refs`]), in the order of the text.
    pub fn story_comments(&self) -> Vec<StoryComment> {
        let of_body: HashSet<u32> = self.comment_ranges.iter().map(|r| r.id).collect();
        let outside = |id: &u32| !of_body.contains(id) && self.comment_defs.contains_key(id);
        let mut out: Vec<StoryComment> = Vec::new();
        if !self.comment_defs.keys().any(outside) {
            return out;
        }
        /* Where each one is in `out`, and whether its start was met. */
        let mut met: HashMap<u32, (usize, bool)> = HashMap::new();
        for (story, blocks) in self.stories() {
            if story.is_body() {
                continue;
            }
            for (mark, at) in marks(blocks) {
                if !outside(&mark.id) {
                    continue;
                }
                match met.get(&mark.id) {
                    None => {
                        let starts = mark.kind == CommentAnchorKind::RangeStart;
                        met.insert(mark.id, (out.len(), starts));
                        out.push(StoryComment {
                            id: mark.id,
                            story: story.clone(),
                            start: at.clone(),
                            end: at,
                        });
                    }
                    Some(&(i, true))
                        if mark.kind == CommentAnchorKind::RangeEnd && out[i].story == story =>
                    {
                        out[i].end = at;
                    }
                    Some(_) => {}
                }
            }
        }
        out
    }

    /// Issue #1431 — writes down which comments stand somewhere
    /// ([`crate::CommentDef::placed`]). For a reader, once all stories are
    /// there; no edit changes it.
    pub fn note_placed_comments(&mut self) {
        if self.comment_defs.is_empty() {
            return;
        }
        let mut placed: HashSet<u32> = self.comment_ranges.iter().map(|r| r.id).collect();
        placed.extend(self.story_comments().iter().map(|c| c.id));
        for (id, def) in self.comment_defs.iter_mut() {
            def.placed = placed.contains(id);
        }
    }

    /// Where comment `id` is: its story and the text it is on there.
    pub fn comment_place(&self, id: u32) -> Option<(StoryRef, LogicalPos, LogicalPos)> {
        if let Some(r) = self.comment_ranges.iter().find(|r| r.id == id) {
            return Some((StoryRef::body(), r.start.clone(), r.end.clone()));
        }
        let c = self.story_comments().into_iter().find(|c| c.id == id)?;
        Some((c.story, c.start, c.end))
    }

    /// This document with comment `id` marked where `parent`, which stands
    /// outside the body, is: each comment of a thread has marks of its own.
    /// `None` when `parent` is marked nowhere there.
    pub(crate) fn with_story_reply(&self, parent: u32, id: u32) -> Option<Self> {
        let comments = self.story_comments();
        let story = &comments.iter().find(|c| c.id == parent)?.story;
        let mut tree = self.story_tree(story)?;
        let marks: Vec<(CommentAnchorKind, BlockPath)> = marks(tree.blocks.iter())
            .into_iter()
            .filter(|(mark, _)| mark.id == parent)
            .map(|(mark, at)| (mark.kind, at.path))
            .collect();
        let has = |kind| marks.iter().any(|(k, _)| *k == kind);
        let range = has(CommentAnchorKind::RangeStart) && has(CommentAnchorKind::RangeEnd);
        let style = self.char_style_answering_to(crate::COMMENT_MARK_STYLE);
        let style = style.as_deref();
        let mut paths: Vec<&BlockPath> = marks.iter().map(|(_, path)| path).collect();
        paths.dedup();
        for path in paths {
            mutate_paragraph_in_top(&mut tree.blocks, path, |p| {
                mark_like(p, parent, id, range, style)
            })?;
        }
        self.with_story_edit(story, &tree)
    }
}
