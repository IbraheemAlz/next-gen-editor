//! Formatting armed at a bare caret for the text typed next ("sticky"
//! formatting, Backlog #11): Ctrl+B, a colour, Ctrl+Space.
//!
//! Typed text takes the formatting beside the caret
//! ([`HiddenText::typing_style`]) and what is armed goes over it. A style
//! patch can only SET a property, so the plain look Ctrl+Space asks for is no
//! patch (issue #902: spelled as one, the run said `<w:b w:val="0"/>` and
//! still named its character style): the text then starts from nothing
//! ([`TypingFormat::plain`]).

use serde::{Deserialize, Serialize};

use crate::{
    DocumentTree, HiddenText, LogicalPos, Paragraph, SpanStyle, clear_format::cleared_run,
    mutate_paragraph_in_top,
};

/// See the module docs. Persisted where a bare [`SpanStyle`] used to be: one
/// written then reads as a patch, and one that is only a patch is written
/// the same.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct TypingFormat {
    /// The text starts from the look of its paragraph, not from the
    /// formatting beside the caret.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub plain: bool,
    /// What goes over that.
    #[serde(flatten)]
    pub patch: SpanStyle,
}

impl From<SpanStyle> for TypingFormat {
    fn from(patch: SpanStyle) -> Self {
        Self {
            plain: false,
            patch,
        }
    }
}

impl TypingFormat {
    /// `patch` over what is armed. "In no character style" stays said (the
    /// text beside the caret may be in one), where a formatting patch on text
    /// only empties the name.
    pub fn arm(&mut self, patch: SpanStyle) {
        let char_style = patch.char_style.clone();
        if patch.lang.is_some() {
            /* Issue #1154 — the text is in one language: the last named. */
            self.patch.lang = None;
        }
        self.patch = std::mem::take(&mut self.patch).merged_with(patch);
        if char_style.is_some() {
            self.patch.char_style = char_style;
        }
    }

    /// Ctrl+Space: the text starts from nothing. Of what was armed, what
    /// clearing keeps stays (the highlight).
    pub fn arm_plain(&mut self) {
        self.plain = true;
        self.patch = cleared_run(&self.patch);
    }

    /// The own formatting of text put into `para`, where typing gives it
    /// `own`; `hidden` are the rules of `para`'s place.
    pub fn over(&self, own: SpanStyle, para: &Paragraph, hidden: &HiddenText<'_>) -> SpanStyle {
        let own = if self.plain {
            hidden.plain_typing_style(para, &own)
        } else {
            own
        };
        own.formatted_with(self.patch.clone())
    }
}

impl HiddenText<'_> {
    /// `own`, the formatting typing gives text in `p`, as Ctrl+Space leaves
    /// it: the paragraph's look, with what clearing keeps
    /// ([`DocumentTree::try_clear_formatting`]). It shows, whatever the
    /// paragraph's style hides (issue #857).
    pub fn plain_typing_style(&self, p: &Paragraph, own: &SpanStyle) -> SpanStyle {
        self.unhidden(p, cleared_run(own))
    }
}

impl DocumentTree {
    /// The text just put in at `at`, up to byte `end` of its paragraph,
    /// formatted as `armed` says.
    pub fn with_typing_format(&self, at: &LogicalPos, end: u32, armed: &TypingFormat) -> Self {
        let mut doc = self.clone();
        if armed.plain {
            let layer = self.table_layer_at(&at.path);
            let hidden = self.hidden_on_screen().in_table_cell(layer.as_ref());
            let _ = mutate_paragraph_in_top(&mut doc.blocks, &at.path, |p| {
                *p = p.restyle_with(at.offset, end, |own| hidden.plain_typing_style(p, &own));
            });
        }
        if armed.patch == SpanStyle::default() {
            return doc;
        }
        let to = LogicalPos::new(at.path.clone(), end);
        doc.apply_style(at.clone(), to, armed.patch.clone())
    }
}
