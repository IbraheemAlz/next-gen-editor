//! Issue #1095 — new results of fields in review mode.
//!
//! The new result stands behind the old one inside the field, the old one
//! deleted and the new one inserted, so that the field shows one of them
//! whatever is decided. The rules are the other recorders': what the reviewer
//! inserted is edited, not recorded; there is one record, of the result there
//! was at first, and none once the field shows that one again. What a save
//! brings up to date by itself (a date, a page number) changes no document
//! and is not recorded.
//!
//! A file has no mark for a code that changed. The field with the old code is
//! deleted whole, and behind it stands the field again, with the new code and
//! what the old one showed ([`DocumentTree::tracked_set_field_instruction`]).

use std::borrow::Cow;

use crate::revisions::remove_text;
use crate::tracked::{insert_behind, mark_change, split_revisions, tracked_delete_span, union};
use crate::tracked_sort::exists_once;
use crate::{
    Block, BlockPath, DocumentTree, Field, MarkerRole, Paragraph, ReviewStamp, Revision,
    RevisionKind, RevisionPick, SourceMarker, SourceMarkup, TextEdit,
};

/// How a new result takes the place of the old one.
#[derive(Clone, Copy)]
pub(crate) enum NewResult<'a> {
    /// By itself, as a save writes a date: a result somebody changed in
    /// review mode is theirs and stays.
    Unasked,
    /// By a command; tracked changes inside the old result go with it.
    Replaces,
    /// By a command in review mode.
    Recorded(ReviewStamp<'a>),
}

impl<'a> NewResult<'a> {
    pub(crate) fn asked(review: Option<ReviewStamp<'a>>) -> Self {
        review.map_or(Self::Replaces, Self::Recorded)
    }

    /// The result `field` of `p` shows, when it can take a new one: a field
    /// tracked as deleted takes none.
    pub(crate) fn shown<'p>(self, p: &'p Paragraph, field: &Field) -> Option<Cow<'p, str>> {
        let (s, e) = (field.start, field.end);
        if matches!(self, Self::Unasked) && p.revisions.iter().any(|r| cuts(r, s, e)) {
            return None;
        }
        let shown = p.live_text(s, e);
        (!shown.is_empty()).then_some(shown)
    }

    /// Give `[s, e)` of `p`, the result of a local field, the text `value`.
    /// Answers the edits, for the comments anchored in the paragraph.
    pub(crate) fn put(self, p: &mut Paragraph, s: u32, e: u32, value: &str) -> Vec<TextEdit> {
        if let Self::Recorded(review) = self
            && !inserted_by(p, s, e, review.author)
        {
            return record(p, s, e, value, review);
        }
        /* A record of a part of the old result says nothing about the new
        one: only what covers the whole field goes on over it. */
        p.revisions = std::mem::take(&mut p.revisions)
            .into_iter()
            .flat_map(|r| match cuts(&r, s, e) {
                true => outside(r, s, e),
                false => vec![r],
            })
            .collect();
        *p = p.with_spliced_range(s, e, value);
        vec![TextEdit {
            at: s,
            removed: e - s,
            inserted: value.len() as u32,
        }]
    }
}

/// Whether `r` changes the text of a part of `[s, e)` or of all of it.
fn cuts_into(r: &Revision, s: u32, e: u32) -> bool {
    r.kind != RevisionKind::FormatChange && r.start < e && s < r.end
}

/// Whether `r` changes the text of a part of `[s, e)` and not of all of it.
fn cuts(r: &Revision, s: u32, e: u32) -> bool {
    cuts_into(r, s, e) && !(r.start <= s && e <= r.end)
}

/// The parts of `r` in front of `s` and behind `e`.
fn outside(r: Revision, s: u32, e: u32) -> Vec<Revision> {
    let (before, _) = split_revisions(std::slice::from_ref(&r), s);
    let (_, after) = split_revisions(std::slice::from_ref(&r), e);
    let after = after.into_iter().map(|r| Revision {
        start: r.start + e,
        end: r.end + e,
        ..r
    });
    before.into_iter().chain(after).collect()
}

