//! Issue #1340 — a footnote becomes an endnote, an endnote a footnote: its text
//! moves with all that stands in it, its references stay where they are.
//!
//! Which kind a note is, a document says in four places, and all of them change
//! here and nowhere else: the mark that refers to it, the number in front of
//! its text, the map its story is in, and Word's styles for the marks and the
//! text ([`NoteKind::mark_style`], [`NoteKind::text_style`]). Text in a style of
//! its own keeps it.
//!
//! In review mode the old reference is struck and the new one stands behind it
//! as an insertion, as if somebody had typed the note a second time: rejecting
//! gives the old note back, accepting leaves the new one. A reference the
//! reviewer put in themselves, not decided yet, is changed and not recorded.
//!
//! The markup of a note names pictures, charts and addresses by ids of the part
//! it was read from. That part is remembered ([`NotesDirty::moved`]) and a save
//! brings the ids over.

use crate::bookmarks::reach_over;
use crate::control_locks::Touch;
use crate::text_remap::TextEdit;
use crate::tracked::{mark_deleted, record_insertion};
use crate::{
    Block, BlockPath, DocumentTree, InlineKind, LogicalPos, NoteAnchor, NoteKind, NoteType,
    Paragraph, RangeTarget, ReviewStamp, Revision, RevisionKind, SpanStyle, StoryRef, Vector,
    for_each_paragraph_nested, mutate_paragraph_in_top, splice_inline_object,
};
use std::collections::{HashMap, HashSet};

/// What the mark of a note takes of its paragraph's text.
const MARK: u32 = '\u{FFFC}'.len_utf8() as u32;

impl NoteKind {
    pub fn other(self) -> Self {
        match self {
            NoteKind::Footnote => NoteKind::Endnote,
            NoteKind::Endnote => NoteKind::Footnote,
        }
    }
}

impl NoteAnchor {
    /// The mark that refers to this note.
    fn mark(self, custom_mark_follows: bool) -> InlineKind {
        let id = self.id;
        match self.kind {
            NoteKind::Footnote => InlineKind::FootnoteRef {
                id,
                custom_mark_follows,
            },
            NoteKind::Endnote => InlineKind::EndnoteRef {
                id,
                custom_mark_follows,
            },
        }
    }
}

/// What a conversion made of the notes.
#[derive(Debug)]
pub struct ConvertedNotes {
    pub doc: DocumentTree,
    /// What each note is now.
    pub now: HashMap<NoteAnchor, NoteAnchor>,
    /// Where review mode put a new mark behind a struck one, in the order it
    /// did (the last one of a paragraph first).
    pub inserted: Vec<(StoryRef, LogicalPos)>,
    /// How many notes stayed what they are because a content control locks a
    /// mark of theirs.
    pub locked: u32,
}

/// Word's styles of the two kinds of notes, as this document names them.
struct Styles {
    /// The one a note's text and marks are in now, the one they get.
    text: [(Option<String>, String); 2],
    mark: [(Option<String>, String); 2],
}

impl Styles {
    fn of(pair: &[(Option<String>, String); 2], was: NoteKind) -> (Option<&str>, &str) {
        let (from, to) = &pair[usize::from(was == NoteKind::Endnote)];
        (from.as_deref(), to)
    }

    /// `style` in the character style of the other kind's marks, when it is in
    /// the one of `was`.
    fn mark(&self, was: NoteKind, style: &SpanStyle) -> Option<SpanStyle> {
        let (from, to) = Self::of(&self.mark, was);
        (from.is_some() && style.char_style.as_deref() == from).then(|| SpanStyle {
            char_style: Some(to.to_owned()),
            ..style.clone()
        })
    }
}

/// Whether `at` of `p` is covered by a change that `test` knows.
fn covered(p: &Paragraph, at: u32, test: impl Fn(&Revision) -> bool) -> bool {
    p.revisions
        .iter()
        .any(|r| r.start <= at && at < r.end && test(r))
}

/// Where the author's own mark behind the reference at `at` ends: the text in
/// the look of the marks, up to the next object.
fn end_of_own_mark(p: &Paragraph, at: u32, look: Option<&str>) -> u32 {
    let from = at + MARK;
    let mut end = from;
    for c in p.text[from as usize..].chars() {
        if look.is_none() || c == '\u{FFFC}' || p.style_at(end).char_style.as_deref() != look {
            break;
        }
        end += c.len_utf8() as u32;
    }
    end
}

