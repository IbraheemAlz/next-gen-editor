//! Issues #1131 / #1132 — a field's result that somebody corrected.
//!
//! A date says today's date by itself, on the page and in a saved file. One
//! that was corrected by hand shows what was typed, in both, until the field is
//! updated or the file is opened again: that is Word's rule for every field,
//! the page numbers excepted, which are the page's. A correction made in review
//! mode is a tracked change inside the result, and stays as one.
//!
//! The place in front of a field and the one in front of the first letter of
//! its result are the same byte, and so are the two at its end. A deletion in
//! the result leaves the caret in it ([`ResultEdge`]): what is typed there next
//! is the correction, not text beside the field.

use serde::{Deserialize, Serialize};

use crate::tracked_fields::NewResult;
use crate::{
    BlockPath, DocumentTree, Field, LogicalPos, Paragraph, Revision, RevisionKind, StoryRef,
    Vector, for_each_paragraph_nested, mutate_paragraph_in_top, mutate_paragraph_in_vec,
};

/// The end of a field's result a caret inside it stands at.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultEdge {
    Start,
    End,
}

/// A change of the bytes `[from, to)`, and where the text put in there goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Struck {
    /// They are gone.
    Gone,
    /// They stay, tracked as deleted, and the text stands in front of them.
    Behind,
    /// The same, and it stands behind them.
    InFront,
}

impl Field {
    /// The result was corrected by hand since the field was last worked out.
    pub fn is_by_hand(&self) -> bool {
        self.source.as_deref().is_some_and(|s| s.by_hand)
    }

    /// The result was corrected by hand. Only a field that says its value by
    /// itself has to know, and a page number goes on saying it.
    pub(crate) fn note_by_hand(&mut self) {
        if self.keeps_a_correction() {
            self.source.get_or_insert_default().by_hand = true;
        }
    }

    /// It says its value by itself until somebody corrects it.
    fn keeps_a_correction(&self) -> bool {
        use crate::TypedField as T;
        matches!(
            self.typed(),
            T::Date { .. } | T::Time { .. } | T::FileName { .. } | T::Author
        )
    }

    /// It says a number that only the page knows.
    fn is_number_of_the_page(&self) -> bool {
        use crate::TypedField as T;
        matches!(
            self.typed(),
            T::Page { .. } | T::NumPages { .. } | T::Section { .. } | T::SectionPages { .. }
        )
    }

    fn forget_by_hand(&mut self) {
        if let Some(source) = self.source.as_deref_mut() {
            source.by_hand = false;
            if *source == crate::FieldSource::default() {
                self.source = None;
            }
        }
    }

    /// `r` changes text of its result, and not all of it.
    fn has_inside(&self, r: &Revision) -> bool {
        r.kind != RevisionKind::FormatChange
            && r.start < self.end
            && self.start < r.end
            && !(r.start <= self.start && self.end <= r.end)
    }

    /// Its result holds `[from, to)`.
    fn holds(&self, from: u32, to: u32) -> bool {
        self.is_local() && self.start <= from && to <= self.end
    }
}

impl Paragraph {
    /// A tracked change stands in the result of `field`, and not over all of
    /// it (issue #1131).
    pub fn has_change_inside(&self, field: &Field) -> bool {
        self.revisions.iter().any(|r| field.has_inside(r))
    }

    /// The changes `decided` are accepted: a result they are in is by hand.
    pub(crate) fn note_accepted(&mut self, decided: &[Revision]) {
        for field in self.fields.iter_mut().filter(|f| f.is_local()) {
            if decided.iter().any(|r| field.has_inside(r)) {
                field.note_by_hand();
            }
        }
    }

    /// Of [`Self::live_fields`] those that say their value by themselves, on
    /// the page and in a saved file ([`Self::updates_by_itself`]).
    pub fn self_updating_fields(&self) -> impl Iterator<Item = (usize, &Field)> {
        self.live_fields()
            .filter(|(_, f)| self.updates_by_itself(f))
    }

    /// Whether `field`, one of [`Self::live_fields`], says its value by itself:
    /// not one whose result somebody corrected. A number of the page is the
    /// page's, a tracked change in the stored one or not (issue #1440): a
    /// footer stores one result for all of its pages.
    pub fn updates_by_itself(&self, field: &Field) -> bool {
        (!field.is_by_hand() && !self.has_change_inside(field)) || field.is_number_of_the_page()
    }

    /// The field that says its value by itself and keeps a correction, when
    /// `at` stands between two letters of its result, with its index.
    pub fn correctable_field_at(&self, at: u32) -> Option<(usize, &Field)> {
        self.self_updating_fields()
            .find(|(_, f)| f.start < at && at < f.end && f.keeps_a_correction())
    }

    /// `[from, to)` was changed by hand: the results that hold it are.
    pub(crate) fn note_corrected(&mut self, from: u32, to: u32) {
        let holds = |f: &&mut Field| f.holds(from, to);
        let fields = self.fields.iter_mut().filter(holds);
        fields.for_each(Field::note_by_hand);
    }

    /// What was done to the results of `before` is a tracked change, or was
    /// one and is taken back: no result is by hand that was not.
    pub(crate) fn corrected_in_review(&mut self, before: &[Field]) {
        for (field, was) in self.fields.iter_mut().zip(before) {
            if field.is_by_hand() && !was.is_by_hand() {
                field.forget_by_hand();
            }
        }
    }

