//! Issue #847 — Change Case (Shift+F3 and the "Aa" menu).
//!
//! The five cases are Word's ([`LetterCase`]); the mapping is Unicode's
//! full one, so a letter can change length (`ß` → `SS`, `ﬁ` → `FI`, `İ` →
//! `i̇`): the formatting, links, comments, objects and tracked changes
//! around it move with the text. A capital sigma ending a word becomes
//! `ς`; in Turkish and Azerbaijani text (the run's `<w:lang>`, folded
//! through its styles) `i` / `İ` and `ı` / `I` are the pairs. A script
//! without case (Arabic, Hebrew, CJK) is never touched.
//!
//! # Context
//!
//! Which letter starts a word or a sentence is read from the WHOLE
//! paragraph, not from the selection: `Capitalize Each Word` over the
//! middle of a word leaves its first letter alone, and `Sentence case` over
//! the end of a sentence capitalizes nothing.
//!
//! - A word starts at the first letter of a [`crate::words`] text unit
//!   (`don't` is one, `well-known` two); one that begins with a digit
//!   (`3rd`) takes no capital.
//! - A sentence starts at the paragraph's start, after a line or page
//!   break, and after `.` `!` `?` `…` (their Arabic and full-width forms
//!   too), closing quotes / brackets and white space.
//!
//! # What is not text
//!
//! A field's computed result (a page number, a date, a reference: updating
//! it would bring the old spelling back) and text already recorded as
//! deleted stay; the latter is not even context — review mode shows
//! `hello` struck out beside `HELLO`, and the word is `HELLO`.
//!
//! # Review mode
//!
//! Word records a case change as text replaced by text. Each stretch from
//! the first word that changes to the last one is recorded as deleted and
//! its new spelling inserted behind it with the same formatting, inside the
//! same link, comment, bookmark and content control
//! ([`crate::tracked::record_replacement`]); the
//! reviewer's own pending insertions are respelled in place, so pressing
//! Shift+F3 again records nothing more.

use std::collections::HashMap;

use crate::text_remap::TextEdit;
use crate::words::{WordClass, word_units};
use crate::{
    BlockPath, DocumentTree, Field, LogicalPos, Paragraph, RangeTarget, ReviewStamp, RevisionKind,
    SourceMarkup, SpanStyle, mutate_changed_paragraphs_in_top, tracked,
};

/// Word's five cases (module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LetterCase {
    /// The first letter of each sentence capital, all others small.
    Sentence,
    Lower,
    Upper,
    /// The first letter of each word capital, all others small.
    EachWord,
    /// Capitals small and small letters capital.
    Toggle,
}

/// A performed case change: the new tree, and where positions in the
/// changed paragraphs went ([`Self::map`]).
#[derive(Clone, Debug)]
pub struct CaseChange {
    pub doc: DocumentTree,
    moved: Vec<(BlockPath, Vec<(u32, u32)>)>,
}

impl CaseChange {
    /// Where `pos` of the old tree is in the new one: at the same letter,
    /// in the new spelling. A selection keeps covering its text — in review
    /// mode the struck-out spelling with the new one.
    pub fn map(&self, pos: &LogicalPos) -> LogicalPos {
        let offset = self
            .moved
            .iter()
            .find(|(path, _)| *path == pos.path)
            .and_then(|(_, steps)| steps.iter().rev().find(|(old, _)| *old <= pos.offset))
            .map_or(pos.offset, |(old, new)| new + (pos.offset - old));
        LogicalPos::new(pos.path.clone(), offset)
    }
}

/// One character respelled: bytes `[at, at + len)` become `text`.
struct Respelled {
    at: u32,
    len: u32,
    text: String,
}

/// The characters of a paragraph a reader sees — not the ones recorded as
/// deleted — and where each is.
struct LiveText {
    text: String,
    /// Per character: its offset in [`Self::text`] and in the paragraph.
    at: Vec<(usize, u32)>,
}

impl LiveText {
    fn of(para: &Paragraph) -> Self {
        let mut live = Self {
            text: String::with_capacity(para.text.len()),
            at: Vec::new(),
        };
        for (i, c) in para.text.char_indices() {
            let i = i as u32;
            let deleted = |r: &&crate::Revision| {
                matches!(r.kind, RevisionKind::Delete | RevisionKind::MoveFrom)
                    && r.start <= i
                    && i < r.end
            };
            if !para.revisions.iter().any(|r| deleted(&r)) {
                live.at.push((live.text.len(), i));
                live.text.push(c);
            }
        }
        live
    }
}