/// The references of `p` to the notes of `now` become ones to what these are
/// now. Returns what review mode put in, in the order of the edits.
fn convert_marks(
    p: &mut Paragraph,
    now: &HashMap<NoteAnchor, NoteAnchor>,
    styles: &Styles,
    review: Option<ReviewStamp<'_>>,
) -> Vec<TextEdit> {
    let mut edits = Vec::new();
    for i in (0..p.inline_objects.len()).rev() {
        let object = &p.inline_objects[i];
        let (at, own_mark) = match object.kind {
            InlineKind::FootnoteRef {
                custom_mark_follows,
                ..
            }
            | InlineKind::EndnoteRef {
                custom_mark_follows,
                ..
            } => (object.at, custom_mark_follows),
            _ => continue,
        };
        let Some(was) = object.kind.note_reference() else {
            continue;
        };
        let Some(now) = now.get(&was) else {
            continue;
        };
        let look = p.style_at(at);
        let own = |by: &str| covered(p, at, |r| r.kind == RevisionKind::Insert && r.author == by);
        match review.filter(|review| !own(review.author)) {
            None => {
                let end = match own_mark {
                    true => end_of_own_mark(p, at, Styles::of(&styles.mark, was.kind).0),
                    false => at + MARK,
                };
                let object = &mut p.inline_objects[i];
                object.kind = now.mark(own_mark);
                object.source_xml = None;
                if let Some(look) = styles.mark(was.kind, &look) {
                    *p = p.set_style(at, end, look);
                }
                p.dirty = true;
            }
            Some(ReviewStamp { author, date }) => {
                let before = p.revisions.clone();
                let edit = splice_inline_object(p, at + MARK, now.mark(own_mark));
                if let Some(markup) = p.source_markup.as_deref_mut()
                    && markup.offsets_valid(p.text.len())
                {
                    reach_over(&mut markup.markers, edit.at, edit.inserted);
                }
                let look = styles.mark(was.kind, &look).unwrap_or(look);
                *p = p.set_style(edit.at, edit.at + edit.inserted, look.for_typing());
                record_insertion(p, &before, edit.at, edit.inserted, author, date);
                mark_deleted(p, at, at + MARK, author, date);
                edits.push(edit);
            }
        }
    }
    edits
}

/// `body`, the text of a note that was one of `was`, as the text of one of the
/// other kind. Every paragraph is written anew: its own bytes say what it was.
fn converted_body(
    body: &[Block],
    was: NoteKind,
    styles: &Styles,
    doc: &DocumentTree,
) -> Vec<Block> {
    let cascade = doc.style_cascade();
    let (from, to) = Styles::of(&styles.text, was);
    let mut out = body.to_vec();
    each_paragraph(&mut out, &mut |p| {
        for object in &mut p.inline_objects {
            if let InlineKind::NoteSelfRef { kind } = &mut object.kind {
                *kind = was.other();
                object.source_xml = None;
            }
        }
        for run in &mut p.spans {
            if let Some(look) = styles.mark(was, &run.style) {
                run.style = look;
            }
        }
        if let Some(look) = p.mark_style.as_deref().and_then(|s| styles.mark(was, s)) {
            p.mark_style = Some(Box::new(look));
        }
        if from.is_some() && p.style_id.as_deref() == from {
            p.style_id = Some(to.to_owned());
            cascade.recompute(p, &doc.style_defaults);
        }
        p.dirty = true;
        p.source_xml = None;
    });
    out
}

/// Every paragraph of `blocks` and of the tables in them, which are written
/// anew too.
fn each_paragraph(blocks: &mut [Block], f: &mut dyn FnMut(&mut Paragraph)) {
    let mut open: Vec<&mut Block> = blocks.iter_mut().collect();
    while let Some(block) = open.pop() {
        match block {
            Block::Paragraph(p) => f(p),
            Block::Table(t) => {
                t.dirty = true;
                t.source_xml = None;
                let cells = t.rows.iter_mut().flat_map(|r| &mut r.cells);
                open.extend(cells.flat_map(|c| &mut c.blocks));
            }
        }
    }
}

