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
}

impl Default for BreakRules {
    fn default() -> Self {
        BreakRules {
            expand_soft_break: true,
        }
    }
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

/// Issue #603 — the ONE white space justification stretches, as in Word:
/// U+0020. A no-break space, an em space, an ideographic space … keep the
/// width they were typed for, and a tab the one its stop gives it.
pub(crate) fn is_justify_space(c: char) -> bool {
    c == ' '
}