/// Issue #1432 — the records of `p` when `[s, e)`, all that a content control
/// holds, gives way to a new value: one of a part of the old value says nothing
/// about the new one, and neither does the deletion of just that value. What
/// was inserted with the whole value goes on over the new one, and so does a
/// deletion that reaches past the control.
pub(crate) fn make_way(p: &mut Paragraph, s: u32, e: u32) {
    let stays = |r: &Revision| {
        let apart = r.end <= s || e <= r.start;
        let around = r.start <= s && e <= r.end;
        let struck = matches!(r.kind, RevisionKind::Delete | RevisionKind::MoveFrom);
        apart || (around && !(struck && (r.start, r.end) == (s, e)))
    };
    p.revisions = std::mem::take(&mut p.revisions)
        .into_iter()
        .flat_map(|r| match stays(&r) {
            true => vec![r],
            false => outside(r, s, e),
        })
        .collect();
}

/// Whether `author` inserted all of `[s, e)` in review mode.
fn inserted_by(p: &Paragraph, s: u32, e: u32, author: &str) -> bool {
    let own = p
        .revisions
        .iter()
        .filter(|r| r.kind == RevisionKind::Insert && r.author == author);
    union(own.map(|r| (r.start, r.end)))
        .iter()
        .any(|&(a, b)| a <= s && e <= b)
}

fn record(
    p: &mut Paragraph,
    s: u32,
    mut e: u32,
    value: &str,
    review: ReviewStamp<'_>,
) -> Vec<TextEdit> {
    let own = |r: &&Revision, kind| r.kind == kind && r.author == review.author;
    let clipped = |r: &Revision| (r.start.max(s), r.end.min(e));
    let mine = union(
        p.revisions
            .iter()
            .filter(|r| own(r, RevisionKind::Insert))
            .map(clipped),
    );
    let mut edits: Vec<TextEdit> = Vec::new();
    for &(a, b) in mine.iter().rev() {
        edits.push(remove_text(p, a, b));
        e -= b - a;
    }
    /* What it showed at first: the reviewer's own deletion of it is taken
    back, when nobody else changed it. */
    let mut touching = p.revisions.iter().filter(|r| cuts_into(r, s, e));
    let at_first = p.text.get(s as usize..e as usize) == Some(value)
        && touching.all(|r| own(&r, RevisionKind::Delete));
    if at_first {
        take_back_deletion(p, s, e);
        return edits;
    }
    edits.extend(tracked_delete_span(p, s, e, review.author, review.date));
    if value.is_empty() {
        return edits;
    }
    let style = p.spans.iter().find(|r| r.start < e && s < r.end);
    let style = style.map(|r| r.style.for_typing()).unwrap_or_default();
    edits.push(insert_behind(p, (s, e), value, &[(0, style)], review));
    /* A field inside the old result stays with it. */
    let end = e + value.len() as u32;
    for f in &mut p.fields {
        if f.is_local() && s < f.start && f.end == end {
            f.end = e;
        }
    }
    edits
}

/// `[s, e)` of `p` is deleted no more.
fn take_back_deletion(p: &mut Paragraph, s: u32, e: u32) {
    p.revisions = std::mem::take(&mut p.revisions)
        .into_iter()
        .flat_map(
            |r| match r.kind == RevisionKind::Delete && r.start < e && s < r.end {
                true => outside(r, s, e),
                false => vec![r],
            },
        )
        .collect();
    p.dirty = true;
}

