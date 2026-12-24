//! Issue #1304 - Shape Fill, Shape Outline, the margins around the text and
//! (#1254) "Resize shape to fit text" of one shape or one text box.
//!
//! What is written, and how it is read back, is `format_docx::shape_look`: the
//! page shows what the file will say. Addressing and undo are the picture
//! commands' (`Engine::resolve_story_image`, `Engine::commit_image_edit`).

use crate::{BridgeBlockPath, Engine, bridge_to_engine_path, picture_commands::no_picture};
use bridge::{
    Color, ErrorKind, Event, ShapeDash, ShapeInsets, ShapeLook, ShapeLookPatch, ShapePaint,
    TextBoxFit, TextBoxHop,
};
use engine::DocumentTree;
use format_docx::shape_look::{self, BoxFit, Ink, LineDash, LookTheme, ShapeLookChange};

fn to_line_dash(dash: ShapeDash) -> LineDash {
    match dash {
        ShapeDash::Solid => LineDash::Solid,
        ShapeDash::RoundDot => LineDash::RoundDot,
        ShapeDash::SquareDot => LineDash::SquareDot,
        ShapeDash::Dash => LineDash::Dash,
        ShapeDash::DashDot => LineDash::DashDot,
        ShapeDash::LongDash => LineDash::LongDash,
        ShapeDash::LongDashDot => LineDash::LongDashDot,
        ShapeDash::LongDashDotDot => LineDash::LongDashDotDot,
    }
}

fn to_shape_dash(dash: LineDash) -> ShapeDash {
    match dash {
        LineDash::Solid => ShapeDash::Solid,
        LineDash::RoundDot => ShapeDash::RoundDot,
        LineDash::SquareDot => ShapeDash::SquareDot,
        LineDash::Dash => ShapeDash::Dash,
        LineDash::DashDot => ShapeDash::DashDot,
        LineDash::LongDash => ShapeDash::LongDash,
        LineDash::LongDashDot => ShapeDash::LongDashDot,
        LineDash::LongDashDotDot => ShapeDash::LongDashDotDot,
    }
}

/// A picked colour in `doc`, whose theme a place of the palette belongs to.
fn to_ink(doc: &DocumentTree, paint: ShapePaint) -> Option<Ink> {
    match paint {
        ShapePaint::None => None,
        ShapePaint::Color { color } => Some(Ink {
            rgb: [color.r, color.g, color.b],
            place: None,
        }),
        ShapePaint::Theme { theme } => Some(Ink::of_palette(
            doc.theme.as_deref(),
            theme.slot as usize,
            theme.shade,
        )),
    }
}

/// How the object `io` is painted, for the tools; `None` for what
/// `Command::SetShapeLook` cannot paint.
pub(crate) fn shown_look(io: &engine::InlineObject) -> Option<ShapeLook> {
    let look = shape_look::look_of(io)?;
    let color = |[r, g, b, a]: [u8; 4]| Color { r, g, b, a };
    Some(ShapeLook {
        can_fill: look.can_fill,
        filled: look.filled,
        fill: look.fill.map(color),
        outlined: look.outlined,
        outline: look.outline.map(color),
        outline_width_emu: look.width_emu,
        outline_dash: look.dash.map(to_shape_dash),
        insets: look
            .insets_emu
            .map(|[left_emu, top_emu, right_emu, bottom_emu]| ShapeInsets {
                left_emu,
                top_emu,
                right_emu,
                bottom_emu,
            }),
        fits_text: look.fits_text,
    })
}

impl Engine {
    /// `Command::SetShapeLook`.
    pub(crate) fn do_set_shape_look(
        &mut self,
        path: BridgeBlockPath,
        at: u32,
        look: ShapeLookPatch,
        story: &[TextBoxHop],
    ) -> Event {
        const NAME: &str = "SetShapeLook";
        let path = bridge_to_engine_path(path);
        let (hops, io) = match self.resolve_story_image(NAME, story, &path, at) {
            Ok((hops, Some(io))) => (hops, io),
            Ok(_) => return no_picture(NAME, "no shape at that address"),
            Err(e) => return *e,
        };
        let doc = self.undo.current();
        let change = ShapeLookChange {
            fill: look.fill.map(|p| to_ink(doc, p)),
            outline: look.outline.map(|p| to_ink(doc, p)),
            width_emu: look.outline_width_emu,
            dash: look.outline_dash.map(to_line_dash),
            insets_emu: look
                .insets
                .map(|i| [i.left_emu, i.top_emu, i.right_emu, i.bottom_emu]),
            fit: look.fit.map(|fit| match fit {
                TextBoxFit::ToText => BoxFit::ToText,
                TextBoxFit::Fixed { height_emu } => BoxFit::Fixed { height_emu },
            }),
        };
        let painted = match shape_look::with_look(&io, &change, &LookTheme::of(doc)) {
            Ok(painted) => painted,
            Err(why) => {
                return Event::error_kind(ErrorKind::UnsupportedHere, format!("{NAME}: {why}"));
            }
        };
        self.commit_image_edit(&hops, |d| {
            let painted = painted?;
            d.try_edit_picture_at(&path, at, |io| {
                *io = painted.clone();
                true
            })
        })
    }
}
