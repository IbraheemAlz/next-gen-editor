//! Issue #1077 — the "Text Wrapping" break (`<w:br w:clear>`, ECMA-376
//! §17.18.3): a line break behind which the text goes on below the floating
//! objects beside its line, not between them.
//!
//! In the text it is the line break it also is (U+2028), so typing, deleting
//! and review need no rule for it. What it says beyond that stands in the
//! element it is saved as, the [`MarkerRole::Break`] of its character (issue
//! #871), which goes where the character goes. Nothing else holds it; a copy
//! is an ordinary line break so far (#1352).

use crate::text_input::LINE_BREAK;
use crate::{DocumentTree, LogicalPos, MarkerRole, Paragraph, SourceMarker};

/// Which objects a line break leaves above it. The sides are the text's: the
/// leading one, `left` in the file, is where the paragraph's lines begin, the
/// right one in a right-to-left paragraph (measured in Word for the web).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BreakClear {
    All,
    Leading,
    Trailing,
}

/// The element Word writes for Breaks > Text Wrapping.
const TEXT_WRAPPING_BREAK: &str = r#"<w:br w:type="textWrapping" w:clear="all"/>"#;

impl BreakClear {
    /// What the `<w:br …/>` of a line break says; `None` for an ordinary one.
    fn said_by(element: &[u8]) -> Option<Self> {
        let clear = crate::xml_attr(std::str::from_utf8(element).ok()?, "w:clear")?;
        Some(match clear.as_str() {
            "all" => Self::All,
            "left" => Self::Leading,
            "right" => Self::Trailing,
            _ => return None,
        })
    }
}

impl Paragraph {
    /// The line breaks of the text that clear something, each by its byte.
    pub fn clearing_breaks(&self) -> Vec<(u32, BreakClear)> {
        let markup = self.source_markup.as_deref();
        let Some(markup) = markup.filter(|m| m.offsets_valid(self.text.len())) else {
            return Vec::new();
        };
        let is_line_break = |at: u32| {
            let rest = self.text.get(at as usize..);
            rest.is_some_and(|rest| rest.starts_with(LINE_BREAK))
        };
        markup
            .markers
            .iter()
            .filter(|mk| mk.role == MarkerRole::Break && is_line_break(mk.at))
            .filter_map(|mk| Some((mk.at, BreakClear::said_by(&mk.xml)?)))
            .collect()
    }
}

impl DocumentTree {
    /// The line break at `at` as one that clears both sides. Without a line
    /// break there the tree stays as it is.
    pub fn with_text_wrapping_break(mut self, at: &LogicalPos) -> Self {
        let here = self.paragraph_at_path(&at.path);
        let rest = here.and_then(|p| p.text.get(at.offset as usize..));
        if rest.is_some_and(|rest| rest.starts_with(LINE_BREAK)) {
            crate::mutate_paragraph_in_top(&mut self.blocks, &at.path, |p| {
                p.add_marker(SourceMarker {
                    role: MarkerRole::Break,
                    ..SourceMarker::verbatim(at.offset, TEXT_WRAPPING_BREAK.into())
                });
            });
        }
        self
    }
}

#[cfg(test)]
#[path = "clearing_break_tests.rs"]
mod tests;