/// The offsets (in `text`) of the letters that start a word.
fn word_starts(text: &str) -> Vec<usize> {
    word_units(text)
        .iter()
        .filter(|u| u.class == WordClass::Text)
        .filter_map(|u| {
            text[u.start..u.end]
                .char_indices()
                .find(|(_, c)| c.is_alphanumeric())
                .filter(|(_, c)| c.is_alphabetic())
                .map(|(i, _)| u.start + i)
        })
        .collect()
}

fn ends_sentence(c: char) -> bool {
    matches!(
        c,
        '.' | '!' | '?' | '…' | '؟' | '۔' | '。' | '！' | '？' | '．'
    )
}

/// The offsets (in `text`) of the letters that start a sentence.
fn sentence_starts(text: &str) -> Vec<usize> {
    let mut starts = Vec::new();
    let (mut start, mut ended) = (true, false);
    for (i, c) in text.char_indices() {
        if c.is_alphanumeric() {
            if start && c.is_alphabetic() {
                starts.push(i);
            }
            (start, ended) = (false, false);
        } else if ends_sentence(c) {
            ended = true;
        } else if matches!(c, '\n' | '\r' | '\u{2028}' | '\u{000C}' | '\u{000E}') {
            (start, ended) = (true, false);
        } else if c.is_whitespace() {
            start |= ended;
            ended = false;
        } else if !matches!(
            c,
            '"' | '\'' | '”' | '’' | '»' | ')' | ']' | '}' | '\u{FFFC}'
        ) {
            ended = false;
        }
    }
    starts
}

fn upper(c: char, turkic: bool) -> String {
    match c {
        'i' if turkic => "İ".to_owned(),
        _ => c.to_uppercase().collect(),
    }
}

/// `c` as the first letter of a capitalized word: the title form of a
/// letter that has one, else its capital with the rest of a longer mapping
/// small (`ß` → `Ss`).
fn title(c: char, turkic: bool) -> String {
    let own = match c {
        'i' if turkic => 'İ',
        'Ǆ' | 'ǅ' | 'ǆ' => 'ǅ',
        'Ǉ' | 'ǈ' | 'ǉ' => 'ǈ',
        'Ǌ' | 'ǋ' | 'ǌ' => 'ǋ',
        'Ǳ' | 'ǲ' | 'ǳ' => 'ǲ',
        /* Georgian has capitals for all-capitals text only. */
        '\u{10D0}'..='\u{10FF}' => c,
        _ => {
            let mut out = String::new();
            let mut capital = false;
            for u in c.to_uppercase() {
                if capital {
                    out.extend(u.to_lowercase());
                } else {
                    capital = u.is_uppercase();
                    out.push(u);
                }
            }
            return out;
        }
    };
    own.to_string()
}

/// Every character of `text` as `case` spells it, one string each.
/// `turkic`: is the character at that offset Turkish / Azerbaijani?
fn respell(text: &str, case: LetterCase, turkic: &mut dyn FnMut(usize) -> bool) -> Vec<String> {
    let capitals = match case {
        LetterCase::Sentence => sentence_starts(text),
        LetterCase::EachWord => word_starts(text),
        LetterCase::Lower | LetterCase::Upper | LetterCase::Toggle => Vec::new(),
    };
    /* `str::to_lowercase` spells a sigma by its place in the word: read
    each character's part of the whole text's mapping. */
    let whole = text.to_lowercase();
    let mut small = whole.chars();
    let mut chars = text.char_indices().peekable();
    let mut out = Vec::new();
    while let Some((i, c)) = chars.next() {
        let lower: String = small.by_ref().take(c.to_lowercase().count()).collect();
        let turkic = matches!(c, 'i' | 'I' | 'İ') && turkic(i);
        let lower = match c {
            'I' if turkic && chars.peek().is_none_or(|(_, n)| *n != '\u{307}') => "ı".to_owned(),
            'İ' if turkic => "i".to_owned(),
            _ => lower,
        };
        out.push(match case {
            LetterCase::Upper => upper(c, turkic),
            LetterCase::Toggle if c.is_lowercase() => upper(c, turkic),
            _ if capitals.binary_search(&i).is_ok() => title(c, turkic),
            _ => lower,
        });
    }
    out
}

