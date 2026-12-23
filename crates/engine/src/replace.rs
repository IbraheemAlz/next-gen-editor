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
//! inserted before it, the marks typing over a selection leaves. A header,
//! a footer, a note and a text box record no tracked changes (#368), as
//! when they are typed in.

use std::collections::BTreeMap;

use crate::find::{FindResults, FindRoot};
use crate::protection::FORM_TEXT_PLACEHOLDER;
use crate::text_input::LINE_BREAK;
use crate::text_remap::TextEdit;
use crate::{
    Block, BlockPath, DocumentTree, NoteKind, Paragraph, ReviewStamp, SourceMarkup, tracked,
};

/// A match of a [`FindResults`] and the text that takes its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    /// Index into [`FindResults::matches`].
    pub index: usize,
    pub text: String,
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
    ) -> Self {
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
            let hops = results.stories.get(*s as usize).map_or(0, |s| s.hops.len());
            (std::cmp::Reverse(hops), *s)
        });
        let mut doc = self.clone();
        for s in order {
            let (Some(story), Some(paragraphs)) =
                (results.stories.get(s as usize), stories.get(&s))
            else {
                continue;
            };
            let mut targets: Vec<(BlockPath, &ParagraphEdits)> = Vec::new();
            for (p, edits) in paragraphs {
                if let Some(p) = results.paragraphs.get(*p as usize) {
                    targets.push((p.path.clone(), edits));
                }
            }
            let review = review.filter(|_| story.is_body());
            let edit = |tree: &DocumentTree| tree.with_edited_paragraphs(&targets, review);
            let part = |blocks: &[Block]| {
                DocumentTree::from_blocks(blocks.to_vec())
                    .with_text_box_story_edit(&story.hops, edit)
                    .map(|t| t.blocks.into_iter().collect::<Vec<Block>>())
            };
            let edited = match &story.root {
                FindRoot::Body => doc.with_text_box_story_edit(&story.hops, edit),
                FindRoot::Header(rid) => doc
                    .headers
                    .get(rid)
                    .and_then(|b| part(b))
                    .map(|b| doc.with_updated_header_part(rid, b)),
                FindRoot::Footer(rid) => doc
                    .footers
                    .get(rid)
                    .and_then(|b| part(b))
                    .map(|b| doc.with_updated_footer_part(rid, b)),
                FindRoot::Footnote(id) => doc
                    .footnote_stories
                    .get(id)
                    .and_then(|n| part(&n.body))
                    .map(|b| doc.with_updated_note_story(NoteKind::Footnote, *id, b)),
                FindRoot::Endnote(id) => doc
                    .endnote_stories
                    .get(id)
                    .and_then(|n| part(&n.body))
                    .map(|b| doc.with_updated_note_story(NoteKind::Endnote, *id, b)),
            };
            if let Some(next) = edited {
                doc = next;
            }
        }
        doc
    }

    /// Replace inside the paragraphs of this story's own tree (document
    /// order), and move the comment anchors along.
    fn with_edited_paragraphs(
        &self,
        targets: &[(BlockPath, &ParagraphEdits)],
        review: Option<ReviewStamp<'_>>,
    ) -> Self {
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
            for (k, edit) in moved {
                out.remap_text_edit_record(&paths[k], edit);
            }
        }
        out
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
        let edit = self.insert_inheriting(start, text);
        self.record_insertion(&before, edit.at, edit.inserted, review.author, review.date);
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
