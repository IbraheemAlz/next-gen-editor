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

use std::collections::BTreeMap;

use crate::char_styles::CharacterStyles;
use crate::find::FindResults;
use crate::protection::FORM_TEXT_PLACEHOLDER;
use crate::text_input::LINE_BREAK;
use crate::text_remap::TextEdit;
use crate::{BlockPath, DocumentTree, Paragraph, ReviewStamp, SourceMarkup, tracked};

/// A match of a [`FindResults`] and the text that takes its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    /// Index into [`FindResults::matches`].
    pub index: usize,
    pub text: String,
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

/// The replacements inside one paragraph: `(start, end, text)`, ascending.
type ParagraphEdits<'a> = Vec<(u32, u32, &'a str)>;

impl DocumentTree {
    /// This tree with the matches `edits` names replaced. `results` must be
    /// what [`Self::find_all`] answered for this very tree; an index past
    /// its matches is skipped. Every paragraph is rebuilt once, every
    /// top-level block copied once, so thousands of replacements cost about
    /// as much as the search.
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
            stories
                .entry(p.story)
                .or_default()
                .entry(m.paragraph)
                .or_default()
                .push((m.start, m.end, &edit.text));
        }
        /* A text box is addressed by its anchor's place in the host's text:
        its story first, the host after it. */
        let mut order: Vec<u32> = stories.keys().copied().collect();
        order.sort_by_key(|s| {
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
                (results.stories.get(s as usize), stories.get(&s))
            else {
                continue;
            };
            let mut indices: Vec<u32> = Vec::new();
            let mut targets: Vec<(BlockPath, &ParagraphEdits)> = Vec::new();
            for (k, edits) in paragraphs {
                if let Some(p) = results.paragraphs.get(*k as usize) {
                    indices.push(*k);
                    targets.push((p.path.clone(), edits));
                }
            }
            let edited = if story.is_body() {
                Some(doc.with_edited_paragraphs(&targets, review))
            } else {
                doc.story_tree(story).and_then(|tree| {
                    let (tree, moved) = tree.with_edited_paragraphs(&targets, review);
                    let blocks = tree.blocks.into_iter().collect();
                    Some((doc.with_story_blocks(story, blocks)?, moved))
                })
            };
            if let Some((next, moved)) = edited {
                doc = next;
                made.extend(moved.into_iter().map(|(k, e)| (indices[k], e)));
            }
        }
        Replaced { doc, edits: made }
    }

    /// Replace inside the paragraphs of this story's own tree (document
    /// order), and move the comment anchors along. Answers the edits made,
    /// each with its target's index.
    fn with_edited_paragraphs(
        &self,
        targets: &[(BlockPath, &ParagraphEdits)],
        review: Option<ReviewStamp<'_>>,
    ) -> (Self, Vec<(usize, TextEdit)>) {
        let paths: Vec<BlockPath> = targets.iter().map(|(p, _)| p.clone()).collect();
        let mut moved: Vec<(usize, TextEdit)> = Vec::new();
        let mut blocks = self.blocks.clone();
        crate::mutate_changed_paragraphs_in_top(&mut blocks, &paths, |k, para| {
            /* Back to front: an edit never moves the one before it. */
            for (start, end, text) in targets[k].1.iter().rev() {
                let edits = match review {
                    Some(stamp) => para.tracked_replace(*start, *end, text, stamp),
                    None => para.replace_in_place(*start, *end, text),
                };
                moved.extend(edits.into_iter().map(|e| (k, e)));
            }
            true
        });
        let mut out = self.with_blocks(blocks);
        if !out.comment_ranges.is_empty() {
            for (k, edit) in &moved {
                out.remap_text_edit_record(&paths[*k], *edit);
            }
        }
        (out, moved)
    }
}

impl Paragraph {
    /// Put `text` in the place of bytes `[start, end)`, a match: no inline
    /// object among them ([`crate::find`]). The new text takes the place of
    /// the first character that is replaced (module docs); text in it that a
    /// tracked deletion had marked goes too, as when typing over it. A field
    /// whose result holds the whole match keeps it as its result; a field
    /// the match only reaches into is dissolved, its other text stays.
    /// Returns the edits made, in order, for the comment anchors.
    fn replace_in_place(&mut self, start: u32, end: u32, text: &str) -> Vec<TextEdit> {
        let (start, end) = (self.snap_offset(start), self.snap_offset(end));
        let Some(c) = self
            .text
            .get(start as usize..end as usize)
            .and_then(|s| s.chars().next())
        else {
            return Vec::new();
        };
        self.fields.retain(|f| {
            !f.is_local() || f.end <= start || end <= f.start || (f.start <= start && end <= f.end)
        });
        let whole_form_field = self
            .fields
            .iter()
            .any(|f| f.is_local() && (f.start, f.end) == (start, end) && f.keyword() == "FORMTEXT");
        /* An emptied form field shows its placeholder again (#345). */
        let text = if text.is_empty() && whole_form_field {
            FORM_TEXT_PLACEHOLDER
        } else {
            text
        };
        let first = if text.is_empty() {
            start
        } else {
            start + c.len_utf8() as u32
        };
        let mut edits = Vec::new();
        if first < end {
            *self = self.delete_text(first, end);
            edits.push(TextEdit {
                at: first,
                removed: end - first,
                inserted: 0,
            });
        }
        if text.is_empty() {
            return edits;
        }
        /* One character is wholly inside every overlay or wholly outside:
        the text that takes its place is, too. */
        let old_len = self.text.len() as u32;
        let inserted = text.len() as u32;
        let mut next = self.with_spliced_range(start, first, text);
        SourceMarkup::note_replace(&mut next.source_markup, old_len, start, first, inserted);
        *self = next;
        edits.push(TextEdit {
            at: start,
            removed: first - start,
            inserted,
        });
        edits
    }

    /// [`Self::replace_in_place`] with review mode on: `[start, end)` is
    /// marked deleted, `text` inserted before it.
    fn tracked_replace(
        &mut self,
        start: u32,
        end: u32,
        text: &str,
        review: ReviewStamp<'_>,
    ) -> Vec<TextEdit> {
        let start = self.snap_offset(start);
        let style = self.style_at(start).for_typing();
        let linked = self
            .hyperlinks
            .iter()
            .position(|h| h.start == start && start < h.end);
        let mut edits = tracked::tracked_delete_span(self, start, end, review.author, review.date);
        if text.is_empty() {
            return edits;
        }
        let before = self.revisions.clone();
        /* The replaced text's own look goes on below, a link's included. */
        let edit = self.insert_inheriting(start, text, &CharacterStyles::new());
        tracked::record_insertion(
            self,
            &before,
            edit.at,
            edit.inserted,
            review.author,
            review.date,
        );
        *self = self.set_style(edit.at, edit.at + edit.inserted, style);
        /* Typing in front of a link stays outside it; text replacing the
        link's first character does not. */
        if let Some(link) = linked.and_then(|i| self.hyperlinks.get_mut(i))
            && link.start == edit.at + edit.inserted
        {
            link.start = edit.at;
        }
        edits.push(edit);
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