/// Is `f`'s result computed (module docs)? A web link's or a text form
/// field's is the author's own text.
fn is_computed(f: &Field) -> bool {
    let keyword = f.instruction.split_whitespace().next().unwrap_or_default();
    f.is_local()
        && !["HYPERLINK", "FORMTEXT"]
            .iter()
            .any(|k| keyword.eq_ignore_ascii_case(k))
}

/// The byte ranges of `para` a case change leaves alone: objects and
/// computed field results.
fn untouchable(para: &Paragraph) -> Vec<(u32, u32)> {
    let sentinel = '\u{FFFC}'.len_utf8() as u32;
    let objects = para.inline_objects.iter().map(|o| (o.at, o.at + sentinel));
    let fields = para.fields.iter().filter(|f| is_computed(f));
    objects.chain(fields.map(|f| (f.start, f.end))).collect()
}

impl DocumentTree {
    /// Is the text at byte `at` of `para` (at `path`) Turkish or
    /// Azerbaijani? `memo`: the answer per formatting span.
    fn is_turkic(
        &self,
        path: &BlockPath,
        para: &Paragraph,
        at: u32,
        memo: &mut HashMap<Option<usize>, bool>,
    ) -> bool {
        let span = para.spans.iter().position(|s| s.start <= at && at < s.end);
        *memo.entry(span).or_insert_with(|| {
            let own: Option<&SpanStyle> = span.map(|i| &para.spans[i].style);
            let look = self.resolve_text_style_at(path, para.style_id.as_deref(), own);
            let lang = look.lang.and_then(|l| l.val).unwrap_or_default();
            let primary = lang.split(['-', '_']).next().unwrap_or_default();
            ["tr", "az"].iter().any(|l| primary.eq_ignore_ascii_case(l))
        })
    }

    /// What `case` respells in the characters `target` covers.
    fn respelled(
        &self,
        target: &RangeTarget,
        para: &Paragraph,
        live: &LiveText,
        case: LetterCase,
    ) -> Vec<Respelled> {
        let (lo, hi) = (para.snap_offset(target.lo), para.snap_offset(target.hi));
        if !live.at.iter().any(|&(_, at)| lo <= at && at < hi) {
            return Vec::new();
        }
        let fixed = untouchable(para);
        let mut memo = HashMap::new();
        let at_live = |i: usize| live.at[live.at.partition_point(|&(l, _)| l < i)].1;
        let spelled = respell(&live.text, case, &mut |i| {
            self.is_turkic(&target.path, para, at_live(i), &mut memo)
        });
        let mut out = Vec::new();
        for ((&(_, at), c), text) in live.at.iter().zip(live.text.chars()).zip(spelled) {
            let mut same = text.chars();
            let changed = same.next() != Some(c) || same.next().is_some();
            let touched = lo <= at && at < hi && !fixed.iter().any(|&(a, b)| a <= at && at < b);
            if changed && touched {
                let len = c.len_utf8() as u32;
                out.push(Respelled { at, len, text });
            }
        }
        out
    }

    /// Issue #847 — the case the next Shift+F3 gives `targets`: lowercase →
    /// capitalized → UPPERCASE → lowercase, where "capitalized" is Sentence
    /// case for a selection that holds the end of a sentence and Capitalize
    /// Each Word for a phrase. It is read off the text as it stands; text
    /// in none of the three becomes UPPERCASE. A case that would change
    /// nothing (one letter has no third form) is skipped; `None`: no letter
    /// here has a case.
    pub fn next_letter_case(&self, targets: &[RangeTarget]) -> Option<LetterCase> {
        let covered: Vec<(&RangeTarget, &Paragraph, LiveText)> = targets
            .iter()
            .filter_map(|t| {
                let para = self.paragraph_at_path(&t.path)?;
                Some((t, para, LiveText::of(para)))
            })
            .collect();
        let has_sentence = covered.iter().any(|(t, _, live)| {
            live.at
                .iter()
                .zip(live.text.chars())
                .any(|(&(_, at), c)| t.lo <= at && at < t.hi && ends_sentence(c))
        });
        let capitalized = if has_sentence {
            LetterCase::Sentence
        } else {
            LetterCase::EachWord
        };
        let cycle = [LetterCase::Lower, capitalized, LetterCase::Upper];
        let changes = |case: LetterCase| {
            covered
                .iter()
                .any(|(t, para, live)| !self.respelled(t, para, live, case).is_empty())
        };
        /* The last form it is in: `A` is capitalized AND in capitals. */
        let now = cycle.iter().rposition(|c| !changes(*c)).unwrap_or(1);
        (now + 1..=now + 3)
            .map(|i| cycle[i % 3])
            .find(|c| changes(*c))
    }

