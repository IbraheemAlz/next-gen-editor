//! Issue #1095 — a table of contents brought up to date in review mode.
//!
//! Its result is paragraphs, so the old entries are deleted and the new ones
//! inserted as paragraphs: text and marks. Three shapes of a result ask for
//! three places of the new ones ([`Ends`]). The field's `begin` stays in front
//! of the old entries and its `end` goes behind the new ones, so whatever is
//! decided leaves a table of contents. The reviewer's own older record is
//! taken back first: there is one record, of the entries there were at first.

use std::collections::HashSet;

use crate::toc::{TocRegion, inserted_by, region_tail_index, with_paragraph_format_of};
use crate::tracked::{mark_change, stamp_inserted, tracked_delete_span};
use crate::{
    Block, BlockPath, DocumentTree, Field, FieldSpan, Paragraph, PathStep, ReviewStamp, Revision,
    RevisionKind, RevisionPick, RevisionSlot,
};

impl DocumentTree {
    /// [`Self::regenerate_tocs`], recorded by `review`.
    pub fn with_tocs_recorded(
        &self,
        page_of: &dyn Fn(usize) -> Option<String>,
        review: ReviewStamp<'_>,
    ) -> (Self, bool) {
        let regions = self.toc_regions();
        if regions.is_empty() {
            return (self.clone(), false);
        }
        let (mut doc, mut changed) = self.with_toc_bookmarks(&regions);
        /* Last first: the ones in front keep their places. */
        for i in (0..regions.len()).rev() {
            if let Some(next) = doc.with_toc_recorded(i, page_of, review) {
                doc = next;
                changed = true;
            }
        }
        (doc, changed)
    }

    /// The table of contents `i` of this tree up to date; `None` when it is.
    fn with_toc_recorded(
        &self,
        i: usize,
        page_of: &dyn Fn(usize) -> Option<String>,
        review: ReviewStamp<'_>,
    ) -> Option<Self> {
        let region = |doc: &Self| doc.toc_regions().into_iter().nth(i).filter(|r| r.closed);
        let r = region(self)?;
        let switches = Self::toc_switches_of(&r);
        let entries = self.toc_entries(&switches, page_of);
        let (styled, style) = self.with_toc_style(&switches);
        let shows = |doc: &Self| {
            let r = region(doc);
            r.is_some_and(|r| doc.toc_shows(&r, &switches, &entries, style.as_deref()))
        };
        if shows(&styled.with_own_toc_changes(&r, review.author, true)) {
            return None;
        }
        /* One the reviewer put in stays an insertion. */
        let old = self.paragraphs_between(r.first, r.last);
        if self.toc_is_inserted(&r) && inserted_by(&old).is_some_and(|(by, _)| by == review.author)
        {
            let (doc, changed) = self.regenerated(std::slice::from_ref(&r), page_of);
            return changed.then_some(doc);
        }
        let first = styled.with_own_toc_changes(&r, review.author, false);
        if shows(&first) {
            return Some(first);
        }
        let r = region(&first)?;
        let new = first.toc_entry_paragraphs(&r, &switches, &entries, style.as_deref());
        first.with_toc_result_recorded(&r, new, review)
    }

    /// This tree with the pending changes `author` made to the result of `r`
    /// accepted or taken back.
    fn with_own_toc_changes(&self, r: &TocRegion, author: &str, accept: bool) -> Self {
        let from = match self.blocks.get(r.first as usize) {
            Some(Block::Paragraph(p)) => p.fields.get(r.field_index).map_or(0, |f| f.start),
            _ => return self.clone(),
        };
        let inside = |b: u32, slot: RevisionSlot, rev: &Revision| match slot {
            RevisionSlot::Text(_) => {
                (b > r.first || rev.start >= from) && (b < r.last || rev.end <= r.tail_end)
            }
            RevisionSlot::Mark(_) => b < r.last,
            RevisionSlot::Props => b < r.last || !r.tail_kept,
            _ => false,
        };
        let picked: HashSet<_> = self
            .revision_entries()
            .into_iter()
            .filter(|e| e.at.story.is_body() && e.revision.author == author)
            .filter(|e| match e.at.path.steps.as_slice() {
                [PathStep::Block(b)] => {
                    (r.first..=r.last).contains(b) && inside(*b, e.at.slot, &e.revision)
                }
                _ => false,
            })
            .map(|e| e.at)
            .collect();
        match picked.is_empty() {
            true => self.clone(),
            false => self.resolve_revisions(accept, &RevisionPick::Only(picked)),
        }
    }