impl DocumentTree {
    /// [`Self::set_field_instruction_at`] with review mode on (module docs).
    /// A field the reviewer inserted is edited; when it is again what the one
    /// it replaced was, that one is back and nothing is recorded. Answers
    /// where the field with the new code starts, `None` when the change
    /// cannot be recorded: a field over several paragraphs, a deleted one, one
    /// whose result holds something a document has once.
    pub fn tracked_set_field_instruction(
        &self,
        path: &BlockPath,
        index: usize,
        instruction: &str,
        review: ReviewStamp<'_>,
    ) -> Option<(Self, u32)> {
        let p = self.paragraph_at_path(path)?;
        let f = p.fields.get(index).filter(|f| f.is_local())?;
        let code = f.normalized_code(instruction).ok()?;
        let (s, e) = (f.start, f.end);
        let again = self.field_again(p, index, &code)?;
        let mut changed = p.clone();
        let (starts, edits) = if !inserted_by(p, s, e, review.author) {
            if again.inline_objects.iter().any(|o| exists_once(o, 0)) {
                return None;
            }
            let mut edits = vec![put_behind(&mut changed, index, again, review)];
            edits.extend(tracked_delete_span(
                &mut changed,
                s,
                e,
                review.author,
                review.date,
            ));
            let gone: u32 = edits[1..].iter().map(|e| e.removed).sum();
            (e - gone, edits)
        } else if let Some(was) = self.field_it_replaced(p, s, &again, review.author) {
            let edit = remove_text(&mut changed, s, e);
            take_back_deletion(&mut changed, was, s);
            (was, vec![edit])
        } else {
            return Some((self.set_field_instruction_at(path, index, &code)?, s));
        };
        let mut next = self.clone();
        crate::mutate_paragraph_in_top(&mut next.blocks, path, |p| *p = changed)?;
        for edit in edits {
            next.remap_text_edit_record(path, edit);
        }
        Some((next, starts))
    }

    /// Field `index` of `p` with `code`, as a paragraph of its own that shows
    /// what the field shows (without what somebody deleted in it), and without
    /// the bookmarks and other markup there can only be one of. `None` when
    /// all of it is deleted.
    fn field_again(&self, p: &Paragraph, index: usize, code: &str) -> Option<Paragraph> {
        let (s, e) = (p.fields[index].start, p.fields[index].end);
        let inside = fields_in(p, index);
        let mut alone = p.with_field_instruction(index, code);
        let mut kept = inside.iter();
        alone.fields.retain(|_| kept.next() == Some(&true));
        let (field, _) = alone.split_at(s).1.split_at(e - s);
        let mut doc = self.with_blocks([Block::Paragraph(field)].into_iter().collect());
        doc.comment_ranges.clear();
        let main = inside[..index].iter().filter(|inside| **inside).count();
        let doc = doc.with_field_code_spelled(&BlockPath::top(0), main);
        let (doc, _) = doc.resolve_own_revisions(true, &RevisionPick::All);
        let mut field = doc.blocks.get(0)?.as_paragraph()?.clone();
        field.bookmarks.clear();
        field.body_xml = None;
        if let Some(markup) = field.source_markup.as_deref_mut() {
            markup.markers.retain(|m| m.role == MarkerRole::Break);
        }
        (!field.text.is_empty()).then_some(field)
    }

    /// Where the field starts that `author` replaced by the one at `s`, when
    /// `again` is that very field.
    fn field_it_replaced(
        &self,
        p: &Paragraph,
        s: u32,
        again: &Paragraph,
        author: &str,
    ) -> Option<u32> {
        let whole = |f: &&Field| f.start == 0 && f.end as usize == again.text.len();
        let code = &again.fields.iter().find(whole)?.instruction;
        let mut fields = p.fields.iter();
        let index = fields.position(|f| f.is_local() && f.end == s && f.instruction == *code)?;
        let from = p.fields[index].start;
        let mut deleted = 0;
        for r in p.revisions.iter().filter(|r| cuts_into(r, from, s)) {
            if r.kind != RevisionKind::Delete || r.author != author {
                return None;
            }
            deleted += r.end.min(s) - r.start.max(from);
        }
        let mut was = p.clone();
        was.revisions
            .retain(|r| r.kind == RevisionKind::FormatChange);
        let was = self.field_again(&was, index, code)?;
        let codes = |p: &Paragraph| -> Vec<(u32, u32, String)> {
            let field = |f: &Field| (f.start, f.end, f.instruction.clone());
            p.fields.iter().map(field).collect()
        };
        let same = deleted == s - from
            && was.text == again.text
            && was.spans == again.spans
            && was.hyperlinks == again.hyperlinks
            && was.inline_objects == again.inline_objects
            && codes(&was) == codes(again);
        same.then_some(from)
    }
}