    /// Issue #847 — `targets` in `case` (module docs), recorded with
    /// `review`. `None` when every letter is spelled so already.
    pub fn try_change_case(
        &self,
        targets: &[RangeTarget],
        case: LetterCase,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<CaseChange> {
        let mut paths = Vec::new();
        let mut plans = Vec::new();
        for t in targets {
            let Some(para) = self.paragraph_at_path(&t.path) else {
                continue;
            };
            let live = LiveText::of(para);
            let respelled = self.respelled(t, para, &live, case);
            if !respelled.is_empty() {
                paths.push(t.path.clone());
                plans.push(match review {
                    Some(stamp) => self.stretches(t, para, &live, respelled, stamp.author),
                    None => vec![Stretch::in_place(respelled)],
                });
            }
        }
        if plans.is_empty() {
            return None;
        }
        let mut blocks = self.blocks.clone();
        let mut edits: Vec<Vec<TextEdit>> = vec![Vec::new(); plans.len()];
        mutate_changed_paragraphs_in_top(&mut blocks, &paths, |k, para| {
            for stretch in plans[k].iter().rev() {
                stretch.apply(para, review, &mut edits[k]);
            }
            true
        });
        let mut doc = self.with_blocks(blocks);
        for (path, edits) in paths.iter().zip(&edits) {
            for edit in edits {
                doc.remap_text_edit_record(path, *edit);
            }
        }
        let moved = paths
            .into_iter()
            .zip(plans)
            .map(|(path, plan)| (path, offset_steps(&plan)))
            .collect();
        Some(CaseChange { doc, moved })
    }

    /// Cut what changes in `target` into the stretches review mode records
    /// (module docs): text that is in one link / comment / field, not
    /// interrupted by an object, a computed field or deleted text, and
    /// either all `author`'s own pending insertion or none of it — from the
    /// start of its first word that changes to the end of its last.
    fn stretches(
        &self,
        target: &RangeTarget,
        para: &Paragraph,
        live: &LiveText,
        respelled: Vec<Respelled>,
        author: &str,
    ) -> Vec<Stretch> {
        let own: Vec<(u32, u32)> = para
            .revisions
            .iter()
            .filter(|r| r.kind == RevisionKind::Insert && r.author == author)
            .map(|r| (r.start, r.end))
            .collect();
        let comments = self
            .comment_ranges
            .iter()
            .flat_map(|r| [&r.start, &r.end])
            .filter(|pos| pos.path == target.path)
            .map(|pos| pos.offset);
        /* The edges of bookmarks and content controls: the words between two
        of them stay between them, whichever spelling the review keeps. What
        a spelling check left behind and white space bound nothing. */
        let markers = para
            .source_markup
            .as_deref()
            .filter(|m| m.offsets_valid(para.text.len()))
            .into_iter()
            .flat_map(|m| &m.markers)
            .filter(|m| !m.xml.trim_ascii().is_empty() && !m.xml.starts_with(b"<w:proofErr"))
            .map(|m| m.at);
        let mut cuts: Vec<u32> = own
            .iter()
            .copied()
            .chain(para.hyperlinks.iter().map(|h| (h.start, h.end)))
            .chain(para.fields.iter().map(|f| (f.start, f.end)))
            .chain(untouchable(para))
            .flat_map(|(a, b)| [a, b])
            .chain(comments)
            .chain(markers)
            .collect();
        cuts.sort_unstable();
        let words = word_units(&live.text);
        /* The word around the character at `at`, as paragraph offsets. */
        let word_of = |at: u32| -> (u32, u32) {
            let i = live.at.partition_point(|&(_, p)| p < at);
            let unit = words[words.partition_point(|u| u.end <= live.at[i].0)];
            let first = live.at.partition_point(|&(l, _)| l < unit.start);
            let after = live.at.partition_point(|&(l, _)| l < unit.end);
            let last = live.at[after - 1].1;
            let len = para.text[last as usize..]
                .chars()
                .next()
                .map_or(0, char::len_utf8);
            (live.at[first].1, last + len as u32)
        };
        /* The uninterrupted text around `at`: between two cuts, and between
        the deleted text on either side. */
        let around = |at: u32| -> (u32, u32) {
            let (mut a, mut b) = (0, para.text.len() as u32);
            let deleted = para
                .revisions
                .iter()
                .filter(|r| r.kind.removes_on_accept())
                .flat_map(|r| [r.start, r.end]);
            for cut in cuts.iter().copied().chain(deleted) {
                if cut <= at {
                    a = a.max(cut);
                } else {
                    b = b.min(cut);
                }
            }
            (a.max(target.lo), b.min(target.hi))
        };
        let mut out: Vec<Stretch> = Vec::new();
        for r in respelled {
            let (a, b) = around(r.at);
            let (word_from, word_to) = word_of(r.at);
            let (from, to) = (word_from.max(a), word_to.min(b));
            match out.last_mut() {
                Some(last) if a <= last.from => {
                    last.to = to;
                    last.respelled.push(r);
                }
                _ => out.push(Stretch {
                    from,
                    to,
                    tracked: !own.iter().any(|&(s, e)| s <= r.at && r.at < e),
                    respelled: vec![r],
                }),
            }
        }
        out
    }
}

/// Text `[from, to)` of one paragraph whose spelling changes.
struct Stretch {
    from: u32,
    to: u32,
    /// Recorded as a replacement; else respelled in place.
    tracked: bool,
    respelled: Vec<Respelled>,
}

impl Stretch {
    fn in_place(respelled: Vec<Respelled>) -> Self {
        Self {
            from: 0,
            to: 0,
            tracked: false,
            respelled,
        }
    }

