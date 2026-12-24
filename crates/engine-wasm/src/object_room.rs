//! Issues #945 / #1276 - the room an object takes in its line of text.
//!
//! Its box is its extent, on its side where the object lies on its side
//! ([`engine::ImageFraming::line_box`]), and on each edge what its file says it
//! takes past that ([`format_docx::schema::effect_extent`]): a border, a
//! shadow, a turned corner. The lower edge of that room is on the baseline.
//! Word works none of it out: with four zeros in the file a border, or the
//! corners of a turned picture, reach over the neighbours (measured in Word for
//! the web, 2026-12-24). Pictures, shapes and text boxes go by one rule.

use super::shape_layout;
use engine::{ImageFraming, InlineKind, InlineObject};
use layout::{Point, Size};

/// What a line keeps for an object, and where the object stands in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Room {
    pub size: Size,
    /// The lower left corner of the object's unturned frame: to the right of
    /// the pen, and up from the baseline.
    pub foot: Point,
}

/// The room of `obj`, whose unturned frame is `frame`, at `scale` px a point.
pub(crate) fn in_line(obj: &InlineObject, frame: Size, scale: f32) -> Room {
    let past = format_docx::schema::effect_extent::effect_extent(obj);
    let [left, top, right, bottom] = past.map(|emu| engine::emu_to_pt(emu) * scale);
    let (width, height) = turn_of(obj).line_box(frame.width, frame.height);
    Room {
        size: Size {
            width: left + width + right,
            height: top + height + bottom,
        },
        foot: Point {
            x: left + (width - frame.width) / 2.0,
            y: bottom + (height - frame.height) / 2.0,
        },
    }
}

impl Room {
    /// Whether the object fills it: the frame alone, upright.
    pub fn is_the_frame(&self, frame: Size) -> bool {
        self.size == frame && self.foot == Point::default()
    }
}

/// How `obj` is turned on the page. A box with text stands upright there,
/// whatever its file says (issue #166).
fn turn_of(obj: &InlineObject) -> ImageFraming {
    match (&obj.drawing, &obj.kind) {
        (Some(drawing), kind) => shape_layout::shown(drawing, kind).turn(),
        (None, InlineKind::Image { framing, .. }) => Some(*framing),
        _ => None,
    }
    .unwrap_or_default()
}
