//! Issue #1077 — the "Text Wrapping" break (`<w:br w:clear>`, ECMA-376
//! §17.18.3): a line break behind which the text goes on below the floating
//! objects beside its line, not between them.
//!
//! In the text it is the line break it also is (U+2028), so typing, deleting
//! and review need no rule for it. What it says beyond that stands in the
//! element it is saved as, the [`MarkerRole::Break`] of its character (issue
//! #871), which goes where the character goes. Nothing else holds it. A copy
//! says it as HTML does, `<br clear="all">` (issue #1352).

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

impl BreakClear {
    /// What the `<w:br …/>` of a line break says; `None` for an ordinary one.
    fn said_by(element: &[u8]) -> Option<Self> {
        let clear = crate::xml_attr(std::str::from_utf8(element).ok()?, "w:clear")?;
        Self::of_word(&clear)
    }

    fn of_word(word: &str) -> Option<Self> {
        let all = [Self::All, Self::Leading, Self::Trailing];
        all.into_iter().find(|clear| clear.word() == word)
    }

    /// The word of the file, and of HTML's `<br clear>`.
    pub(crate) const fn word(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Leading => "left",
            Self::Trailing => "right",
        }
    }

    /// What `<br clear="word">` clears, in text that runs from left to right.
    pub(crate) fn of_html(word: &str) -> Option<Self> {
        Self::of_word(&word.trim().to_ascii_lowercase())
    }

    /// HTML means the sides of the page: the same one in text that runs from
    /// right to left.
    pub(crate) const fn on_page(self, rtl: bool) -> Self {
        match self {
            Self::Leading if rtl => Self::Trailing,
            Self::Trailing if rtl => Self::Leading,
            same => same,
        }
    }

    /// The marker that makes the line break at `at` one that clears this.
    pub(crate) fn marker(self, at: u32) -> SourceMarker {
        /* The element Word writes for Breaks > Text Wrapping. */
        let word = self.word();
        let xml = format!(r#"<w:br w:type="textWrapping" w:clear="{word}"/>"#);
        SourceMarker {
            role: MarkerRole::Break,
            ..SourceMarker::verbatim(at, xml.into())
        }
    }
}

impl Paragraph {
    /// What `mk`, a marker of this text, makes the line break at its place
    /// clear.
    pub(crate) fn cleared_by(&self, mk: &SourceMarker) -> Option<BreakClear> {
        let rest = self.text.get(mk.at as usize..)?;
        let line_break = mk.role == MarkerRole::Break && rest.starts_with(LINE_BREAK);
        line_break.then(|| BreakClear::said_by(&mk.xml))?
    }

    /// The line breaks of the text that clear something, each by its byte.
    pub fn clearing_breaks(&self) -> Vec<(u32, BreakClear)> {
        let markup = self.source_markup.as_deref();
        let Some(markup) = markup.filter(|m| m.offsets_valid(self.text.len())) else {
            return Vec::new();
        };
        let markers = markup.markers.iter();
        markers
            .filter_map(|mk| Some((mk.at, self.cleared_by(mk)?)))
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
                p.add_marker(BreakClear::All.marker(at.offset));
            });
        }
        self
    }
}

#[cfg(test)]
#[path = "clearing_break_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "clearing_break_html_tests.rs"]
mod html_tests;
