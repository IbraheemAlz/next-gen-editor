//! Issue #856 — vector paths on Canvas2D. What stands on them is noticed by
//! [`crate::canvas2d_text::Painted`].

use crate::path;
use kurbo::{Affine, Cap, Join, PathEl, Point};
use layout::PathItem;
use peniko::color::Srgb;
use peniko::{Brush, Fill, Gradient, GradientKind};
use wasm_bindgen::JsValue;
use web_sys::{CanvasGradient, CanvasWindingRule};

type Ctx = web_sys::OffscreenCanvasRenderingContext2d;

/// A straight-alpha colour as CSS writes it.
fn css([r, g, b, a]: [u8; 4]) -> String {
    if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("rgba({r},{g},{b},{:.4})", f32::from(a) / 255.0)
    }
}

/// Append `shape` to the canvas's current path.
pub(crate) fn trace(ctx: &Ctx, shape: &kurbo::BezPath) {
    ctx.begin_path();
    for el in shape.elements() {
        match *el {
            PathEl::MoveTo(p) => ctx.move_to(p.x, p.y),
            PathEl::LineTo(p) => ctx.line_to(p.x, p.y),
            PathEl::QuadTo(a, b) => ctx.quadratic_curve_to(a.x, a.y, b.x, b.y),
            PathEl::CurveTo(a, b, c) => ctx.bezier_curve_to(a.x, a.y, b.x, b.y, c.x, c.y),
            PathEl::ClosePath => ctx.close_path(),
        }
    }
}

pub(crate) fn transform(ctx: &Ctx, t: Affine) -> Result<(), JsValue> {
    let [a, b, c, d, e, f] = t.as_coeffs();
    ctx.transform(a, b, c, d, e, f)
}

/// Fill the current path.
pub(crate) fn fill_as(ctx: &Ctx, rule: Fill) {
    match rule {
        Fill::NonZero => ctx.fill(),
        Fill::EvenOdd => ctx.fill_with_canvas_winding_rule(CanvasWindingRule::Evenodd),
    }
}

/// A brush as the canvas takes it: a CSS colour or a gradient object.
enum Style {
    Css(String),
    Gradient(CanvasGradient),
}

fn style(ctx: &Ctx, brush: &Brush) -> Result<Style, JsValue> {
    match brush {
        Brush::Solid(c) => Ok(Style::Css(css(c.to_rgba8().to_u8_array()))),
        Brush::Gradient(g) => Ok(Style::Gradient(gradient(ctx, g)?)),
        Brush::Image(_) => Ok(Style::Css("transparent".to_string())),
    }
}

fn gradient(ctx: &Ctx, g: &Gradient) -> Result<CanvasGradient, JsValue> {
    let out = match &g.kind {
        GradientKind::Linear(l) => {
            ctx.create_linear_gradient(l.start.x, l.start.y, l.end.x, l.end.y)
        }
        GradientKind::Radial(r) => ctx.create_radial_gradient(
            r.start_center.x,
            r.start_center.y,
            f64::from(r.start_radius),
            r.end_center.x,
            r.end_center.y,
            f64::from(r.end_radius),
        )?,
        GradientKind::Sweep(s) => {
            ctx.create_linear_gradient(s.center.x, s.center.y, s.center.x, s.center.y)
        }
    };
    for stop in g.stops.iter() {
        let c = stop.color.to_alpha_color::<Srgb>().to_rgba8();
        out.add_color_stop(stop.offset, &css(c.to_u8_array()))?;
    }
    Ok(out)
}

/// Fill, then stroke, one path item. The canvas state is left as it was.
pub(crate) fn draw_path(ctx: &Ctx, item: &PathItem, at: Point) -> Result<(), JsValue> {
    ctx.save();
    let drawn = draw_path_inner(ctx, item, at);
    ctx.restore();
    drawn
}

fn draw_path_inner(ctx: &Ctx, item: &PathItem, at: Point) -> Result<(), JsValue> {
    transform(ctx, path::placed(item, at))?;
    trace(ctx, &path::bez_path(&item.path));
    if let Some(fill) = item.visible_fill() {
        let (brush, map) = path::brush(fill);
        match style(ctx, &brush)? {
            Style::Css(c) => ctx.set_fill_style_str(&c),
            Style::Gradient(g) => ctx.set_fill_style_canvas_gradient(&g),
        }
        /* The path is fixed once traced; the gradient follows the transform
        in force when it fills. */
        if let Some(map) = map {
            ctx.save();
            transform(ctx, map)?;
        }
        fill_as(ctx, path::fill_rule(item));
        if map.is_some() {
            ctx.restore();
        }
    }
    if let Some(s) = item.visible_stroke() {
        /* A stretched gradient (`map`) would stretch the pen with it: a line
        takes the circle's. */
        let (brush, _) = path::brush(&s.paint);
        match style(ctx, &brush)? {
            Style::Css(c) => ctx.set_stroke_style_str(&c),
            Style::Gradient(g) => ctx.set_stroke_style_canvas_gradient(&g),
        }
        let pen = path::stroke_style(item, s);
        ctx.set_line_width(pen.width);
        ctx.set_line_cap(match pen.start_cap {
            Cap::Butt => "butt",
            Cap::Round => "round",
            Cap::Square => "square",
        });
        ctx.set_line_join(match pen.join {
            Join::Miter => "miter",
            Join::Round => "round",
            Join::Bevel => "bevel",
        });
        ctx.set_miter_limit(pen.miter_limit);
        let dash = js_sys::Array::new();
        for d in &pen.dash_pattern {
            dash.push(&JsValue::from_f64(*d));
        }
        ctx.set_line_dash(&dash)?;
        ctx.stroke();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_keep_their_alpha() {
        assert_eq!(css([0x44, 0x72, 0xC4, 255]), "#4472c4");
        assert_eq!(css([1, 2, 3, 51]), "rgba(1,2,3,0.2000)");
    }
}