/// The paragraphs of `blocks` that refer to a note `test` knows, each with the
/// places of these marks.
fn places<'a>(
    blocks: impl IntoIterator<Item = &'a Block>,
    test: &dyn Fn(NoteAnchor) -> bool,
) -> Vec<(BlockPath, Vec<(u32, NoteAnchor)>)> {
    let mut out = Vec::new();
    for_each_paragraph_nested(blocks, &mut |path, p| {
        let marks = p.inline_objects.iter();
        let marks = marks.filter_map(|o| Some((o.at, o.kind.note_reference()?)));
        let marks: Vec<_> = marks.filter(|(_, note)| test(*note)).collect();
        if !marks.is_empty() {
            out.push((path, marks));
        }
    });
    out
}

impl DocumentTree {
    /// The part whose relationships the markup of `note` names: its own, or the
    /// one of the other kind for a note that was read there.
    pub fn note_rows(&self, note: NoteAnchor) -> NoteKind {
        match self.notes_dirty.moved.contains(&note) {
            true => note.kind.other(),
            false => note.kind,
        }
    }

    /// The notes of `kind` that something refers to.
    pub fn notes_referred_to(&self, kind: NoteKind) -> HashSet<NoteAnchor> {
        let mut notes = self.all_note_reference_anchors();
        notes.retain(|note| note.kind == kind);
        notes
    }

    /// Word's styles of both kinds, and this document with those defined that
    /// the notes in `going` are to be in.
    fn note_styles(&self, going: &[NoteAnchor]) -> (Self, Styles) {
        let mut doc = self.clone();
        let mut of = |kind: NoteKind| {
            /* What the text is in today, before a style is added for it. */
            let (_, mark) = self.with_char_style_for(kind.mark_style());
            let was = (
                self.style_answering_to(kind.text_style())
                    .map(str::to_owned),
                self.char_styles.contains_key(&mark).then_some(mark),
            );
            if going.iter().all(|note| note.kind == kind) {
                let own = (kind.text_style().to_owned(), kind.mark_style().to_owned());
                return (was, own);
            }
            let (next, mark) = doc.with_char_style_for(kind.mark_style());
            let (next, text) = next.with_style_for(kind.text_style());
            doc = next;
            (was, (text, mark))
        };
        let (foot, to_foot) = of(NoteKind::Footnote);
        let (end, to_end) = of(NoteKind::Endnote);
        let styles = Styles {
            text: [(foot.0, to_end.0), (end.0, to_foot.0)],
            mark: [(foot.1, to_end.1), (end.1, to_foot.1)],
        };
        (doc, styles)
    }