    /// This tree with `new` in the place of the result of `r`, recorded.
    fn with_toc_result_recorded(
        &self,
        r: &TocRegion,
        new: Vec<Paragraph>,
        review: ReviewStamp<'_>,
    ) -> Option<Self> {
        let mark = |kind| mark_change(kind, review.author, review.date);
        let mut new: Vec<Paragraph> = new
            .into_iter()
            .filter_map(|p| {
                let stamped = stamp_inserted(&Block::Paragraph(p), review.author, review.date);
                let Block::Paragraph(mut p) = stamped else {
                    return None;
                };
                p.mark_revisions = vec![mark(RevisionKind::Insert)];
                Some(p)
            })
            .collect();
        if new.is_empty() {
            return None;
        }
        let ends_section = |b: u32| {
            let block = self.blocks.get(b as usize);
            matches!(block, Some(Block::Paragraph(p)) if p.section_end.is_some())
        };
        /* The paragraph whose mark is not the result's to delete, and where
        the result ends in it. */
        let with_a_mark = r.tail_kept && r.tail_end == 0;
        let owner = if with_a_mark && ends_section(r.last - 1) {
            r.last - 1
        } else {
            r.last
        };
        let mut doc = self.clone();
        for b in r.first..=owner {
            doc = doc.with_paragraph(&BlockPath::top(b), |p| {
                let head = p.fields.get(r.field_index).filter(|_| b == r.first);
                let from = head.map_or(0, |f| f.start);
                let to = match b == r.last {
                    true => r.tail_end,
                    false => p.text.len() as u32,
                };
                tracked_delete_span(p, from, to, review.author, review.date);
                let kinds = |m: &Revision| m.kind == RevisionKind::Delete;
                if b < owner && !p.mark_revisions.iter().any(kinds) {
                    p.mark_revisions.push(mark(RevisionKind::Delete));
                }
            })?;
        }
        if with_a_mark && owner == r.last {
            /* Every old entry goes with its mark, every new one brings one. */
            let count = new.len() as u32;
            let mut blocks = doc.blocks.clone();
            for (k, p) in new.into_iter().enumerate() {
                blocks.insert(r.last as usize + k, Block::Paragraph(p));
            }
            doc.blocks = blocks;
            doc.remap_block_splice(&[], r.last, 0, count);
            return Some(doc);
        }
        /* The last old entry shares its paragraph with what stands behind the
        result: the first new one goes in there, behind it. */
        let Some(Block::Paragraph(was)) = self.blocks.get(owner as usize) else {
            return None;
        };
        let Some(Block::Paragraph(p)) = doc.blocks.get(owner as usize) else {
            return None;
        };
        let mut p = p.clone();
        let cut = match owner == r.last {
            true => r.tail_end,
            false => p.text.len() as u32,
        };
        let head_start = (r.first == owner)
            .then(|| p.fields.get(r.field_index).map(|f| f.start))
            .flatten();
        let tail = match owner == r.last {
            true => Some(p.fields.remove(region_tail_index(&p, head_start)?)),
            false => None,
        };
        let head = head_start.and_then(|_| {
            let at = |f: &Field| f.span == Some(FieldSpan::Head);
            let i = p.fields.iter().position(at)?;
            Some(p.fields.remove(i))
        });
        let (left, right) = p.split_at(cut);
        let mut line = vec![joined(&left, &new.remove(0), review)];
        line.append(&mut new);
        let tail_at = if r.tail_kept && owner == r.last {
            line.push(right);
            0
        } else {
            let last = line.pop()?;
            let end = last.text.len() as u32;
            let mut end_piece = with_paragraph_format_of(last.concat(&right), &last);
            end_piece.mark_style = was.mark_style.clone();
            if line.is_empty() || left.text.is_empty() {
                end_piece.props.change = None;
                end_piece.direct_overrides.change = None;
                end_piece.settle_props_change(was, Some(review));
            }
            line.push(end_piece);
            end
        };
        if let Some(head) = head {
            let end = line[0].text.len() as u32;
            line[0].fields.push(Field { end, ..head });
        }
        if let Some(tail) = tail {
            line.last_mut()?.fields.push(Field {
                start: 0,
                end: tail_at,
                ..tail
            });
        }
        for p in &mut line {
            p.fields.sort_by_key(|f| (f.start, f.span.is_none()));
            p.dirty = true;
        }
        let count = line.len() as u32;
        let mut blocks = doc.blocks.clone();
        blocks.remove(owner as usize);
        for (k, p) in line.into_iter().enumerate() {
            blocks.insert(owner as usize + k, Block::Paragraph(p));
        }
        doc.blocks = blocks;
        if count > 1 {
            doc.remap_paragraph_split(&BlockPath::top(owner), cut);
            doc.remap_block_splice(&[], owner + 1, 0, count - 2);
        }
        Some(doc)
    }

