//! Issue #788 — the status bar's word and character counts: which text
//! counts, and what a word is. Word for the web is the reference (measured
//! 2026-12-24 with a document whose places each hold another power of two of
//! words, and one line per word rule).
//!
//! **What counts**: the body (tables at any depth, hidden text, tracked
//! insertions) and the footnotes / endnotes it references. Headers, footers,
//! text boxes, comments and tracked DELETIONS do not (this replaces #73's
//! choice for the bands and #717's for the boxes). A selection counts its own
//! text only, so Select All leaves the notes out.
//!
//! **What a word is** — one rule for the total and the selection:
//! - white space ends a word, the no-break space included;
//! - so do an en dash and an em dash (`c–d` is two words); a hyphen, an
//!   apostrophe, a slash, a comma or a full stop inside a word does not;
//! - every CJK ideograph is a word of its own;
//! - a sign standing alone (`•`, `-`, `–`) is a word.
//!
//! Not measured, decided here: kana count like ideographs (Word's statistics
//! put them in the same class, "Asian characters"); Thai, Lao, Khmer and
//! Burmese, written without spaces, keep the dictionary segmentation of #17;
//! an inline object (U+FFFC) ends a word and is no character (#717);
//! invisible format characters neither start nor end one.

use std::collections::HashSet;

use crate::{
    Block, BlockPath, DocumentTree, MAX_TABLE_NESTING, NoteKind, Paragraph, PathStep, RangeTarget,
    Revision, RevisionKind, VMergeRole,
    text_input::{OBJECT_SENTINEL, is_space_or_break},
};

/// The document's counts, from one walk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextCounts {
    pub words: u32,
    /// Unicode scalars, spaces included (Word's "Characters (with spaces)").
    pub characters: u32,
}

/// Text a tracked change deletes (a move's source included).
fn deletes(r: &Revision) -> bool {
    matches!(r.kind, RevisionKind::Delete | RevisionKind::MoveFrom)
}

/// `[lo, hi)` of the paragraph's text without its tracked deletions, as
/// slices in order.
fn live_slices(p: &Paragraph, lo: u32, hi: u32, f: &mut impl FnMut(&str)) {
    let mut dead: Vec<(u32, u32)> = p
        .revisions
        .iter()
        .filter(|r| deletes(r))
        .map(|r| (r.start, r.end))
        .collect();
    dead.sort_unstable();
    let mut from = lo;
    let mut emit = |a: u32, b: u32| {
        if let Some(s) = p.text.get(a as usize..b as usize)
            && !s.is_empty()
        {
            f(s);
        }
    };
    for (a, b) in dead {
        if a > from {
            emit(from, a.min(hi));
        }
        from = from.max(b);
        if from >= hi {
            return;
        }
    }
    emit(from, hi);
}

/// Every paragraph whose text counts: `blocks` in document order, tables at
/// any depth; a merge continuation cell paints nothing, a row recorded as
/// deleted is on its way out.
fn visit_counted<'a>(
    blocks: impl IntoIterator<Item = &'a Block>,
    depth: u32,
    f: &mut impl FnMut(&'a Paragraph),
) {
    for block in blocks {
        match block {
            Block::Paragraph(p) => f(p),
            Block::Table(t) if depth < MAX_TABLE_NESTING => {
                for row in &t.rows {
                    if row.props.revisions.iter().any(deletes) {
                        continue;
                    }
                    for cell in &row.cells {
                        if cell.props.v_merge != VMergeRole::Continue {
                            visit_counted(&cell.blocks, depth + 1, f);
                        }
                    }
                }
            }
            Block::Table(_) => {}
        }
    }
}

impl DocumentTree {
    /// The words and characters of the whole document (module docs).
    pub fn text_counts(&self) -> TextCounts {
        let mut n = TextCounts::default();
        let mut add = |p: &Paragraph| {
            let mut words = WordCounter::default();
            live_slices(p, 0, p.text.len() as u32, &mut |s| {
                for c in s.chars() {
                    words.push(c);
                    n.characters += u32::from(c != OBJECT_SENTINEL);
                }
            });
            n.words = n.words.saturating_add(words.finish());
        };
        visit_counted(&self.blocks, 0, &mut add);
        /* A note counts once, however often it is referenced; the separator
        notes never are. */
        let mut seen = HashSet::new();
        for r in self.note_references() {
            if !seen.insert(r.anchor) {
                continue;
            }
            let stories = match r.anchor.kind {
                NoteKind::Footnote => &self.footnote_stories,
                NoteKind::Endnote => &self.endnote_stories,
            };
            if let Ok(id) = i32::try_from(r.anchor.id)
                && let Some(story) = stories.get(&id)
            {
                visit_counted(&story.body, 0, &mut add);
            }
        }
        n
    }

    /// [`Self::text_counts`]' words.
    pub fn word_count(&self) -> u32 {
        self.text_counts().words
    }

    /// [`Self::text_counts`]' characters.
    pub fn character_count(&self) -> u32 {
        self.text_counts().characters
    }

