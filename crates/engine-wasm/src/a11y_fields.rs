//! Issue #854 — the fields in the screen reader's mirror.
//!
//! They read as on the page (`shown_fields`), and that changes without an edit
//! of their paragraph: a line more moves a text to the next page, the day is
//! another one. So the mirror remembers what each of them said, and reads again
//! what holds one that says something else.

use super::shown_fields::{ShownFields, ToldField, told_paragraph};
use super::*;
use changed_stories::ChangedStories;
use engine::{NoteAnchor, StoryRef, StoryRoot};
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;

pub(super) static BODY: StoryRef = StoryRef {
    root: StoryRoot::Body,
    boxes: Vec::new(),
};

/// Answers the walk of the mirror, and writes down what it said.
pub(super) struct FieldTeller<'a> {
    shown: &'a ShownFields<'a>,
    told: RefCell<Vec<ToldField>>,
}

impl<'a> FieldTeller<'a> {
    pub(super) fn new(shown: &'a ShownFields<'a>) -> Self {
        Self {
            shown,
            told: RefCell::default(),
        }
    }

    pub(super) fn into_told(self) -> Vec<ToldField> {
        self.told.into_inner()
    }

    /// `p`, the paragraph at `path` of `scope`, as the page shows it; `None`: as
    /// it is stored.
    pub(super) fn shown(
        &self,
        p: &engine::Paragraph,
        scope: A11yScope<'_>,
        path: &str,
    ) -> Option<engine::Paragraph> {
        let sctx = scope.sctx.filter(|_| !p.fields.is_empty())?;
        let path = a11y_review::body_path(path);
        let told = self.shown.told((scope.place, &path), p, sctx);
        let shown = told_paragraph(p, &told);
        self.told.borrow_mut().extend(told);
        shown
    }
}

/// Paragraph `was` reads as `is`: move its `marks` along. One in a result that
/// is replaced goes with it.
pub(super) fn follow(
    was: &engine::Paragraph,
    is: &engine::Paragraph,
    marks: &mut Vec<A11ySentinelMark>,
) {
    let stands_for = |p: &engine::Paragraph, at: u32| p.text[at as usize..].chars().next();
    marks.retain_mut(|m| {
        let before = stands_for(was, m.at);
        m.at = was.offset_after_update(is, m.at);
        stands_for(is, m.at) == before
    });
}

/// What the fields said when the mirror read them.
#[derive(Default)]
pub(super) struct ToldFields {
    fields: Vec<ToldField>,
    /// The day, the clock and the names they were asked with.
    env: engine::FieldEnv,
}

impl ToldFields {
    pub(super) fn new(fields: Vec<ToldField>, shown: &ShownFields<'_>) -> Self {
        let env = shown.env().clone();
        Self { fields, env }
    }

    /// The blocks of the body with a number of the page.
    pub(super) fn blocks_with_numbers(&self) -> BTreeSet<u32> {
        let numbers = self.fields.iter().filter(|f| f.is_of_the_page());
        numbers.filter_map(ToldField::block).collect()
    }

    /// Those that say something else by now.
    fn that_changed<'a>(
        &'a self,
        shown: &'a ShownFields<'_>,
    ) -> impl Iterator<Item = &'a ToldField> {
        let same_day = self.env == *shown.env();
        let asked = self.fields.iter();
        let asked = asked.filter(move |f| f.is_of_the_page() || !same_day);
        asked.filter(|f| f.says_else(shown))
    }

    pub(super) fn any_changed(&self, shown: &ShownFields<'_>) -> bool {
        self.that_changed(shown).next().is_some()
    }

    /// The blocks of the body and the stories beside it to read again.
    pub(super) fn to_read(&self, shown: &ShownFields<'_>) -> (Vec<usize>, ChangedStories) {
        let mut blocks = Vec::new();
        let mut stories = ChangedStories::default();
        for field in self.that_changed(shown) {
            match (field.block(), &field.story().root) {
                (Some(b), _) => blocks.push(b as usize),
                (None, StoryRoot::Header(rid)) => stories.parts.push((true, rid.clone())),
                (None, StoryRoot::Footer(rid)) => stories.parts.push((false, rid.clone())),
                (None, &StoryRoot::Note(kind, id)) => {
                    let id = id as u32;
                    stories.notes.push(NoteAnchor { kind, id });
                }
                (None, StoryRoot::Body) => {}
            }
        }
        (blocks, stories)
    }

    /// Give out the fields in `blocks` of the body; `by` blocks more stand in
    /// their place now.
    pub(super) fn take_blocks(&mut self, blocks: &Range<usize>, by: i64) -> Self {
        let mut taken = Vec::new();
        self.fields = std::mem::take(&mut self.fields)
            .into_iter()
            .filter_map(|mut field| match field.block().map(|b| b as usize) {
                Some(b) if blocks.contains(&b) => {
                    taken.push(field);
                    None
                }
                Some(b) if b >= blocks.end => {
                    field.shift(by);
                    Some(field)
                }
                _ => Some(field),
            })
            .collect();
        Self {
            fields: taken,
            env: self.env.clone(),
        }
    }

    /// Without those in `rows` of the table they are in.
    pub(super) fn beside_rows(mut self, rows: &Range<usize>) -> Self {
        self.fields.retain(|f| match f.row() {
            Some(row) => !rows.contains(&(row as usize)),
            None => true,
        });
        self
    }

    pub(super) fn put_back(&mut self, taken: Self) {
        self.fields.extend(taken.fields);
    }

    /// The stories `again` were read again, and `told` is what the fields in
    /// all that was said.
    pub(super) fn add(
        &mut self,
        told: Vec<ToldField>,
        again: &HashSet<StoryRoot>,
        shown: &ShownFields<'_>,
    ) {
        if !again.is_empty() {
            self.fields.retain(|f| !again.contains(&f.story().root));
        }
        self.fields.extend(told);
        if self.env != *shown.env() {
            self.env = shown.env().clone();
        }
    }
}
