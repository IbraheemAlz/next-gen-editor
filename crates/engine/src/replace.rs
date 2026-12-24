//! Issue #845 — Replace: the matches of a search swapped for other text.
//!
//! One rule for a single replacement and for "replace all"
//! ([`DocumentTree::replace_matches`]). It is what typing over the match
//! does, with one difference: the new text goes INTO the place of the first
//! character it replaces instead of in front of it. So it takes over what
//! that character belonged to — its formatting, its link, its content
//! control, another reviewer's pending insertion, the comment on it — and a
//! link whose whole text is replaced stays a link.
//!
//! With review mode on, the old text is marked deleted and the new text
//! inserted before it, in every story: the marks typing over a selection
//! leaves.
//!
//! Hidden text inside a match (#857) stays where it is, behind the new text.

mod sweep;

use std::collections::{BTreeMap, HashSet};

use crate::Vector;

use crate::char_styles::CharacterStyles;
use crate::find::{FindResults, Reader};
use crate::protection::FORM_TEXT_PLACEHOLDER;
use crate::stories::{StoryRef, StoryRoot};
use crate::text_input::LINE_BREAK;
use crate::text_remap::TextEdit;
use crate::{
    Block, BlockPath, DocumentTree, InlineKind, Paragraph, ReviewStamp, RevisionKind,
    STALE_TEXT_LEN, TextDirection, strip_section_markers, tracked, visible_pieces,
};

/// A match of a [`FindResults`] and the text that takes its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    /// Index into [`FindResults::matches`].
    pub index: usize,
    pub text: String,
    /// The direction its paragraph takes with it, as its own.
    pub direction: Option<TextDirection>,
}

/// A document after a replacement, with what moved in it.
#[derive(Clone, Debug)]
pub struct Replaced {
    pub doc: DocumentTree,
    /// Every edit made, in order, with its paragraph's index in
    /// [`FindResults::paragraphs`].
    edits: Vec<(u32, TextEdit)>,
}

impl Replaced {
    /// Where offset `at` of paragraph `paragraph` (before) is now: a place
    /// inside replaced text is at the end of what replaced it.
    pub fn moved(&self, paragraph: u32, at: u32) -> u32 {
        self.edits
            .iter()
            .filter(|(p, _)| *p == paragraph)
            .fold(at, |at, (_, e)| {
                if at <= e.at {
                    at
                } else if at >= e.at + e.removed {
                    at - e.removed + e.inserted
                } else {
                    e.at + e.inserted
                }
            })
    }
}

/// What is replaced in one paragraph.
#[derive(Default)]
struct ParagraphEdits<'a> {
    path: BlockPath,
    /// `(start, end, text)`, ascending.
    changes: Vec<(u32, u32, &'a str)>,
    /// The paragraph's hidden bytes.
    hidden: Vec<(u32, u32)>,
    direction: Option<TextDirection>,
}

impl DocumentTree {
    /// This tree with the matches `edits` names replaced. `results` must be
    /// what [`Self::find_all`] answered for this very tree; an index past
    /// its matches is skipped. The document is copied once, every top-level
    /// block with a match once more, and a paragraph is gone through once,
    /// with review mode on too (`replace/sweep.rs`), so thousands of replacements cost
    /// about as much as the search.
    pub fn replace_matches(
        &self,
        results: &FindResults,
        edits: &[Replacement],
        review: Option<ReviewStamp<'_>>,
    ) -> Replaced {
        let mut stories: BTreeMap<u32, BTreeMap<u32, ParagraphEdits>> = BTreeMap::new();
        for edit in edits {
            let Some(m) = results.matches.get(edit.index) else {
                continue;
            };
            let Some(p) = results.paragraphs.get(m.paragraph as usize) else {
                continue;
            };
            let at = stories
                .entry(p.story)
                .or_default()
                .entry(m.paragraph)
                .or_default();
            at.changes.push((m.start, m.end, &edit.text));
            at.direction = at.direction.or(edit.direction);
        }
        let reader = Reader::new(self);
        /* A text box is addressed by its anchor's place in the host's text:
        its story first, the host after it. */
        let mut order: Vec<u32> = stories.keys().copied().collect();
        crate::sort::by_key(&mut order, |s| {
            let depth = results
                .stories
                .get(*s as usize)
                .map_or(0, |s| s.boxes.len());
            (std::cmp::Reverse(depth), *s)
        });
        let mut doc = self.clone();
        let mut made: Vec<(u32, TextEdit)> = Vec::new();
        for s in order {
            let (Some(story), Some(paragraphs)) =
                (results.stories.get(s as usize), stories.remove(&s))
            else {
                continue;
            };
            let mut indices: Vec<u32> = Vec::new();
            let mut targets: Vec<ParagraphEdits> = Vec::new();
            for (k, mut edits) in paragraphs {
                let Some(p) = results.paragraphs.get(k as usize) else {
                    continue;
                };
                let Some(seen) = reader.paragraph(story, &p.path) else {
                    continue;
                };
                edits.path = p.path.clone();
                edits.hidden = seen.hidden;
                indices.push(k);
                targets.push(edits);
            }
            let moved = doc
                .edit_story(story, |blocks| edit_paragraphs(blocks, &targets, review))
                .unwrap_or_default();
            if story.is_body() && !doc.comment_ranges.is_empty() {
                for (k, edit) in &moved {
                    doc.remap_text_edit_record(&targets[*k].path, *edit);
                }
            }
            made.extend(moved.into_iter().map(|(k, e)| (indices[k], e)));
        }
        Replaced { doc, edits: made }
    }