    /// The words of a selection, `targets` being the text of each paragraph
    /// it reaches ([`Self::range_targets`], [`Self::cell_rect_targets`]). A
    /// word it covers a part of counts.
    pub fn words_in(&self, targets: &[RangeTarget]) -> u32 {
        targets
            .iter()
            .filter(|t| !self.in_deleted_row(&t.path))
            .filter_map(|t| Some((t, self.paragraph_at_path(&t.path)?)))
            .fold(0u32, |n, (t, p)| {
                let mut words = WordCounter::default();
                live_slices(p, t.lo, t.hi, &mut |s| {
                    s.chars().for_each(|c| words.push(c))
                });
                n.saturating_add(words.finish())
            })
    }

    /// Whether a table row on the way to `path` is recorded as deleted.
    fn in_deleted_row(&self, path: &BlockPath) -> bool {
        (0..path.steps.len()).any(|i| {
            let PathStep::Cell { row, .. } = path.steps[i] else {
                return false;
            };
            let mut table = path.clone();
            table.steps.truncate(i);
            self.table_at_path(&table)
                .and_then(|t| t.rows.get(row as usize))
                .is_some_and(|r| r.props.revisions.iter().any(deletes))
        })
    }
}

/// Counts the words of one paragraph, fed character by character.
#[derive(Default)]
struct WordCounter {
    words: u32,
    /// Words the text since the last white space gave so far; `None` between
    /// two such stretches.
    stretch: Option<u32>,
    /// Inside a word that is counted already.
    in_word: bool,
    /// The run of a script written without spaces, not counted yet.
    unspaced: String,
}

impl WordCounter {
    fn push(&mut self, c: char) {
        if is_unspaced_script(c) {
            self.unspaced.push(c);
            return;
        }
        self.end_unspaced();
        if is_space_or_break(c) || c == OBJECT_SENTINEL {
            self.end_stretch();
        } else if is_invisible(c) {
            /* Neither starts a word nor ends one. */
        } else if matches!(c, '\u{2013}' | '\u{2014}') {
            self.stretch.get_or_insert(0);
            self.in_word = false;
        } else if is_ideograph(c) {
            self.add(1);
            self.in_word = false;
        } else if !self.in_word {
            self.add(1);
            self.in_word = true;
        }
    }

    fn add(&mut self, n: u32) {
        self.words = self.words.saturating_add(n);
        *self.stretch.get_or_insert(0) += n;
    }

    /// White space, or the paragraph's end: dashes standing alone are a sign.
    fn end_stretch(&mut self) {
        if self.stretch.take() == Some(0) {
            self.words = self.words.saturating_add(1);
        }
        self.in_word = false;
    }

    fn end_unspaced(&mut self) {
        if !self.unspaced.is_empty() {
            let n = dictionary_words(&self.unspaced).max(1);
            self.unspaced.clear();
            self.add(n);
            self.in_word = false;
        }
    }

    fn finish(mut self) -> u32 {
        self.end_unspaced();
        self.end_stretch();
        self.words
    }
}

/// Han ideographs and kana: a word each.
fn is_ideograph(c: char) -> bool {
    matches!(c,
        '\u{3005}' | '\u{3007}'
        | '\u{3041}'..='\u{3096}'
        | '\u{30A1}'..='\u{30FA}'
        | '\u{30FC}'
        | '\u{31F0}'..='\u{31FF}'
        | '\u{3400}'..='\u{4DBF}'
        | '\u{4E00}'..='\u{9FFF}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{FF66}'..='\u{FF9D}'
        | '\u{20000}'..='\u{3FFFD}')
}

/// Format characters, variation selectors and combining kana marks.
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{AD}' | '\u{61C}' | '\u{FEFF}'
        | '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}'
        | '\u{3099}' | '\u{309A}'
        | '\u{FE00}'..='\u{FE0F}'
        | '\u{E0100}'..='\u{E01EF}')
}

/// Thai, Lao, Burmese and Khmer: no space between two words.
fn is_unspaced_script(c: char) -> bool {
    matches!(c, '\u{E01}'..='\u{EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}')
}

/// Issue #17 — UAX #29 word count of a run of Thai, Lao, Burmese or Khmer.
/// Its language models are the line breaker's, already linked. Never
/// `new_auto` here: that is this constructor plus the Chinese and Japanese
/// dictionary, 2.0 MB of the shipped file, and no ideograph comes this way
/// ([`WordCounter::push`] counts each as a word).
fn dictionary_words(text: &str) -> u32 {
    use icu_segmenter::options::WordBreakInvariantOptions;
    use icu_segmenter::{WordSegmenter, WordSegmenterBorrowed};
    thread_local! {
        static SEGMENTER: WordSegmenterBorrowed<'static> =
            WordSegmenter::new_lstm(WordBreakInvariantOptions::default());
    }
    SEGMENTER.with(|seg| {
        let words = seg
            .segment_str(text)
            .iter_with_word_type()
            .filter(|(_, ty)| ty.is_word_like())
            .count();
        u32::try_from(words).unwrap_or(u32::MAX)
    })
}

#[cfg(test)]
#[path = "text_count_models_tests.rs"]
mod models_tests;
