//! Issues #335 / #326 — the hyphen a line draws when it breaks inside a
//! word: after a U+00AD SOFT HYPHEN (`<w:softHyphen/>`), or at an
//! automatic hyphenation point.
//!
//! The hyphen is never part of the source text. It is ONE `synthetic`
//! glyph appended at the line's logical end — exactly the Kashida tatweel
//! rule: drawn like any glyph, skipped by caret / hit-test slot emission
//! and by the accessibility mirror (which reads the text, not glyphs);
//! PDF export maps it to the character it draws in `/ToUnicode`.

use crate::boxes::{LineBox, LineHyphen, PositionedGlyph};
use crate::line_fill::ComposedLine;
use crate::paragraph::{ParagraphConfig, style_at};
use crate::probe::Probe;
use std::ops::Range;
use text_pipeline::{
    FontStack, Hyphenator, LoadedFont, Script, ShapingDirection, is_complex_script, script_of,
};

/// Issue #1160 — a word of more letters is not hyphenated (a key, a DNA
/// sequence): it goes on over many lines, and each would read all of it again.
/// The longest words of a dictionary have not half of them.
const MAX_WORD_LETTERS: usize = 200;

/// Issue #326 — automatic hyphenation for one paragraph
/// (`<w:autoHyphenation/>` on, `<w:suppressAutoHyphens/>` off).
///
/// The composer consults it only when a word overflows the line: hyphenation
/// points never join the normal break opportunities (their width sums would
/// cut through kerning), they are offered for the overflowing word alone.
#[derive(Debug, Clone)]
pub struct AutoHyphenation<'a> {
    /// Byte ranges of the paragraph text in a language with patterns
    /// (sorted, disjoint), each with its hyphenator. Text outside every
    /// range is never hyphenated.
    pub ranges: &'a [(Range<u32>, &'static Hyphenator)],
    /// `<w:hyphenationZone>` in layout px: a word is hyphenated only when
    /// moving it to the next line would leave a wider gap than this.
    pub zone_px: f32,
    /// `<w:consecutiveHyphenLimit>`: the most consecutive hyphenated lines;
    /// `0` = no limit.
    pub consecutive_limit: u32,
    /// `<w:doNotHyphenateCaps/>`: words in all capitals stay whole.
    pub no_caps: bool,
}

