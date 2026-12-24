//! Issue #935 — what Word's Fill Effects put over the page colour: a gradient,
//! a picture, a texture (`<v:background>` inside `<w:background>`).

use crate::drawing::ShapeFill;
use serde::{Deserialize, Serialize};

/// It covers every page edge to edge, over the page colour and under
/// everything else.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct PageFill {
    /// [`ShapeFill::None`]: the file has a fill that is not drawn (a pattern, a
    /// picture that is missing). A save keeps it like any other.
    pub paint: ShapeFill,
    /// The picture stands side by side in its own size, from the page's upper
    /// left corner on, instead of being stretched over the page.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tiled: bool,
}