    /// Run `edit` over the blocks of the story `at`, where they are, and mark
    /// the part (or the text box) dirty; `None` when the story is gone.
    /// [`Self::with_story_blocks`] copies the document, every note included:
    /// not for a change to many stories.
    pub(crate) fn edit_story<R>(
        &mut self,
        at: &StoryRef,
        edit: impl FnOnce(&mut Vector<Block>) -> R,
    ) -> Option<R> {
        let part = match &at.root {
            StoryRoot::Body => return edit_in_box(&mut self.blocks, &at.boxes, edit),
            StoryRoot::Header(rid) => {
                let part = self.headers.get_mut(rid)?;
                self.hf_dirty.headers.insert(rid.clone());
                part
            }
            StoryRoot::Footer(rid) => {
                let part = self.footers.get_mut(rid)?;
                self.hf_dirty.footers.insert(rid.clone());
                part
            }
            StoryRoot::Note(kind, id) => {
                self.notes_dirty.mark(*kind);
                let note = self.note_stories_mut(*kind).get_mut(id)?;
                note.dirty = true;
                note.source_xml = None;
                &mut note.body
            }
        };
        edit_part(part, |blocks| edit_in_box(blocks, &at.boxes, edit))
    }
}

/// `edit` over the blocks of a story that is not the body.
fn edit_part<R>(part: &mut Vec<Block>, edit: impl FnOnce(&mut Vector<Block>) -> R) -> R {
    let mut blocks: Vector<Block> = std::mem::take(part).into_iter().collect();
    let out = edit(&mut blocks);
    *part = strip_section_markers(blocks.into_iter().collect());
    out
}

/// `edit` over the blocks of the text box `boxes` leads to from `blocks`, or
/// over these. The paragraph a box is anchored in keeps its source bytes, as
/// in [`DocumentTree::with_updated_text_box`].
fn edit_in_box<R, F: FnOnce(&mut Vector<Block>) -> R>(
    blocks: &mut Vector<Block>,
    boxes: &[(BlockPath, u32)],
    edit: F,
) -> Option<R> {
    let Some(((host, at), inner)) = boxes.split_first() else {
        return Some(edit(blocks));
    };
    let mut edit = Some(edit);
    let mut out = None;
    let update = |para: &mut Paragraph| {
        for io in &mut para.inline_objects {
            if let InlineKind::TextBox { story, .. } = &mut io.kind
                && io.at == *at
                && let Some(edit) = edit.take()
            {
                out = edit_part(&mut story.body, |blocks| edit_in_box(blocks, inner, edit));
                story.dirty = true;
            }
        }
    };
    let _ = crate::mutate_paragraph_keep_source(blocks, host, update);
    out
}

