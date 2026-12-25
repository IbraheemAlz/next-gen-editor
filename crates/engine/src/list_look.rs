//! How the number (or bullet) of a list item looks and where it stands
//! (issues #885 / #886 / #916). `list_count` says what the number reads; this
//! module holds the rest of what its level says, and the ONE rule for each:
//!
//! - **the look** ([`StyleCascade::marker_style`]): the number is formatted
//!   like the paragraph MARK, never like the text, and the level's own
//!   `<w:lvl><w:rPr>` wins over that;
//! - **whether it shows** ([`crate::HiddenText::marker`]): a hidden mark, or a
//!   hidden level, hides the number; the item counts all the same;
//! - **its place**: `<w:lvlJc>` ([`LvlAlign`]) says which part of the number
//!   stands at the paragraph's first-line position, `<w:suff>`
//!   ([`LvlSuffix`]) what follows it. Both are facts for the layout
//!   (`layout::marker`), as are the level's tab stops
//!   ([`Paragraph::tab_stops_with`]).
//!
//! Measured on Word for the web's page rendering of 2026-12-24 (a green italic
//! mark gives a green italic number whatever the text looks like; a level of
//! bold red 14 pt wins over it).

use std::borrow::Cow;

use serde::{Deserialize, Serialize};
use text_pipeline::SymbolFont;

use crate::numbering::{LvlDef, NumberingDefinitions};
use crate::tab_stops::same_position;
use crate::{FontFamily, Paragraph, SpanStyle, StyleCascade, TabStop};

/// `<w:suff>` (§17.9.28): what stands between the number and the text.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LvlSuffix {
    /// A tab like any other: to the text's indent, or, behind a number that
    /// ends past it, to the next stop.
    #[default]
    Tab,
    /// One space.
    Space,
    /// Nothing.
    Nothing,
}

impl LvlSuffix {
    pub fn from_token(token: &str) -> Self {
        match token.trim() {
            "space" => Self::Space,
            "nothing" => Self::Nothing,
            _ => Self::Tab,
        }
    }

    pub fn token(self) -> &'static str {
        match self {
            Self::Tab => "tab",
            Self::Space => "space",
            Self::Nothing => "nothing",
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// `<w:lvlJc>` (§17.9.7): which part of the number stands where the
/// paragraph's first line starts. Along the reading direction, so `right`
/// is the number's END in a right-to-left list too (measured in Word).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LvlAlign {
    /// The number starts there.
    #[default]
    Start,
    /// Its middle stands there.
    Center,
    /// It ends there.
    End,
}

impl LvlAlign {
    pub fn from_token(token: &str) -> Self {
        match token.trim() {
            "center" => Self::Center,
            "right" | "end" => Self::End,
            _ => Self::Start,
        }
    }

    /// How much of the number stands in front of the place where the first
    /// line starts: none of it, half of it, all of it.
    pub fn share_in_front(self) -> f32 {
        match self {
            Self::Start => 0.0,
            Self::Center => 0.5,
            Self::End => 1.0,
        }
    }

    /// Its `w:val` in the Transitional spelling.
    pub fn token(self) -> &'static str {
        match self {
            Self::Start => "left",
            Self::Center => "center",
            Self::End => "right",
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl NumberingDefinitions {
    /// The level `p` is an item of.
    pub fn level_of(&self, p: &Paragraph) -> Option<&LvlDef> {
        let item = p.list_item?;
        self.level_for(item.num_id, item.ilvl)
    }
}

impl StyleCascade<'_> {
    /// Issue #886 — the look of the number in front of `p`, an item of
    /// `level`, in a paragraph whose run baseline is `base`
    /// ([`StyleCascade::run`]): the paragraph mark's formatting under the
    /// level's own.
    ///
    /// One property of the mark does not reach the number: its underline. A
    /// level that says `<w:u>` itself underlines its numbers. Nor does what the
    /// text hints about its fonts (issue #1235): Word writes a hint of its own
    /// into every level, most often `default`. The strike-through of a ticked
    /// item (issue #1226) is the tick in its box, no line through it. And no symbol
    /// face is left in it: the resolved marker already holds the characters
    /// its codes stand for (`marker_in_font`, issue #730), which a symbol
    /// face does not have.
    pub fn marker_style(
        &self,
        base: &SpanStyle,
        p: &Paragraph,
        level: Option<&LvlDef>,
    ) -> SpanStyle {
        let mut own = p.mark_style.as_deref().cloned().unwrap_or_default();
        own.underline = None;
        let of_the_level = level.and_then(|l| l.marker_style.as_deref());
        if let Some(rpr) = of_the_level {
            own = own.merged_with(rpr.clone());
        }
        let mut look = self.text_style(base, Some(&own));
        if !of_the_level.is_some_and(SpanStyle::hints_east_asia) {
            look = look.without_east_asian_hint();
        }
        look.strike
            .take_if(|_| level.is_some_and(LvlDef::is_check_box));
        let symbol = |face: &mut FontFamily| SymbolFont::of_family(face.id()).is_some();
        look.font_family.take_if(symbol);
        look.font_family_cs.take_if(symbol);
        look.raw_font_family
            .take_if(|face| SymbolFont::of_family(face).is_some());
        look
    }
}

impl Paragraph {
    /// Issue #885 — the tab stops of the paragraph's text: its own (style
    /// cascade and direct formatting) and, behind them, those of the list
    /// level it is in. A stop the paragraph sets or clears at a position
    /// decides there.
    pub fn tab_stops_with(&self, level: Option<&LvlDef>) -> Cow<'_, [TabStop]> {
        let own = &self.props.tab_stops;
        let more: Vec<TabStop> = level
            .into_iter()
            .flat_map(|l| &l.tab_stops)
            .filter(|stop| own.iter().all(|o| !same_position(o, stop)))
            .copied()
            .collect();
        if more.is_empty() {
            Cow::Borrowed(own)
        } else {
            Cow::Owned(own.iter().copied().chain(more).collect())
        }
    }
}

#[cfg(test)]
#[path = "list_look_tests.rs"]
mod tests;