    /// A table of contents nothing is left of goes whole: a field nobody sees
    /// would come back with the next update. `before` is the tree in front of
    /// the change; `goes` is asked about its region.
    pub(crate) fn drop_emptied_tocs(&mut self, before: &Self, goes: impl Fn(&TocRegion) -> bool) {
        if !self.has_toc() {
            return;
        }
        let (was, now) = (before.toc_regions(), self.toc_regions());
        if was.len() != now.len() {
            return;
        }
        let emptied: Vec<&TocRegion> = was
            .iter()
            .zip(&now)
            .filter(|(w, n)| n.closed && self.is_empty_toc(n) && !before.is_empty_toc(w) && goes(w))
            .map(|(_, n)| n)
            .collect();
        for r in emptied {
            for b in [r.first, r.last] {
                let next = self.with_paragraph(&BlockPath::top(b), |p| {
                    p.fields.retain(Field::is_local);
                });
                if let Some(next) = next {
                    *self = next;
                }
            }
        }
    }

    fn is_empty_toc(&self, r: &TocRegion) -> bool {
        (r.first..=r.last).all(|b| match self.blocks.get(b as usize) {
            Some(Block::Paragraph(p)) => {
                let head = p.fields.get(r.field_index).filter(|_| b == r.first);
                let to = match b == r.last {
                    true => r.tail_end,
                    false => p.text.len() as u32,
                };
                to <= head.map_or(0, |f| f.start)
            }
            _ => false,
        })
    }

    /// Whether the table of contents of `r` was put in with review mode on:
    /// the mark at one of its ends is inserted too.
    pub(crate) fn toc_is_inserted(&self, r: &TocRegion) -> bool {
        let inserted = |b: u32| match self.blocks.get(b as usize) {
            Some(Block::Paragraph(p)) => {
                let kinds = |m: &Revision| m.kind == RevisionKind::Insert;
                p.mark_revisions.iter().any(kinds)
            }
            _ => false,
        };
        inserted(r.last) || r.first.checked_sub(1).is_some_and(inserted)
    }
}

/// The new entry `new` behind the old one, `left`, in one paragraph.
fn joined(left: &Paragraph, new: &Paragraph, review: ReviewStamp<'_>) -> Paragraph {
    let mut p = with_paragraph_format_of(left.concat(new), new);
    p.mark_style = left.mark_style.clone();
    if !left.text.is_empty() {
        p.settle_props_change(left, Some(review));
    }
    p
}
