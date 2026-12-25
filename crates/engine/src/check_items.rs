//! Issue #1226 — a checklist: a list with a box in front of each item, and the
//! tick in the box.
//!
//! What stands in the file is Word's (Word for the web, a file typed there and
//! downloaded, 25 December 2026):
//!
//! - the list is a bulleted one like any other. All nine levels have the same
//!   sign, U+F0A8 in Wingdings, an empty square ([`LvlDef::is_check_box`]). No
//!   extension calls it a checklist, no content control stands in it;
//! - a ticked item is struck through: `<w:strike/>` on its runs and on its
//!   paragraph mark, and that is all. From this Word shows the tick when the
//!   file is opened again.
//!
//! So a tick is formatting. It is recorded in review mode, taken back, copied
//! and saved as such, and a program that knows no checklists shows a box and
//! struck text. Of text and mark the MARK decides ([`HiddenText::ticked`]):
//! every item has one, also an item without text.

use text_pipeline::SymbolFont;

use crate::numbering::{LvlDef, NumFmt};
use crate::{HiddenText, Paragraph, SpanStyle};

/// The boxes as a reader sees them. Layout draws both
/// (`layout::check_box`), whatever faces are loaded.
const EMPTY_BOX: &str = "\u{2610}";
const TICKED_BOX: &str = "\u{2611}";

impl LvlDef {
    /// Whether the items on this level have a box to tick in front of them.
    /// A symbol font's letters stand in the file at their own codes, too.
    pub fn is_check_box(&self) -> bool {
        let of_the_font = || {
            let font = self.marker_font.as_deref()?;
            Some(SymbolFont::of_family(font)? == SymbolFont::Wingdings)
        };
        let mut sign = self.lvl_text.chars();
        self.num_fmt == NumFmt::Bullet
            && matches!(sign.next(), Some('\u{F0A8}' | '\u{A8}'))
            && sign.next().is_none()
            && of_the_font() == Some(true)
    }
}

/// What stands in front of an item of a checklist.
pub(crate) fn box_of(ticked: bool) -> &'static str {
    if ticked { TICKED_BOX } else { EMPTY_BOX }
}

impl HiddenText<'_> {
    /// Whether `p` is an item of a checklist, and ticked.
    pub fn ticked(&self, p: &Paragraph) -> Option<bool> {
        self.list_level(p)?.is_check_box().then(|| {
            let mark = p.mark_style.as_deref().cloned().unwrap_or_default();
            self.look_in(p).of(&mark).strike == Some(true)
        })
    }

    /// The box a reader sees in front of `p`, and whether there is a tick in
    /// it. `None`: no box, or one that is hidden with its item.
    pub fn tick_box(&self, p: &Paragraph) -> Option<bool> {
        self.ticked(p).filter(|_| !self.hides_marker(p))
    }

    /// An item Enter made that has no text is one nobody has done: Word begins
    /// it with an empty box behind a ticked one.
    pub(crate) fn untick_without_text(&self, half: &mut Paragraph) {
        if half.text.is_empty() && self.ticked(half) == Some(true) {
            let own = half.mark_style.as_deref().cloned().unwrap_or_default();
            let plain = SpanStyle {
                strike: Some(false),
                ..SpanStyle::default()
            };
            half.mark_style = half.mark_from(self.look_in(half).set_by_hand(own, &plain));
        }
    }
}

#[cfg(test)]
#[path = "check_items_tests.rs"]
mod tests;
