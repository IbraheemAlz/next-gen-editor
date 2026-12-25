//! What a break CHARACTER does to the lines around it: the document- and
//! container-dependent half of line composition ([`crate::paragraph`]).

use crate::boxes::LineBox;
use crate::paragraph::SENTINEL_LEN;

/// How the composer treats the break characters of a paragraph's text. The
/// default is Word's own behaviour for a body paragraph.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BreakRules<'a> {
    /// Issue #603 — a justified line that a soft break (Shift+Enter: U+2028,
    /// `<w:cr/>`) ends is stretched to the full width, like a line that
    /// wrapped. Off under `<w:compat><w:doNotExpandShiftReturn/>`.
    pub expand_soft_break: bool,
    /// Issue #1241 — a justified line may squeeze its spaces to take one
    /// more word ([`takes_by_squeezing`]), as Word does since its
    /// compatibility mode 15.
    pub squeeze_spaces: bool,
    /// Issue #1077 — the line breaks behind which the text goes on below the
    /// floating objects ([`crate::clear_break`]), each by its byte.
    pub clearing: &'a [(u32, engine::BreakClear)],
    /// Issue #1189 — the words with a small text over them, ascending: a line
    /// takes such a word whole, and what stands over it ([`crate::guide`]).
    pub guides: &'a [crate::WordGuide],
}

impl Default for BreakRules<'_> {
    fn default() -> Self {
        BreakRules {
            expand_soft_break: true,
            squeeze_spaces: true,
            clearing: &[],
            guides: &[],
        }
    }
}

/// Issue #1241 — does a justified line take one more word that runs `over`
/// its end? Its spaces, `with` wide together when the word is on the line,
/// then give up `over`; without the word the line's spaces, `without` wide
/// together, are stretched by `short`. Word squeezes a space by a quarter of
/// its width at most, and by less than half of what it would be stretched by
/// (measured on 2,800 line ends of Word's own PDF: `tools/layout-compare`,
/// `make_probes.py`, `justify` and `justify-more`).
pub(crate) fn takes_by_squeezing(over: f32, with: f32, short: f32, without: f32) -> bool {
    over <= 0.25 * with && (without <= 0.0 || 2.0 * over * without < short * with)
}

impl BreakRules<'_> {
    /// What the line break at byte `at` clears.
    pub(crate) fn clears_at(self, at: usize) -> Option<engine::BreakClear> {
        let found = (self.clearing).binary_search_by_key(&at, |(b, _)| *b as usize);
        found.ok().map(|i| self.clearing[i].1)
    }

    /// Is `line` of `text` stretched although it did not wrap?
    pub(crate) fn stretches(self, line: &LineBox, text: &str) -> bool {
        self.expand_soft_break && ends_at_soft_break(line, text)
    }
}

/// Does a soft break stand right behind `line`? The composer keeps the break
/// character out of every line, so it is the first character past the line's
/// last byte.
fn ends_at_soft_break(line: &LineBox, text: &str) -> bool {
    let start = line.source_start as usize;
    let end = line
        .runs
        .iter()
        .map(|r| r.source_range.end as usize)
        .max()
        .unwrap_or(start)
        .max(start);
    text.get(end..)
        .and_then(|rest| rest.chars().next())
        .is_some_and(|c| c == '\u{2028}' || c == engine::run_content::CARRIAGE_RETURN)
}

/// The number of a note in a text, as far as line breaking goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteMark {
    /// Its character (U+FFFC) in the text.
    pub at: usize,
    /// It shows nothing itself: the author's own mark is the text behind it.
    pub own_mark_follows: bool,
}

/// Where a line of `text` may end: where `text_pipeline::break_opportunities`
/// says so, but never between a word and the number of a note behind it. The
/// number is a character of its word to Word, and goes on to the next line with
/// it (measured in its PDF); UAX #14 sees an object there, beside which a line
/// may always end. `notes` in the order they stand in.
pub fn line_opportunities(text: &str, notes: impl IntoIterator<Item = NoteMark>) -> Vec<usize> {
    let mut breaks = text_pipeline::break_opportunities(text);
    let mut glued = Vec::new();
    for note in notes {
        let front = text.get(..note.at).and_then(|t| t.chars().next_back());
        if front.is_some_and(|c| !c.is_whitespace() && c != '\u{200B}') {
            glued.push(note.at);
        }
        if note.own_mark_follows {
            glued.push(note.at + SENTINEL_LEN as usize);
        }
    }
    if !glued.is_empty() {
        breaks.retain(|b| *b == text.len() || glued.binary_search(b).is_err());
    }
    breaks
}

/// Issue #256 — the stand-in for a break character that does nothing where
/// it stands (a page break in a table cell). One byte long like the break, so
/// every offset into the text holds; UAX #14 gives it no line break
/// opportunity (class CM), the caret still stops on both sides of it, and it
/// takes no width ([`drop_inert_advances`]) and paints nothing.
pub const INERT_BREAK: char = '\u{1}';

/// Issue #256 — an [`INERT_BREAK`] takes no room: `at` gives a glyph's byte
/// in the shaped `text`.
pub(crate) fn drop_inert_advances(
    glyphs: &mut [text_pipeline::ShapedGlyph],
    text: &str,
    at: impl Fn(&text_pipeline::ShapedGlyph) -> u32,
) {
    if !text.contains(INERT_BREAK) {
        return;
    }
    for g in glyphs {
        if text.as_bytes().get(at(g) as usize) == Some(&(INERT_BREAK as u8)) {
            g.x_advance = 0.0;
        }
    }
}

/// Issue #1363 — how the spaces of a justified line share the room it has, or
/// lacks: up to half of its width a space grows, and shrinks, in proportion to
/// its width, and what is left after that goes to all of them alike. Measured in
/// Word's own PDF, on 102 lines that hold spaces of 8 and of 14 pt text
/// (`tools/layout-compare`, `make_probes.py`, `justify-more`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SpaceShares {
    /// Of a space's own width.
    by_width: f32,
    /// On top of that, whatever its width.
    alike: f32,
}

impl SpaceShares {
    /// The shares of `extra`, which is less than nothing in a squeezed line, for
    /// spaces of these `widths`. `None`: there is no space.
    pub(crate) fn of(widths: &[f32], extra: f32) -> Option<Self> {
        let first = *widths.first()?;
        let together: f32 = widths.iter().sum();
        /* Equally wide spaces share alike, by either half of the rule. */
        let by_width = if together <= 0.0 || widths.iter().all(|w| *w == first) {
            0.0
        } else {
            (extra / together).min(0.5)
        };
        Some(SpaceShares {
            by_width,
            alike: (extra - by_width * together) / widths.len() as f32,
        })
    }

    /// What a space `width` wide gets.
    pub(crate) fn at(self, width: f32) -> f32 {
        self.by_width * width + self.alike
    }
}

/// Issue #603 — the ONE white space justification stretches, as in Word:
/// U+0020. A no-break space, an em space, an ideographic space … keep the
/// width they were typed for, and a tab the one its stop gives it.
pub(crate) fn is_justify_space(c: char) -> bool {
    c == ' '
}
