//! Issue #1304 - how a shape or a text box is painted ([`ShapeLook`], read
//! back on [`crate::ImageRect`]) and what `Command::SetShapeLook` changes of it
//! ([`ShapeLookPatch`]). Issue #1305 - the shapes `Command::InsertShape` puts
//! in ([`ShapePreset`]).

use serde::{Deserialize, Serialize};
use tsify_next::Tsify;

use crate::{Color, ThemeColor};

/// The shapes of the Insert > Shapes menu.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(rename_all = "snake_case")]
pub enum ShapePreset {
    /// From the top left corner of its frame to the bottom right one.
    Line,
    /// A line with a head at its end.
    Arrow,
    Rectangle,
    RoundedRectangle,
    Ellipse,
    SpeechBubble,
}

/// What an area or a line is painted with.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ShapePaint {
    /// Not painted: Word's "No Fill" and "No Outline".
    None,
    /// This colour whatever the document's theme is (`a` is not read).
    Color { color: Color },
    /// A colour of the document's theme, saved as one: it changes with it.
    Theme { theme: ThemeColor },
}

/// The dashes of an outline, in the words of Word's menu.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(rename_all = "snake_case")]
pub enum ShapeDash {
    Solid,
    RoundDot,
    SquareDot,
    Dash,
    DashDot,
    LongDash,
    LongDashDot,
    LongDashDotDot,
}

/// The space between the edge of a shape and its text (`<wps:bodyPr lIns
/// tIns rIns bIns>`), in EMU.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct ShapeInsets {
    pub left_emu: i64,
    pub top_emu: i64,
    pub right_emu: i64,
    pub bottom_emu: i64,
}

/// Issue #1254 - Word's "Resize shape to fit text".
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TextBoxFit {
    /// As high as its text is, now and after every edit.
    ToText,
    /// Of one height; the caller passes the one it is seen with, so that
    /// nothing moves.
    Fixed { height_emu: i64 },
}

/// What `Command::SetShapeLook` changes; what is absent stays as it is.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct ShapeLookPatch {
    #[tsify(optional)]
    pub fill: Option<ShapePaint>,
    #[tsify(optional)]
    pub outline: Option<ShapePaint>,
    /// The weight of the outline.
    #[tsify(optional)]
    pub outline_width_emu: Option<i64>,
    #[tsify(optional)]
    pub outline_dash: Option<ShapeDash>,
    #[tsify(optional)]
    pub insets: Option<ShapeInsets>,
    #[tsify(optional)]
    pub fit: Option<TextBoxFit>,
}

/// How a shape or a text box is painted now.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct ShapeLook {
    /// It has an area to fill: a line has none.
    pub can_fill: bool,
    /// Something is painted in it, a gradient or a picture included.
    pub filled: bool,
    /// The ONE colour it is filled with; absent for none and for several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub fill: Option<Color>,
    pub outlined: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub outline: Option<Color>,
    /// The weight of its outline, or the one an outline would get.
    pub outline_width_emu: i64,
    /// Absent for dashes Word's menu has no name for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub outline_dash: Option<ShapeDash>,
    /// Absent for a shape that holds no text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub insets: Option<ShapeInsets>,
    /// Whether it is as high as its text; absent where that is no choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub fits_text: Option<bool>,
}
