//! Issue #869 — a picture cut to an outline, on Canvas2D. The clip of a
//! worker's canvas has no smooth edge (Chrome): the picture is put together on
//! a canvas of its own, where the fill of the outline has one, and laid on the
//! page.

use crate::canvas2d_path::{fill_as, trace, transform};
use crate::scene::DisplayCmd;
use kurbo::{Affine, BezPath, Rect};
use peniko::Fill;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::OffscreenCanvas;

type Ctx = web_sys::OffscreenCanvasRenderingContext2d;

/// The one picture painted inside a clip whose push `cmds` follow, the
/// transform it is under there, and the commands up to the pop. `None` when
/// there is something else inside.
pub(crate) fn lone_picture(cmds: &[DisplayCmd]) -> Option<(&DisplayCmd, Affine, usize)> {
    use DisplayCmd::{DrawImage, PopClip, PopTransform, PushTransform};
    match cmds {
        [picture @ DrawImage { .. }, PopClip, ..] => Some((picture, Affine::IDENTITY, 1)),
        [
            PushTransform(own),
            picture @ DrawImage { .. },
            PopTransform,
            PopClip,
            ..,
        ] => Some((picture, *own, 3)),
        _ => None,
    }
}

/// What `draw` paints under the second of `spaces`, inside `outline` under the
/// first, on the px `area` of the page.
pub(crate) fn draw_cut(
    ctx: &Ctx,
    (outline, rule): (&BezPath, Fill),
    spaces: [Affine; 2],
    area: Rect,
    draw: impl FnOnce(&Ctx) -> Result<(), JsValue>,
) -> Result<(), JsValue> {
    let area = area.expand();
    if area.width() < 1.0 || area.height() < 1.0 {
        return Ok(());
    }
    let canvas = OffscreenCanvas::new(area.width() as u32, area.height() as u32)?;
    let Some(own) = canvas.get_context("2d")? else {
        return Ok(());
    };
    let own = own.dyn_into::<Ctx>()?;
    let [cut, picture] = spaces.map(|space| Affine::translate(-area.origin().to_vec2()) * space);
    own.save();
    transform(&own, cut)?;
    trace(&own, outline);
    own.set_fill_style_str("#000000");
    fill_as(&own, rule);
    own.restore();
    /* The picture takes the place of the fill, as much of it as there is. */
    own.set_global_composite_operation("source-in")?;
    js_sys::Reflect::set(&own, &"imageSmoothingQuality".into(), &"high".into())?;
    transform(&own, picture)?;
    draw(&own)?;
    ctx.save();
    ctx.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)?;
    ctx.draw_image_with_offscreen_canvas(&canvas, area.x0, area.y0)?;
    ctx.restore();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Point;
    use layout::{PathItem, VectorPath};

    fn picture() -> DisplayCmd {
        DisplayCmd::DrawImage {
            rect: Rect::new(0.0, 0.0, 10.0, 10.0),
            media_key: "a".into(),
            crop: Default::default(),
            washout: false,
        }
    }

    #[test]
    fn only_a_picture_alone_inside_is_put_together_beside_the_page() {
        let turn = Affine::rotate(1.0);
        let more = DisplayCmd::DrawPath {
            item: PathItem::filled(VectorPath::new(), [0; 4]).into(),
            at: Point::ORIGIN,
        };
        let found = |cmds: &[DisplayCmd]| lone_picture(cmds).map(|(_, own, length)| (own, length));
        let upright = [picture(), DisplayCmd::PopClip, more.clone()];
        assert_eq!(found(&upright), Some((Affine::IDENTITY, 1)));
        let turned = [
            DisplayCmd::PushTransform(turn),
            picture(),
            DisplayCmd::PopTransform,
            DisplayCmd::PopClip,
        ];
        assert_eq!(found(&turned), Some((turn, 3)));
        assert_eq!(found(&[picture(), more.clone(), DisplayCmd::PopClip]), None);
        assert_eq!(found(&[more, DisplayCmd::PopClip]), None);
        assert_eq!(found(&[picture()]), None);
    }
}