    /// This document with each of `notes` as one of the other kind, wherever it
    /// is referred to; `None` when nothing refers to one of them (in review
    /// mode: nothing that is not struck already). `Err`: how many a content
    /// control keeps, when it keeps them all.
    pub fn try_convert_notes(
        &self,
        notes: &HashSet<NoteAnchor>,
        review: Option<ReviewStamp<'_>>,
    ) -> Result<Option<ConvertedNotes>, u32> {
        let is_text = |note: &NoteAnchor| {
            let story = self.note_story(*note);
            story.is_some_and(|s| s.note_type == NoteType::Normal)
        };
        let mut going: Vec<NoteAnchor> = notes.iter().copied().filter(is_text).collect();
        crate::sort::by_key(&mut going, |n| (n.kind == NoteKind::Endnote, n.id));
        /* A mark in locked content stays, and its note with it. */
        let locked = self.locked_notes(&going.iter().copied().collect());
        let asked = going.len();
        going.retain(|note| !locked.contains(note));
        let kept = (asked - going.len()) as u32;
        let mut next_id = [NoteKind::Footnote, NoteKind::Endnote].map(|k| self.fresh_note_id(k));
        let now: HashMap<NoteAnchor, NoteAnchor> = going
            .iter()
            .map(|was| {
                let kind = was.kind.other();
                let id = &mut next_id[usize::from(kind == NoteKind::Endnote)];
                let note = NoteAnchor { kind, id: *id };
                *id = id.saturating_add(1);
                (*was, note)
            })
            .collect();

        let (mut doc, styles) = self.note_styles(&going);
        let mut inserted = Vec::new();
        let mut converted: HashSet<NoteAnchor> = HashSet::new();
        /* A text box before the paragraph it stands in: a mark that review mode
        puts in there moves the address of the box. */
        for story in self.story_refs().into_iter().rev() {
            let mut blocks: Vector<Block> = match story.is_body() {
                true => doc.blocks.clone(),
                false => match doc.story_blocks(&story) {
                    Some(blocks) => blocks.into_iter().collect(),
                    None => continue,
                },
            };
            /* A struck mark is not struck a second time. */
            let mut found = places(blocks.iter(), &|note| now.contains_key(&note));
            if review.is_some() {
                for (path, marks) in &mut found {
                    let tree = &blocks;
                    let p = paragraph_in(tree, path);
                    marks.retain(|(at, _)| {
                        p.is_some_and(|p| !covered(p, *at, |r| r.kind.removes_on_accept()))
                    });
                }
                found.retain(|(_, marks)| !marks.is_empty());
            }
            if found.is_empty() {
                continue;
            }
            let mut edits = Vec::new();
            for (path, marks) in found {
                let these: HashMap<NoteAnchor, NoteAnchor> = marks
                    .iter()
                    .filter_map(|(_, note)| Some((*note, *now.get(note)?)))
                    .collect();
                converted.extend(these.keys());
                let _ = mutate_paragraph_in_top(&mut blocks, &path, |p| {
                    let made = convert_marks(p, &these, &styles, review);
                    edits.extend(made.into_iter().map(|edit| (path.clone(), edit)));
                });
            }
            if story.is_body() {
                doc.blocks = blocks;
                for (path, edit) in &edits {
                    doc.remap_text_edit_record(path, *edit);
                }
            } else if let Some(next) = doc.with_story_blocks(&story, blocks.into_iter().collect()) {
                doc = next;
            }
            inserted.extend(edits.into_iter().map(|(path, edit)| {
                let offset = edit.at;
                (story.clone(), LogicalPos { path, offset })
            }));
        }
        if converted.is_empty() {
            return if kept > 0 { Err(kept) } else { Ok(None) };
        }

        let still = doc.all_note_reference_anchors();
        for was in going.iter().filter(|note| converted.contains(note)) {
            let Some(story) = doc.note_story(*was) else {
                continue;
            };
            let body = converted_body(&story.body, was.kind, &styles, &doc);
            let note = now[was];
            let elsewhere = doc.note_rows(*was) != note.kind;
            doc.set_note_story(note.kind, note.id as i32, body);
            /* Behind a struck mark the old note still stands. */
            if !still.contains(was) {
                doc.note_stories_mut(was.kind).remove(&(was.id as i32));
                doc.notes_dirty.mark(was.kind);
                doc.notes_dirty.moved.remove(was);
            }
            if elsewhere {
                doc.notes_dirty.moved.insert(note);
            }
        }
        let mut now = now;
        now.retain(|was, _| converted.contains(was));
        Ok(Some(ConvertedNotes {
            doc: doc.with_list_markers_refreshed(),
            now,
            inserted,
            locked: kept,
        }))
    }

    /// Those of `notes` a mark of which stands in locked content.
    pub fn locked_notes(&self, notes: &HashSet<NoteAnchor>) -> HashSet<NoteAnchor> {
        let mut out = HashSet::new();
        for story in self.story_refs() {
            let tree;
            let doc = match story.is_body() {
                true => self,
                false => match self.story_tree(&story) {
                    Some(of_story) => {
                        tree = of_story;
                        &tree
                    }
                    None => continue,
                },
            };
            let marks: Vec<(RangeTarget, NoteAnchor)> =
                places(doc.blocks.iter(), &|note| notes.contains(&note))
                    .into_iter()
                    .flat_map(|(path, marks)| {
                        marks.into_iter().map(move |(lo, note)| {
                            let path = path.clone();
                            let hi = lo + MARK;
                            let mark = RangeTarget {
                                path,
                                lo,
                                hi,
                                mark: false,
                            };
                            (mark, note)
                        })
                    })
                    .collect();
            /* One question for them all; a document rarely has a lock. */
            let all: Vec<RangeTarget> = marks.iter().map(|(mark, _)| mark.clone()).collect();
            if all.is_empty() || doc.lock_refusal(Touch::Characters(&all)).is_none() {
                continue;
            }
            for (mark, note) in marks {
                let mark = [mark];
                if doc.lock_refusal(Touch::Characters(&mark)).is_some() {
                    out.insert(note);
                }
            }
        }
        out
    }
}

/// The paragraph at `path` of `blocks`.
fn paragraph_in<'a>(blocks: &'a Vector<Block>, path: &BlockPath) -> Option<&'a Paragraph> {
    let (first, rest) = path.steps.split_first()?;
    let crate::PathStep::Block(n) = first else {
        return None;
    };
    crate::block_at_descend(blocks.get(*n as usize)?, rest)?.as_paragraph()
}

#[cfg(test)]
#[path = "note_convert_tests.rs"]
mod tests;
