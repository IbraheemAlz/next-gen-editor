//! Issue #898 — a formula put into a document, and one changed in it.
//!
//! What it is made of comes from the caller as a whole object, tree and bytes
//! (`format_docx::formula_from`): the bytes are what a save writes.

use crate::recorded::ReviewStamp;
use crate::{BlockPath, DocumentTree, InlineKind, InlineObject, LogicalPos, RevisionKind};

/// What a formula takes in the text of its paragraph: one `U+FFFC`.
pub const FORMULA_LEN: u32 = '\u{FFFC}'.len_utf8() as u32;

impl DocumentTree {
    /// The formula whose character starts at `at` of the paragraph at `path`.
    pub fn formula_at(&self, path: &BlockPath, at: u32) -> Option<&InlineObject> {
        let mut objects = self.paragraph_at_path(path)?.inline_objects.iter();
        objects.find(|o| o.at == at && matches!(o.kind, InlineKind::Math { .. }))
    }

    /// Whether a formula that takes `[from, to)` of the paragraph at `path`
    /// has a line of its own there: nothing else is in it, and no number
    /// stands in front.
    pub fn formula_has_the_line(&self, path: &BlockPath, from: u32, to: u32) -> bool {
        self.paragraph_at_path(path)
            .is_some_and(|p| p.list_item.is_none() && from == 0 && to as usize == p.text.len())
    }

    /// Put the formula `object` in at `pos`; `review` records it as inserted.
    /// The place behind it comes back. `None`: `pos` is in no paragraph.
    pub fn insert_formula_at(
        &self,
        pos: &LogicalPos,
        object: InlineObject,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<(Self, LogicalPos)> {
        let before = self.paragraph_at_path(&pos.path)?;
        let at = before.snap_offset(pos.offset);
        let mut out = self.clone();
        let mut edit = None;
        let _ = crate::mutate_paragraph_in_top(&mut out.blocks, &pos.path, |p| {
            edit = Some(crate::splice_inline_object(p, at, object.kind));
            if let Some(new) = p.inline_objects.iter_mut().find(|o| o.at == at) {
                new.source_xml = object.source_xml;
            }
            if let Some(ReviewStamp { author, date }) = review {
                let was = &before.revisions;
                crate::tracked::record_insertion(p, was, at, FORMULA_LEN, author, date);
            }
        });
        out.remap_text_edit_record(&pos.path, edit?);
        let start = LogicalPos {
            path: pos.path.clone(),
            offset: at,
        };
        let out = out.with_shown_text(&start, FORMULA_LEN as usize);
        let behind = LogicalPos {
            offset: at + FORMULA_LEN,
            ..start
        };
        Some((out, behind))
    }

    /// The formula at `at` of the paragraph at `path` changed into `object`;
    /// where it stands now comes back. With `review` the one that was there is
    /// recorded as deleted and the changed one as inserted behind it, unless
    /// it is this reviewer's own insertion: that one is changed itself.
    pub fn with_formula_at(
        &self,
        path: &BlockPath,
        at: u32,
        object: InlineObject,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<(Self, u32)> {
        self.formula_at(path, at)?;
        let covered = |kind: RevisionKind, author: Option<&str>| {
            self.paragraph_at_path(path).is_some_and(|p| {
                p.revisions.iter().any(|r| {
                    r.kind == kind
                        && author.is_none_or(|a| r.author == a)
                        && r.start <= at
                        && at < r.end
                })
            })
        };
        let Some(review) = review.filter(|r| !covered(RevisionKind::Insert, Some(r.author))) else {
            let mut out = self.clone();
            crate::mutate_paragraph_in_top(&mut out.blocks, path, |p| {
                if let Some(old) = p.inline_objects.iter_mut().find(|o| o.at == at) {
                    *old = InlineObject { at, ..object };
                }
            })?;
            return Some((out, at));
        };
        let behind = LogicalPos {
            path: path.clone(),
            offset: at + FORMULA_LEN,
        };
        let (mut out, _) = self.insert_formula_at(&behind, object, Some(review))?;
        if !covered(RevisionKind::Delete, None) {
            crate::mutate_paragraph_in_top(&mut out.blocks, path, |p| {
                let ReviewStamp { author, date } = review;
                crate::tracked::mark_deleted(p, at, at + FORMULA_LEN, author, date);
                crate::tracked::coalesce_deletions(p, author, date);
            })?;
        }
        Some((out, behind.offset))
    }
}
