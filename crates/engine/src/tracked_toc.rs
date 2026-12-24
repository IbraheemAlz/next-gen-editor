//! Issue #1095 — a table of contents brought up to date in review mode.
//!
//! Its result is paragraphs, so the old entries are deleted and the new ones
//! inserted as paragraphs: text and marks. In Word's own files the field ends
//! at the start of a paragraph behind the last entry, and every entry goes or
//! comes whole. Where the last entry shares its paragraph with something that
//! stays (the field's own end, text behind it, a section break), the last new
//! entry goes in front of the old one there, so that paragraph keeps its mark.
//! The field's `begin` stays in front of everything and its `end` behind it, so
//! whatever is decided leaves a table of contents. The reviewer's own older
//! record is taken back first: there is one record, of the entries there were
//! at first.

use std::collections::HashSet;

use crate::fields::for_each_paragraph_deep;
use crate::nesting::for_each_paragraph_nested;
use crate::toc::{TocPlace, TocRegion, inserted_by, is_toc_bookmark};
use crate::tracked::{mark_change, stamp_inserted, tracked_delete_span};
use crate::{
    Block, BlockPath, DocumentTree, Field, FieldSpan, Paragraph, PathStep, ReviewStamp, Revision,
    RevisionKind, RevisionPick, RevisionSlot,
};

impl TocRegion {
    /// The bytes of `p`, its paragraph `b`, that are in its result.
    fn reach(&self, b: u32, p: &Paragraph) -> (u32, u32) {
        let from = if b == self.first { self.begin } else { 0 };
        let to = match b == self.last {
            true => self.tail_end,
            false => p.text.len() as u32,
        };
        (from, to)
    }
}

impl DocumentTree {
    /// This tree after a rejection: a mark that was made for a list of
    /// contents ([`crate::Bookmark::id`]: no file has it yet) goes with the
    /// last thing that names it, so its heading is as it was.
    pub(crate) fn without_unnamed_toc_marks(self) -> Self {
        let mut marks: Vec<(BlockPath, String)> = Vec::new();
        for_each_paragraph_deep(&self.blocks, &mut |path, p| {
            let made = |b: &&crate::Bookmark| b.id.is_none() && is_toc_bookmark(&b.name);
            for b in p.bookmarks.iter().filter(made) {
                marks.push((path.clone(), b.name.clone()));
            }
        });
        if marks.is_empty() {
            return self;
        }
        let mut named: HashSet<String> = HashSet::new();
        for (_, blocks) in self.stories() {
            for_each_paragraph_nested(blocks, &mut |_, p| {
                let places = p
                    .hyperlinks
                    .iter()
                    .filter_map(|h| h.target.strip_prefix('#'));
                named.extend(places.map(str::to_owned));
                let words = p
                    .fields
                    .iter()
                    .flat_map(|f| f.instruction.split_whitespace());
                named.extend(words.map(|w| w.trim_matches('"').to_owned()));
            });
        }
        marks.retain(|(_, name)| !named.contains(name));
        let paths: Vec<BlockPath> = marks.iter().map(|(path, _)| path.clone()).collect();
        let gone = |path: &BlockPath, name: &str| marks.iter().any(|(p, n)| p == path && n == name);
        self.with_paragraphs(&paths, |path, p| {
            p.bookmarks
                .retain(|b| b.id.is_some() || !gone(path, &b.name));
        })
        .unwrap_or(self)
    }

    /// [`Self::regenerate_tocs`], recorded by `review`.
    pub fn with_tocs_recorded(
        &self,
        page_of: &dyn Fn(TocPlace) -> Option<String>,
        review: ReviewStamp<'_>,
    ) -> (Self, bool) {
        let regions = self.toc_regions();
        if regions.is_empty() {
            return (self.clone(), false);
        }
        let (mut doc, mut changed) = self.with_toc_bookmarks(&regions, None);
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
        page_of: &dyn Fn(TocPlace) -> Option<String>,
        review: ReviewStamp<'_>,
    ) -> Option<Self> {
        let region = |doc: &Self| {
            let found = doc.toc_regions().into_iter().nth(i);
            found.filter(TocRegion::is_updated)
        };
        let r = region(self)?;
        let switches = Self::toc_switches_of(&r);
        let entries = self.toc_entries(&switches, page_of);
        let (styled, styles) = self.with_toc_styles(&switches, &entries);
        let shows = |doc: &Self| doc.toc_shows(i, &switches, &entries, &styles);
        if shows(&styled.with_own_toc_changes(&r, review.author, true)) {
            return None;
        }
        /* One the reviewer put in stays an insertion. */
        let old = self.paragraphs_between(r.first, r.last);
        if self.toc_is_inserted(&r) && inserted_by(&old).is_some_and(|(by, _)| by == review.author)
        {
            let (doc, changed) = self.regenerate_tocs_at(Some(r.first), page_of);
            return changed.then_some(doc);
        }
        let first = styled.with_own_toc_changes(&r, review.author, false);
        if shows(&first) {
            return Some(first);
        }
        let r = region(&first)?;
        let new = first.toc_entry_paragraphs(&r, &switches, &entries, &styles);
        first.with_toc_result_recorded(&r, new, review)
    }