/// Replace inside the paragraphs `targets` of one story (document order).
/// Answers the edits made, each with its target's index.
fn edit_paragraphs(
    blocks: &mut Vector<Block>,
    targets: &[ParagraphEdits<'_>],
    review: Option<ReviewStamp<'_>>,
) -> Vec<(usize, TextEdit)> {
    let paths: Vec<BlockPath> = targets.iter().map(|t| t.path.clone()).collect();
    let mut made: Vec<(usize, TextEdit)> = Vec::new();
    crate::mutate_changed_paragraphs_in_top(blocks, &paths, |k, para| {
        let target = &targets[k];
        if target.direction.is_some() {
            para.props.direction = target.direction;
            para.direct_overrides.direction = target.direction;
        }
        let (changes, hidden) = (&target.changes, &target.hidden);
        let edits = match review {
            Some(stamp) if !para.is_pending(changes, hidden, stamp.author) => {
                para.tracked_replace_all(changes, hidden, stamp)
            }
            _ => para.replace_in_place(changes, hidden),
        };
        made.extend(edits.into_iter().map(|e| (k, e)));
        true
    });
    made
}

/// Bytes `[start, end)` of a paragraph's text swapped for others, which end
/// at `till` in the new text.
struct Swap {
    start: u32,
    end: u32,
    till: u32,
}

/// Where offset `o` is after `swaps` (ascending). The new text stands for the
/// first character that went: what began or ended behind that one begins or
/// ends behind the new text.
fn swapped(swaps: &[Swap], o: u32) -> u32 {
    match swaps.partition_point(|s| s.start < o).checked_sub(1) {
        Some(i) => swaps[i].till + o.saturating_sub(swaps[i].end),
        None => o,
    }
}

impl Paragraph {
    /// Put each text of `changes` in the place of its bytes, a match: no
    /// inline object that shows is among them ([`crate::find`]). The new
    /// text takes the place of the first character that is replaced (module
    /// docs); the `hidden` bytes of a match stay, text in it that a tracked
    /// deletion had marked goes, as when typing over it. A field whose
    /// result holds the whole match keeps it as its result; a field the
    /// match only reaches into is dissolved, its other text stays. The
    /// paragraph is gone through once, however many matches it has. Returns
    /// the edits made, in order (back to front), for the comment anchors.
    pub(crate) fn replace_in_place(
        &mut self,
        changes: &[(u32, u32, &str)],
        hidden: &[(u32, u32)],
    ) -> Vec<TextEdit> {
        let forms: HashSet<(u32, u32)> = (self.fields.iter())
            .filter(|f| f.is_local() && f.keyword() == "FORMTEXT")
            .map(|f| (f.start, f.end))
            .collect();
        let old = std::mem::take(&mut self.text);
        let mut text = String::with_capacity(old.len());
        let mut swaps: Vec<Swap> = Vec::with_capacity(changes.len());
        let mut edits: Vec<TextEdit> = Vec::with_capacity(2 * changes.len());
        let mut rest = 0;
        for &(start, end, new) in changes {
            /* An emptied form field shows its placeholder again (#345). */
            let mut new = if new.is_empty() && forms.contains(&(start, end)) {
                FORM_TEXT_PLACEHOLDER
            } else {
                new
            };
            for (s, e) in visible_pieces(hidden, start, end) {
                let first = (old.get(s as usize..e as usize)).and_then(|t| t.chars().next());
                let (Some(before), Some(first)) = (old.get(rest..s as usize), first) else {
                    continue;
                };
                text.push_str(before);
                rest = e as usize;
                text.push_str(new);
                swaps.push(Swap {
                    start: s,
                    end: e,
                    till: text.len() as u32,
                });
                /* One character is wholly inside every range or wholly
                outside: the text that takes its place is, too. */
                let first = if new.is_empty() {
                    s
                } else {
                    s + first.len_utf8() as u32
                };
                if !new.is_empty() {
                    edits.push(TextEdit {
                        at: s,
                        removed: first - s,
                        inserted: new.len() as u32,
                    });
                }
                if first < e {
                    edits.push(TextEdit {
                        at: first,
                        removed: e - first,
                        inserted: 0,
                    });
                }
                new = "";
            }
        }
        text.push_str(&old[rest..]);
        self.text = text;
        edits.reverse();

        let map = |o: u32| swapped(&swaps, o);
        for r in &mut self.spans {
            (r.start, r.end) = (map(r.start), map(r.end));
        }
        self.spans.retain(|r| r.start < r.end);
        for h in &mut self.hyperlinks {
            (h.start, h.end) = (map(h.start), map(h.end));
        }
        self.hyperlinks.retain(|h| h.start < h.end);
        for r in &mut self.revisions {
            (r.start, r.end) = (map(r.start), map(r.end));
        }
        self.revisions.retain(|r| r.start < r.end);
        let cut = |o: u32| {
            let i = changes.partition_point(|(s, _, _)| *s < o).checked_sub(1);
            i.is_some_and(|i| o < changes[i].1)
        };
        self.fields
            .retain(|f| !f.is_local() || !(cut(f.start) || cut(f.end)));
        for f in self.fields.iter_mut().filter(|f| f.is_local()) {
            let first = changes.partition_point(|(s, _, _)| *s < f.start);
            if changes.get(first).is_some_and(|(_, e, _)| *e <= f.end) {
                f.note_by_hand();
            }
        }
        for f in &mut self.fields {
            (f.start, f.end) = (map(f.start), map(f.end));
        }
        self.fields.retain(|f| !f.is_local() || f.start < f.end);
        self.inline_objects.retain(|o| {
            let i = swaps.partition_point(|s| s.start <= o.at).checked_sub(1);
            i.is_none_or(|i| swaps[i].end <= o.at)
        });
        for o in &mut self.inline_objects {
            o.at = map(o.at);
        }
        if let Some(m) = self.source_markup.as_deref_mut() {
            if m.text_len as usize == old.len() {
                m.text_len = self.text.len() as u32;
                for r in &mut m.runs {
                    (r.start, r.end) = (map(r.start), map(r.end));
                }
                m.runs.retain(|r| r.start < r.end);
                for marker in &mut m.markers {
                    marker.at = map(marker.at);
                }
            } else {
                m.text_len = STALE_TEXT_LEN;
            }
        }
        edits
    }

    /// Whether all that shows of `changes` is `author`'s own pending
    /// insertion: nobody has seen it yet, so it is not marked, it changes.
    pub(crate) fn is_pending(
        &self,
        changes: &[(u32, u32, &str)],
        hidden: &[(u32, u32)],
        author: &str,
    ) -> bool {
        let own = (self.revisions.iter())
            .filter(|r| r.kind == RevisionKind::Insert && r.author == author)
            .map(|r| (r.start, r.end));
        let own = tracked::union(own);
        changes.iter().all(|&(start, end, _)| {
            tracked::subtract(&visible_pieces(hidden, start, end), &own).is_empty()
        })
    }

    /// One change of [`Self::replace_in_place`] with review mode on: the
    /// match is marked deleted, the new text inserted before it.
    pub(crate) fn tracked_replace(
        &mut self,
        (start, end, text): (u32, u32, &str),
        hidden: &[(u32, u32)],
        review: ReviewStamp<'_>,
    ) -> Vec<TextEdit> {
        let change = [(start, end, text)];
        if self.is_pending(&change, hidden, review.author) {
            let edits = self.replace_in_place(&change, hidden);
            tracked::coalesce_deletions(self, review.author, review.date);
            return edits;
        }
        let style = self.style_at(start).for_typing();
        /* The links and fields the first replaced character opens. */
        let links: Vec<String> = (self.hyperlinks.iter())
            .filter(|h| h.start == start && start < h.end)
            .map(|h| h.target.clone())
            .collect();
        let fields: Vec<String> = (self.fields.iter())
            .filter(|f| f.is_local() && f.start == start && start < f.end)
            .map(|f| f.instruction.clone())
            .collect();
        let mut edits = Vec::new();
        for (s, e) in visible_pieces(hidden, start, end).into_iter().rev() {
            let span = tracked::tracked_delete_span(self, s, e, review.author, review.date);
            edits.extend(span);
        }
        if text.is_empty() {
            return edits;
        }
        let (before, had) = (self.revisions.clone(), self.fields.clone());
        /* The replaced text's own look goes on below, a link's included. */
        let edit = self.insert_inheriting(start, text, &CharacterStyles::new());
        self.corrected_in_review(&had);
        tracked::record_insertion(
            self,
            &before,
            edit.at,
            edit.inserted,
            review.author,
            review.date,
        );
        *self = self.set_style(edit.at, edit.at + edit.inserted, style);
        /* Typing in front of a link or a field stays outside it; text
        replacing its first character does not. */
        let after = edit.at + edit.inserted;
        for h in &mut self.hyperlinks {
            if h.start == after && !h.in_drawing && links.contains(&h.target) {
                h.start = edit.at;
            }
        }
        for f in &mut self.fields {
            if f.is_local() && f.start == after && fields.contains(&f.instruction) {
                f.start = edit.at;
            }
        }
        edits.push(edit);
        /* A deletion the new text parted in two may meet the next one now. */
        tracked::coalesce_deletions(self, review.author, review.date);
        edits
    }
}

/// `text` as it can stand inside a paragraph: a line end of any spelling is
/// the model's line break — a replacement never makes a new paragraph.
pub fn within_a_paragraph(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains(['\n', '\r']) {
        let line_break = LINE_BREAK.to_string();
        text.replace("\r\n", &line_break)
            .replace(['\n', '\r'], &line_break)
            .into()
    } else {
        text.into()
    }
}

/// `text` in the case of what it replaces, for a search that ignored case:
/// `ZCAT` → `ZDOG`, `Zcat` → `Zdog`, `zCat` → `zdog` as typed. A single
/// capital (`A`) is a capitalised word, not an upper-case one. Letters
/// without case (Arabic) leave the text as typed.
pub fn follow_case(matched: &str, text: &str) -> String {
    let cased = || {
        matched
            .chars()
            .filter(|c| c.is_uppercase() || c.is_lowercase())
    };
    if cased().count() > 1 && cased().all(char::is_uppercase) {
        return text.to_uppercase();
    }
    let capitalised = matched
        .chars()
        .find(|c| c.is_alphanumeric())
        .is_some_and(char::is_uppercase);
    let first = text
        .char_indices()
        .find(|(_, c)| c.is_alphanumeric())
        .filter(|(_, c)| capitalised && c.is_lowercase());
    match first {
        Some((at, c)) => {
            let mut out = String::with_capacity(text.len() + 1);
            out.push_str(&text[..at]);
            out.extend(c.to_uppercase());
            out.push_str(&text[at + c.len_utf8()..]);
            out
        }
        None => text.to_string(),
    }
}
