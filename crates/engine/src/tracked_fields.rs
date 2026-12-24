//! Issue #1095 — new results of fields in review mode.
//!
//! The new result stands behind the old one inside the field, the old one
//! deleted and the new one inserted, so that the field shows one of them
//! whatever is decided. The rules are the other recorders': what the reviewer
//! inserted is edited, not recorded; there is one record, of the result there
//! was at first, and none once the field shows that one again. What a save
//! brings up to date by itself (a date, a page number) changes no document
//! and is not recorded.

use std::borrow::Cow;

use crate::revisions::remove_text;
use crate::tracked::{insert_behind, split_revisions, tracked_delete_span, union};
use crate::{Field, Paragraph, ReviewStamp, Revision, RevisionKind, SourceMarkup, TextEdit};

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
        let old_len = p.text.len() as u32;
        *p = p.with_spliced_range(s, e, value);
        let edit = TextEdit {
            at: s,
            removed: e - s,
            inserted: value.len() as u32,
        };
        SourceMarkup::note_replace(&mut p.source_markup, old_len, s, e, edit.inserted);
        vec![edit]
    }
}

/// Whether `r` changes the text of a part of `[s, e)` and not of all of it.
fn cuts(r: &Revision, s: u32, e: u32) -> bool {
    r.kind != RevisionKind::FormatChange
        && r.start < e
        && s < r.end
        && !(r.start <= s && e <= r.end)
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
    let touching = p
        .revisions
        .iter()
        .filter(|r| r.kind != RevisionKind::FormatChange && r.start < e && s < r.end);
    let at_first = p.text.get(s as usize..e as usize) == Some(value)
        && touching.clone().all(|r| own(&r, RevisionKind::Delete));
    if at_first {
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