    /// This tree with the pending changes `author` made to the result of `r`
    /// accepted or taken back.
    fn with_own_toc_changes(&self, r: &TocRegion, author: &str, accept: bool) -> Self {
        let inside = |b: u32, slot: RevisionSlot, rev: &Revision| match slot {
            RevisionSlot::Text(_) => {
                (b > r.first || rev.start >= r.begin) && (b < r.last || rev.end <= r.tail_end)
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
                    (r.first..=r.last).contains(b) && inside(*b, e.at.slot, e.revision)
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
                let p = stamp_inserted(&Block::Paragraph(p), review.author, review.date);
                Some(Paragraph {
                    mark_revisions: vec![mark(RevisionKind::Insert)],
                    ..p.as_paragraph()?.clone()
                })
            })
            .collect();
        let entry = new.first()?.clone();
        let owner = r.result_last();
        let shares = self.toc_shares_its_last_mark(r);
        let paragraph = |b: u32| self.blocks.get(b as usize).and_then(Block::as_paragraph);
        let (first, was) = (paragraph(r.first)?, paragraph(owner)?);
        let start = r.begin;
        let mut doc = self.clone();
        for b in r.first..=owner {
            doc = doc.with_paragraph(&BlockPath::top(b), |p| {
                let from = if b == r.first { start } else { 0 };
                let to = match b == r.last {
                    true => r.tail_end,
                    false => p.text.len() as u32,
                };
                tracked_delete_span(p, from, to, review.author, review.date);
                let dead = |m: &Revision| m.kind == RevisionKind::Delete;
                if (b < owner || !shares) && !p.mark_revisions.iter().any(dead) {
                    p.mark_revisions.push(mark(RevisionKind::Delete));
                }
            })?;
        }
        if shares {
            let last = new.last_mut()?;
            last.keep_attachments_of(was);
            last.settle_props_change(was, Some(review));
        }
        if start > 0 {
            /* The text in front of the field stays, in the look of the first
            entry behind it. */
            let led = |p: &mut Paragraph| {
                *p = p.clone().with_look_of(&entry);
                p.keep_attachments_of(first);
                p.settle_props_change(first, Some(review));
            };
            if !shares || owner > r.first {
                doc = doc.with_paragraph(&BlockPath::top(r.first), led)?;
            } else if new.len() > 1 {
                led(&mut new[0]);
            }
        }
        if shares {
            return doc.with_shared_entry(r, new, mark(RevisionKind::Insert));
        }
        let count = new.len() as u32;
        doc.insert_paragraphs(owner + 1, new);
        doc.remap_block_splice(&[], owner + 1, 0, count);
        Some(doc)
    }

