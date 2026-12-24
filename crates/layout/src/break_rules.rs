//! What a break CHARACTER does to the lines around it: the document- and
//! container-dependent half of line composition ([`crate::paragraph`]).

use crate::boxes::LineBox;

/// How the composer treats the break characters of a paragraph's text. The
/// default is Word's own behaviour for a body paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BreakRules {
    /// Issue #603 — a justified line that a soft break (Shift+Enter: U+2028,
    /// `<w:cr/>`) ends is stretched to the full width, like a line that
    /// wrapped. Off under `<w:compat><w:doNotExpandShiftReturn/>`.
    pub expand_soft_break: bool,
    /// Issue #1241 — a justified line may squeeze its spaces to take one
    /// more word ([`takes_by_squeezing`]), as Word does since its
    /// compatibility mode 15.
    pub squeeze_spaces: bool,
}

impl Default for BreakRules {
    fn default() -> Self {
        BreakRules {
            expand_soft_break: true,
            squeeze_spaces: true,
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

impl BreakRules {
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

/// Issue #603 — the ONE white space justification stretches, as in Word:
/// U+0020. A no-break space, an em space, an ideographic space … keep the
/// width they were typed for, and a tab the one its stop gives it.
pub(crate) fn is_justify_space(c: char) -> bool {
    c == ' '
}
