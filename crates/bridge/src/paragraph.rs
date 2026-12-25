//! The paragraph dialog (issue #1214): what the selected paragraphs show, and
//! a change to them.

use serde::{Deserialize, Serialize};
use tsify_next::Tsify;

use crate::{Alignment, Direction};

/// How far the lines of a paragraph stand apart.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "rule", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LineDistance {
    /// So many single lines; 1.0 is single spacing.
    Multiple { lines: f32 },
    /// At least this, more where something in the line is taller.
    AtLeast { pt: f32 },
    /// Exactly this: what is taller is cut off.
    Exactly { pt: f32 },
}

/// The settings of paragraphs. In a report a field that is absent is one in
/// which the paragraphs differ, in a [`ParagraphPropertiesPatch`] one that
/// stays as it is.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct ParagraphValues {
    /// The side of the page (`Left` / `Right` / `Center`, or one of the
    /// justified ones) in a report; a patch may also say `Start` / `End`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub align: Option<Alignment>,
    /// A patch that turns a paragraph around and names no `align` keeps its
    /// alignment to the start or the end of the text: it changes sides.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub direction: Option<Direction>,
    /// The level in the outline, 1 to 9; 0 = body text.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub outline_level: Option<u8>,
    /// The indent on the side the text starts on ("Before text").
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub start_pt: Option<f32>,
    /// ... and on the other one ("After text").
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub end_pt: Option<f32>,
    /// The same two by the sides of the page (issue #1200). Where a patch
    /// names both, the side of the page counts.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub left_pt: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub right_pt: Option<f32>,
    /// The first line, seen from the others: further in, or (below 0) out,
    /// a hanging indent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub first_line_pt: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub before_pt: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub after_pt: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub line: Option<LineDistance>,
    /// "Don't add space between paragraphs of the same style".
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub contextual_spacing: Option<bool>,
    /// "Widow/Orphan control".
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub widow_control: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub keep_next: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub keep_lines: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub page_break_before: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub suppress_line_numbers: Option<bool>,
    /// "Don't hyphenate".
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub suppress_hyphens: Option<bool>,
}

/// One setting of [`ParagraphValues`].
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum ParagraphSetting {
    Align,
    Direction,
    OutlineLevel,
    StartIndent,
    EndIndent,
    FirstLine,
    SpaceBefore,
    SpaceAfter,
    LineDistance,
    ContextualSpacing,
    WidowControl,
    KeepNext,
    KeepLines,
    PageBreakBefore,
    SuppressLineNumbers,
    SuppressHyphens,
}

/// What [`crate::Command::SetParagraphProperties`] changes.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct ParagraphPropertiesPatch {
    /// The settings that get a value.
    pub set: ParagraphValues,
    /// The settings a paragraph gives up its own value of: its style's (a
    /// list item's indents: its list's) counts again. `set` wins.
    pub from_style: Vec<ParagraphSetting>,
}