    /// `new` in front of the struck last entry of `r` in the paragraph it
    /// shares ([`Self::toc_shares_its_last_mark`]): the last new one in that
    /// paragraph, the others in front of it in their own. Text behind the
    /// field gets a paragraph for itself, parted by the mark `inserted`.
    fn with_shared_entry(
        mut self,
        r: &TocRegion,
        mut new: Vec<Paragraph>,
        inserted: Revision,
    ) -> Option<Self> {
        let owner = r.result_last();
        let p = self.blocks.get(owner as usize)?.as_paragraph()?;
        let one = owner == r.first;
        /* The end of the field stays behind the old entry, and in front of
        the text that gets a paragraph for itself. */
        let (p, behind) = match r.tail_kept && owner == r.last {
            true => {
                let (mut left, mut right) = p.split_beside_end(r.tail_end, r.tail_index);
                left.mark_revisions = vec![inserted];
                right.bookmarks = std::mem::take(&mut left.bookmarks);
                (left, Some(right))
            }
            false => (p.clone(), None),
        };
        let from = if one { r.begin } else { 0 };
        let (lead, mut rest) = match one {
            true => p.split_beside_end(from, r.field_index),
            false => (Paragraph::default(), p),
        };
        let head = match one {
            true => {
                let begins = |f: &Field| f.span == Some(FieldSpan::Head) && f.start == 0;
                let i = rest.fields.iter().position(begins)?;
                Some(rest.fields.remove(i))
            }
            false => None,
        };
        let last = new.pop()?;
        let alone = new.is_empty();
        let shared = match new.first_mut().filter(|_| one) {
            _ if alone => lead.concat(&last).concat(&rest),
            Some(entry) => {
                *entry = lead.concat(entry).with_look_of(entry);
                last.concat(&rest)
            }
            None => last.concat(&rest),
        };
        let mut shared = shared.with_look_of(&last);
        if !alone || from == 0 {
            shared.keep_source_of(&rest, true);
        }
        let ends_at = shared.text.len() as u32;
        let (others, joined) = (new.len() as u32, last.text.len() as u32);
        new.push(shared);
        if let Some(head) = head {
            let (start, end) = (from, new[0].text.len() as u32);
            new[0].fields.push(Field { start, end, ..head });
        }
        let parted = behind.is_some();
        new.extend(behind);
        for p in &mut new {
            crate::fields::sort_fields(&mut p.fields);
            p.dirty = true;
        }
        self.blocks.remove(owner as usize);
        self.insert_paragraphs(owner, new);
        /* The anchors go where their text went. */
        if one && !alone {
            self.remap_paragraph_split(&BlockPath::top(owner), from);
            self.remap_block_splice(&[], owner + 1, 0, others - 1);
        } else {
            self.remap_block_splice(&[], owner, 0, others);
        }
        let shared = BlockPath::top(owner + others);
        self.remap_text_edit(&shared, if alone { from } else { 0 }, 0, joined);
        if parted {
            self.remap_paragraph_split(&shared, ends_at);
        }
        Some(self)
    }

    fn insert_paragraphs(&mut self, at: u32, new: Vec<Paragraph>) {
        for (k, p) in new.into_iter().enumerate() {
            self.blocks.insert(at as usize + k, Block::Paragraph(p));
        }
    }

    /// A table of contents nothing is left of goes whole: a field nobody sees
    /// would come back with the next update ([`Self::with_whole_fields`]; here
    /// it goes before the marks are decided, so that its paragraphs vanish as
    /// if it had not been there). `before` is the tree in front of the change;
    /// `goes` is asked about its region.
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
        /* From behind: the indexes in front stay what they are. */
        for r in emptied.into_iter().rev() {
            for (b, i) in [(r.last, r.tail_index), (r.first, r.field_index)] {
                let next = self.with_paragraph(&BlockPath::top(b), |p| {
                    p.fields.remove(i);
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
                let (from, to) = r.reach(b, p);
                to <= from
            }
            _ => false,
        })
    }

    /// Whether accepting `pick` takes the marks between the ends of `r`: an
    /// empty line of a list is still a line of it.
    pub(crate) fn toc_marks_go(&self, r: &TocRegion, pick: &RevisionPick) -> bool {
        (r.first..r.last).all(|b| {
            let path = BlockPath::top(b);
            self.paragraph_at_path(&path).is_some_and(|p| {
                let mut marks = p.mark_revisions.iter().enumerate();
                marks.any(|(j, m)| {
                    matches!(m.kind, RevisionKind::Delete | RevisionKind::MoveFrom)
                        && pick.mark(&path, j)
                })
            })
        })
    }

    /// Whether the table of contents that field `i` of body block `b` begins
    /// has no other text than the entries review mode recorded: an update
    /// filled an empty one.
    pub(crate) fn toc_came_empty(&self, b: u32, i: usize) -> bool {
        let new = |r: &&Revision| r.kind == RevisionKind::Insert;
        let holds_new = |r: &TocRegion, b: u32| match self.blocks.get(b as usize) {
            Some(Block::Paragraph(p)) => {
                let came = p.revisions.iter().filter(new).map(|r| (r.start, r.end));
                let came: Vec<(u32, u32)> = came.collect();
                let text = r.reach(b, p);
                (text.0 >= text.1 || crate::tracked::subtract(&[text], &came).is_empty())
                    && (b == r.last || p.mark_revisions.iter().any(|r| new(&r)))
            }
            _ => false,
        };
        self.toc_regions()
            .iter()
            .filter(|r| r.first == b && r.field_index == i && !self.toc_is_inserted(r))
            .any(|r| (r.first..=r.last).all(|b| holds_new(r, b)))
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