    /// Perform it on `para`, whose offsets up to its end still hold.
    fn apply(
        &self,
        para: &mut Paragraph,
        review: Option<ReviewStamp<'_>>,
        edits: &mut Vec<TextEdit>,
    ) {
        if let (true, Some(stamp)) = (self.tracked, review) {
            /* The new spelling, and each formatting span's part of it. */
            let mut text = String::new();
            let mut parts: Vec<(u32, SpanStyle)> = Vec::new();
            let mut at = self.from;
            let copy = |text: &mut String, a: u32, b: u32| {
                text.push_str(&para.text[a as usize..b as usize]);
            };
            let mut bounds: Vec<u32> = para
                .spans
                .iter()
                .flat_map(|s| [s.start, s.end])
                .filter(|&o| self.from < o && o < self.to)
                .chain([self.from, self.to])
                .collect();
            bounds.sort_unstable();
            bounds.dedup();
            let mut respelled = self.respelled.iter().peekable();
            for piece in bounds.windows(2) {
                parts.push((text.len() as u32, para.style_at(piece[0]).for_typing()));
                while let Some(r) = respelled.next_if(|r| r.at < piece[1]) {
                    copy(&mut text, at, r.at);
                    text.push_str(&r.text);
                    at = r.at + r.len;
                }
                copy(&mut text, at, piece[1]);
                at = piece[1];
            }
            edits.push(tracked::record_replacement(
                para,
                (self.from, self.to),
                &text,
                &parts,
                stamp,
            ));
            return;
        }
        for r in self.respelled.iter().rev() {
            let old_len = para.text.len() as u32;
            if r.text.len() as u32 == r.len {
                para.splice_text(r.at, r.len, &r.text);
                continue;
            }
            /* As `fields::restamp_paragraph`: the overlays, then the source
            markup, then (the caller) the comment anchors. */
            let inserted = r.text.len() as u32;
            *para = para.with_spliced_range(r.at, r.at + r.len, &r.text);
            SourceMarkup::note_replace(
                &mut para.source_markup,
                old_len,
                r.at,
                r.at + r.len,
                inserted,
            );
            edits.push(TextEdit {
                at: r.at,
                removed: r.len,
                inserted,
            });
        }
    }
}

/// The offset map of a paragraph's `plan` ([`CaseChange::map`]): pairs
/// `(old, new)` in order; an offset moves with the last pair before it.
fn offset_steps(plan: &[Stretch]) -> Vec<(u32, u32)> {
    let mut steps = Vec::new();
    let mut shift = 0i64;
    let mut step = |old: u32, shift: i64| steps.push((old, (i64::from(old) + shift) as u32));
    for s in plan {
        /* The new spelling stands behind the old one: a position past the
        first letter's start moves into it. */
        if s.tracked {
            shift += i64::from(s.to - s.from);
            step(s.from + 1, shift);
        }
        for r in &s.respelled {
            let grown = r.text.len() as i64 - i64::from(r.len);
            if grown != 0 {
                shift += grown;
                step(r.at + r.len, shift);
            }
        }
    }
    steps
}