/// Issue #326 — where to hyphenate the word overflowing the line
/// `[line_start, …)` at `segment`, `[seg_from, seg_end)` (the text after
/// the last break opportunity that fit, `line_width` wide so far), or
/// `None` to leave it to the ordinary greedy break.
///
/// Rules, in order: the consecutive-hyphen limit (every hyphenated line
/// counts, author soft hyphens included); the segment's first word must be
/// letters only (leading / trailing punctuation allowed, never an inner
/// apostrophe, digit or hyphen), not the paragraph's last word, not complex
/// script (Arabic never hyphenates), not all capitals under
/// `doNotHyphenateCaps`, and inside one hyphenation range; the gap the
/// word would leave if it moved down must exceed the hyphenation zone;
/// then the LATEST pattern point whose prefix + the drawn hyphen still
/// fits wins.
///
/// Issue #761 — the points are always the WHOLE word's: when `seg_from`
/// lies inside a word (an earlier line hyphenated it and the rest is still
/// longer than a line), the word starts where its letters do, before
/// `seg_from`; the patterns run on the whole word once and only its points
/// past `seg_from` are candidates. Run on the fragment, the patterns saw a
/// word start that is not one and counted the left / right minimums from
/// it.
///
/// `max_width` is the width of the line being filled (issue #760: the
/// first line of a first-line-indented paragraph is narrower).
pub(crate) fn auto_hyphen_point(
    probe: &Probe<'_, '_>,
    hy: &AutoHyphenation<'_>,
    previous: &[ComposedLine],
    line_start: usize,
    segment: Range<usize>,
    line_width: f32,
    max_width: f32,
) -> Option<usize> {
    let cfg = probe.cfg;
    let (seg_from, seg_end) = (segment.start, segment.end);
    if hy.consecutive_limit > 0 {
        let limit = hy.consecutive_limit as usize;
        let last = previous.iter().rev().take(limit);
        if last.take_while(|l| !l.line.hyphen.is_none()).count() == limit {
            return None;
        }
    }
    if max_width - line_width <= hy.zone_px {
        return None;
    }
    let segment = cfg.text.get(seg_from..seg_end)?;
    let (lead, _) = segment
        .char_indices()
        .take(MAX_WORD_LETTERS)
        .find(|(_, c)| c.is_alphabetic())?;
    /* Issue #761 — back to the word's real start over the letters before
    `seg_from` (there when `seg_from` is an earlier line's hyphenation
    point). Points at or before `seg_from` are skipped below, so a word
    that began on an earlier line only lends its context. */
    let first = seg_from + lead;
    let letters = |chars: &mut dyn Iterator<Item = char>| {
        chars
            .take_while(|c| c.is_alphabetic())
            .take(MAX_WORD_LETTERS + 1)
            .fold((0, 0), |(n, bytes), c| (n + 1, bytes + c.len_utf8()))
    };
    let (before, back) = letters(&mut cfg.text[..first].chars().rev());
    let (behind, on) = letters(&mut segment[lead..].chars());
    if before + behind > MAX_WORD_LETTERS {
        return None;
    }
    let (word_start, word_end) = (first - back, first + on);
    let word = &cfg.text[word_start..word_end];
    /* Only trailing punctuation / spaces after the word inside its
    segment: an apostrophe, digit or hyphen joins a compound. */
    let mut tail = cfg.text[word_end..seg_end]
        .chars()
        .take_while(|c| !c.is_whitespace());
    if tail.any(|c| c.is_alphanumeric() || c == '\'' || c == '\u{2019}') {
        return None;
    }
    /* Never the paragraph's last word. */
    if !cfg.text[word_end..].chars().any(char::is_alphanumeric) {
        return None;
    }
    if word.chars().any(is_complex_script) {
        return None;
    }
    if hy.no_caps && !word.chars().any(char::is_lowercase) {
        return None;
    }
    let next = hy
        .ranges
        .partition_point(|(r, _)| (r.end as usize) < word_end);
    let (_, hyphenator) = hy
        .ranges
        .get(next)
        .filter(|(r, _)| r.start as usize <= word_start)?;
    let char_starts: Vec<usize> = word.char_indices().map(|(i, _)| i).collect();
    for &ci in hyphenator.hyphenate(word).iter().rev() {
        let at = word_start + *char_starts.get(ci)?;
        /* Points behind this line's text are the earlier lines'. */
        if at <= seg_from {
            break;
        }
        let prefix = probe.advance(line_start, seg_from..at);
        let hyphen = break_hyphen_advance(cfg, line_start, at);
        if line_width + prefix + hyphen <= max_width {
            return Some(at);
        }
    }
    None
}

/// The characters a break hyphen may draw, in preference order: U+002D
/// HYPHEN-MINUS (what Word draws), else U+2010 HYPHEN (a face such as
/// Noto Naskh Arabic carries only the latter).
pub const BREAK_HYPHEN_CHARS: [char; 2] = ['-', '\u{2010}'];

/// The glyph a break hyphen draws in `face` at `px_size`: `(glyph id,
/// advance, character)`. `None` when the face has neither character —
/// the line then breaks without a drawn hyphen rather than painting a
/// missing-glyph box.
pub fn hyphen_glyph(face: &LoadedFont, px_size: f32) -> Option<(u16, f32, char)> {
    BREAK_HYPHEN_CHARS.iter().find_map(|&ch| {
        let gid = face.glyph_id(ch).filter(|g| *g != 0)?;
        let adv = face.glyph_metrics(ch, px_size).ok()?.advance_width;
        Some((gid, adv, ch))
    })
}