/// Per field of `p`: whether it is field `index` or stands in its result. Of
/// two fields over the same text the first is the inner one, as the reader
/// names them.
fn fields_in(p: &Paragraph, index: usize) -> Vec<bool> {
    let (s, e) = (p.fields[index].start, p.fields[index].end);
    let inside = |(i, f): (usize, &Field)| {
        f.is_local() && s <= f.start && f.end <= e && (i <= index || (f.start, f.end) != (s, e))
    };
    p.fields.iter().enumerate().map(inside).collect()
}

/// Put `again` ([`DocumentTree::field_again`]) behind field `index` of `p` as
/// `review`'s insertion. What stands around that field (a link, another field,
/// a comment) or at its end (the end of a bookmark) stands around and at the
/// end of the new one too. Answers the edit for the comments.
fn put_behind(
    p: &mut Paragraph,
    index: usize,
    mut again: Paragraph,
    review: ReviewStamp<'_>,
) -> TextEdit {
    let (at, len) = (p.fields[index].end, again.text.len() as u32);
    let before = &p.text[..at as usize];
    let last = before.char_indices().next_back().map_or(0, |(i, _)| i) as u32;
    let inside = fields_in(p, index);
    let next = inside.iter().rposition(|i| *i).map_or(0, |i| i + 1);
    let mut fields = std::mem::take(&mut p.fields);
    for (f, inside) in fields.iter_mut().zip(inside) {
        if !inside && f.start >= at {
            f.start += len;
        }
        if !inside && f.end >= at {
            f.end += len;
        }
    }
    let new = std::mem::take(&mut again.fields).into_iter();
    let new = new.map(|f| Field {
        start: f.start + at,
        end: f.end + at,
        ..f
    });
    fields.splice(next..next, new);
    let (mut front, back) = p.split_at(at);
    if let Some(markup) = front.source_markup.as_deref_mut() {
        let stays = |m: &SourceMarker| m.at < at || m.role == MarkerRole::Break;
        let ends = markup.markers.iter().filter(|m| !stays(m)).cloned();
        let ends: Vec<SourceMarker> = ends.map(|m| SourceMarker { at: len, ..m }).collect();
        markup.markers.retain(stays);
        let markup = again.source_markup.get_or_insert_with(|| {
            Box::new(SourceMarkup {
                text_len: len,
                ..SourceMarkup::default()
            })
        });
        markup.markers.extend(ends);
    }
    *p = front.concat(&again).concat(&back);
    p.fields = fields;
    p.revisions.push(Revision {
        start: at,
        end: at + len,
        ..mark_change(RevisionKind::Insert, review.author, review.date)
    });
    TextEdit {
        at: last,
        removed: at - last,
        inserted: at - last + len,
    }
}

impl Paragraph {
    /// The text of `[s, e)` nobody deleted in review mode.
    pub(crate) fn live_text(&self, s: u32, e: u32) -> Cow<'_, str> {
        let (s, e) = (self.snap_offset(s), self.snap_offset(e));
        let piece = |a: u32, b: u32| self.text.get(a as usize..b as usize).unwrap_or("");
        match self.live_ranges(s, e).as_slice() {
            [] => Cow::Borrowed(""),
            [(a, b)] => Cow::Borrowed(piece(*a, *b)),
            parts => Cow::Owned(parts.iter().map(|&(a, b)| piece(a, b)).collect()),
        }
    }
}