    /// The end of a result at which text goes on that is put in the place of
    /// `[from, to)`, and the spaces in what was there. `None`: not at an end of
    /// a result, or nothing of that one is left.
    pub fn result_edge(&self, from: u32, to: u32, struck: Struck) -> Option<(ResultEdge, u32)> {
        if from >= to {
            return None;
        }
        let stays = |f: &&Field| {
            let live = self.live_ranges(f.start, f.end);
            f.holds(from, to) && live.iter().any(|&(a, b)| a < from || to < b)
        };
        let mut around = self.fields.iter().filter(stays).peekable();
        around.peek()?;
        let (mut starts, mut ends) = (false, false);
        for field in around {
            starts |= field.start == from;
            ends |= field.end == to;
        }
        if starts && struck != Struck::InFront {
            return Some((ResultEdge::Start, 0));
        }
        let text = self.text.get(from as usize..to as usize)?;
        let spaces = text.chars().filter(|c| c.is_whitespace()).count() as u32;
        (ends && struck != Struck::Behind).then_some((ResultEdge::End, spaces))
    }

    /// The text `[at, at + len)` was put in at `edge` of a result: it goes into
    /// the result, and into the link over it.
    fn take_into_result(&mut self, at: u32, len: u32, edge: ResultEdge, by_hand: bool) {
        let behind = at + len;
        let here = |f: &Field| match edge {
            ResultEdge::Start => f.is_local() && f.start == behind,
            ResultEdge::End => f.is_local() && f.end == at,
        };
        for i in 0..self.fields.len() {
            if !here(&self.fields[i]) {
                continue;
            }
            let (start, end) = (self.fields[i].start, self.fields[i].end);
            let over = self.hyperlinks.iter_mut();
            let over = over.filter(|l| l.start <= start && end <= l.end);
            match edge {
                ResultEdge::Start => {
                    self.fields[i].start = at;
                    over.filter(|l| l.start == start).for_each(|l| l.start = at);
                }
                ResultEdge::End => {
                    self.fields[i].end = behind;
                    over.filter(|l| l.end == end).for_each(|l| l.end = behind);
                }
            }
            if by_hand {
                self.fields[i].note_by_hand();
            }
        }
        /* In front of the result's text it looks like that text, not like what
        stands in front of the field. */
        let object = self.inline_objects.iter().any(|o| o.at == behind);
        if edge == ResultEdge::Start && !object {
            let look = self.style_at(behind).for_typing();
            *self = self.set_style(at, behind, look);
        }
    }
}

/// How much of `text`, typed on at the end of a result, still corrects it: no
/// more words than were taken out there, `spaces` apart. What follows is the
/// document's own text, which no update may take away. Answers its length, and
/// the spaces left.
pub fn correcting_part(text: &str, spaces: u32) -> (u32, u32) {
    let mut left = spaces;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            let Some(less) = left.checked_sub(1) else {
                return (i as u32, 0);
            };
            left = less;
        }
    }
    (text.len() as u32, left)
}

impl DocumentTree {
    /// Issue #1350 — with `text` as the stored result of the field `index` of
    /// the paragraph `path` in `story`. The field goes on saying its value by
    /// itself. `None`: it has that text already.
    pub fn with_stored_result(
        &self,
        (story, path, index): (&StoryRef, &BlockPath, usize),
        text: &str,
    ) -> Option<Self> {
        self.with_field_results(NewResult::Unasked, |site| {
            let here = site.index == index && site.path == path && site.story == story;
            here.then(|| text.to_owned())
        })
    }

    /// The first `len` bytes of the text just put in at `at`, at `edge` of a
    /// field's result, belong to the result. `by_hand`: the text is not a
    /// tracked change.
    pub fn with_text_in_result(
        &self,
        at: &LogicalPos,
        len: u32,
        edge: ResultEdge,
        by_hand: bool,
    ) -> Self {
        let mut out = self.clone();
        if len > 0 {
            let _ = mutate_paragraph_in_top(&mut out.blocks, &at.path, |p| {
                p.take_into_result(at.offset, len, edge, by_hand);
            });
        }
        out
    }

    /// No result is by hand any more: every field says its value again. `None`
    /// when none was.
    pub fn without_corrections(&self) -> Option<Self> {
        let corrected = |p: &Paragraph| p.fields.iter().any(Field::is_by_hand);
        let forget = |p: &mut Paragraph| p.fields.iter_mut().for_each(Field::forget_by_hand);
        let mut out: Option<Self> = None;
        for (story, blocks) in self.stories() {
            let mut paths: Vec<BlockPath> = Vec::new();
            for_each_paragraph_nested(blocks, &mut |path, p| {
                if corrected(p) {
                    paths.push(path);
                }
            });
            if paths.is_empty() {
                continue;
            }
            let doc = out.get_or_insert_with(|| self.clone());
            if story.is_body() {
                let blocks: &mut Vector<_> = &mut doc.blocks;
                for path in &paths {
                    mutate_paragraph_in_top(blocks, path, forget);
                }
            } else if let Some(mut blocks) = doc.story_blocks(&story) {
                for path in &paths {
                    mutate_paragraph_in_vec(&mut blocks, &path.steps, forget);
                }
                if let Some(next) = doc.with_story_blocks(&story, blocks) {
                    *doc = next;
                }
            }
        }
        out
    }
}

#[cfg(test)]
#[path = "field_result_tests.rs"]
mod tests;