/// `true` when the text before byte `end` ends with a U+00AD SOFT HYPHEN.
pub fn ends_at_soft_hyphen(text: &str, end: usize) -> bool {
    text.get(..end)
        .is_some_and(|t| t.ends_with(engine::run_content::SOFT_HYPHEN))
}

/// The advance the break hyphen adds to a line ending at byte `end` — the
/// greedy fitter's estimate. Resolves the face exactly as `build_line`
/// shapes the character before the break (span at that byte, its script
/// class, the span's matching face set), so the estimate agrees with the
/// glyph [`append_break_hyphen`] later draws.
pub fn break_hyphen_advance(cfg: &ParagraphConfig<'_>, line_start: usize, end: usize) -> f32 {
    let Some(prev) = cfg.text.get(line_start..end).and_then(|t| t.chars().last()) else {
        return 0.0;
    };
    let prev_at = end - prev.len_utf8();
    let Some(span) = style_at(cfg.spans, prev_at as u32) else {
        return 0.0;
    };
    /* The script class of the word the break sits in: that of the line's last
    letter (a Common soft hyphen joins the run before it). */
    let letter = cfg.text[line_start..end]
        .chars()
        .rev()
        .take(MAX_WORD_LETTERS)
        .find(|&c| script_of(c) != Script::Common);
    let (script, complex) = letter.map_or((Script::Common, false), |c| {
        (script_of(c), is_complex_script(c))
    });
    let sf = span.face_for(complex);
    let Some((_, face, _)) = cfg
        .fonts
        .resolve(script, sf.font_family, sf.bold, sf.italic)
    else {
        return 0.0;
    };
    hyphen_glyph(face, sf.px_size).map_or(0.0, |(_, adv, _)| adv)
}

/// Append the synthetic break hyphen to `line`, whose logical end is byte
/// `end`, and flag the line `kind`. The glyph joins the run holding the
/// line's last character, right after that character in reading order —
/// to its right in an LTR run, to its left in an RTL one — in the run's
/// own face and size. A no-op when no run ends at `end` or the face has
/// no hyphen glyph.
pub fn append_break_hyphen(line: &mut LineBox, fonts: &FontStack, end: usize, kind: LineHyphen) {
    let end = end as u32;
    let Some(run) = line
        .runs
        .iter_mut()
        .filter(|r| r.source_range.end == end && r.source_range.start < end)
        .last()
    else {
        return;
    };
    let Some(face) = fonts.face(&run.font) else {
        return;
    };
    let Some((gid, adv, _)) = hyphen_glyph(face, run.attrs.px_size) else {
        return;
    };
    /* The logically last character's glyphs: the largest cluster. */
    let Some(last_cluster) = run.glyphs.iter().map(|g| g.cluster).max() else {
        return;
    };
    let at = match run.direction {
        ShapingDirection::Ltr => run
            .glyphs
            .iter()
            .rposition(|g| g.cluster == last_cluster)
            .map_or(run.glyphs.len(), |i| i + 1),
        ShapingDirection::Rtl => run
            .glyphs
            .iter()
            .position(|g| g.cluster == last_cluster)
            .unwrap_or(0),
    };
    run.glyphs.insert(
        at,
        PositionedGlyph {
            id: gid,
            cluster: last_cluster,
            x_advance: adv,
            y_advance: 0.0,
            x_offset: 0.0,
            y_offset: 0.0,
            synthetic: true,
            inline_picture: None,
            inline_footnote_marker: None,
            inline_note_anchor: None,
            inline_object_height: 0.0,
            float: None,
            leader: None,
        },
    );
    line.width = line
        .runs
        .iter()
        .flat_map(|r| &r.glyphs)
        .map(|g| g.x_advance)
        .sum();
    line.hyphen = kind;
}

#[cfg(test)]
#[path = "hyphen_tests.rs"]
mod tests;
