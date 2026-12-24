//! Issue #942 — the outer shadow of a shape: its silhouette, moved, with a soft
//! edge. The edge is a pile of fills, each smaller than the one under it, whose
//! transparencies add up to a blur. So a painter needs nothing but the paths it
//! has already.

use crate::drawing::DrawingItem;
use crate::shape::{HAIRLINE_EMU, faces, frame_transform};
use crate::shape_geometry::{OutlinePath, PathFill, outline};
use crate::vector::{
    LineCap, LineJoin, PathItem, Transform, VectorPaint, VectorPath, VectorStroke,
};
use engine::drawing::{FULL_SCALE, Shape, ShapeFill, ShapeGeometry, ShapeShadow};
use std::sync::Arc;

/// The fills of the widest edge, and the lines and curves of them all together:
/// a long outline has fewer.
const MAX_FILLS: usize = 24;
const MAX_SEGS: usize = 20_000;

/// The blur radius in standard deviations: what lies further out than it does
/// not show. Not measured in Word.
const RADIUS: f64 = 3.0;

/// The shadow of `shape` at `px` layout px to the EMU; `None` without one. A
/// shape that is not filled throws the shadow of its line.
pub fn shadow(shape: &Shape, px: f64) -> Option<DrawingItem> {
    let cast = shape.shadow.as_ref().filter(|s| s.color[3] > 0)?;
    let line = shape.line.as_ref().filter(|l| l.paint != ShapeFill::None);
    let line = line.map_or(0.0, |l| l.width_emu.max(HAIRLINE_EMU) as f64 * px);
    let frame = &shape.frame;
    let side = [frame.width_emu, frame.height_emu].map(|v| v as f64);
    let lines = outline(&shape.geometry, side[0], side[1], px).paths;
    let filled = shape.fill != ShapeFill::None && lines.iter().any(has_inside);
    let scale = cast.scale.map(|v| v as f64 / FULL_SCALE as f64);
    if (!filled && line == 0.0) || scale.iter().any(|s| s.abs() < 1.0e-3) {
        return None;
    }
    let size = side.map(|v| v * px);
    let reach = cast.blur_emu.max(0) as f64 * px;
    let segs: usize = lines.iter().map(|p| p.path.segs().len()).sum();
    let most = (MAX_SEGS / segs.max(1)).clamp(1, MAX_FILLS);
    let count = ((2.0 * reach).ceil() as usize).clamp(1, most);
    let step = 2.0 * reach / count as f64;
    /* What the light has to come round: the shorter side, or the line. */
    let across = match filled {
        true => size[0].min(size[1]) + line,
        false => line,
    };
    let place = placed(shape, cast, scale, px);
    let [r, g, b, alpha] = cast.color;
    let mut light = 1.0;
    let mut fills = Vec::new();
    for i in 0..count {
        /* How far outside the edge this one reaches. */
        let out = reach - (i as f64 + 0.5) * step;
        let deep = step / 2.0 - out;
        let covered = (part(deep, reach) - part(deep - across, reach)).clamp(0.0, 1.0);
        let left = 1.0 - covered * f64::from(alpha) / 255.0;
        let own = ((1.0 - left / light) * 255.0).round().clamp(0.0, 255.0) as u8;
        if own == 0 {
            continue;
        }
        /* A blurred corner is round, the rounder the further out. */
        let soft = (1.9 / RADIUS * reach + 0.6 * out).max(0.0) / scale[0].abs();
        let grow = scale.map(|s| out / s.abs() + line / 2.0);
        let item = match filled {
            true => silhouette(shape, size, grow, soft, px),
            false => around_line(&lines, line + 2.0 * out),
        };
        let Some(mut item) = item else { break };
        let paint = VectorPaint::Solid([r, g, b, own]);
        match &mut item.stroke {
            Some(stroke) => stroke.paint = paint,
            None => item.fill = Some(paint),
        }
        item.transform = item.transform.then(place);
        light *= 1.0 - f64::from(own) / 255.0;
        fills.push(Arc::new(item));
        if light <= 0.0 {
            break;
        }
    }
    (!fills.is_empty()).then_some(DrawingItem::Shadow(fills))
}

/// How much of a Gaussian of the blur radius `reach` lies before `at`: the
/// logistic approximation of Bowling and others (2009).
fn part(at: f64, reach: f64) -> f64 {
    if reach <= 0.0 {
        return if at >= 0.0 { 1.0 } else { 0.0 };
    }
    let z = at * RADIUS / reach;
    1.0 / (1.0 + (-0.07056 * z.powi(3) - 1.5976 * z).exp())
}

/// The whole of the shape, `grow` larger on each side; the corners of a
/// rectangle as round as `soft` at least.
fn silhouette(
    shape: &Shape,
    size: [f64; 2],
    grow: [f64; 2],
    soft: f64,
    px: f64,
) -> Option<PathItem> {
    let [w, h] = [size[0] + 2.0 * grow[0], size[1] + 2.0 * grow[1]];
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let round = corner(&shape.geometry, size).map(|own| {
        let own = if own > 0.0 { own + grow[0] } else { 0.0 };
        let share = own.max(soft) / w.min(h) * FULL_SCALE as f64;
        ShapeGeometry::Preset {
            name: "roundRect".into(),
            adjust: vec![("adj".into(), share.clamp(0.0, 50_000.0) as i64)],
        }
    });
    let geometry = round.as_ref().unwrap_or(&shape.geometry);
    let (path, count) = faces(&outline(geometry, w / px, h / px, px).paths);
    (!path.is_empty()).then(|| PathItem {
        path,
        fill: None,
        even_odd: count == 1,
        stroke: None,
        transform: Transform::translate(-grow[0] as f32, -grow[1] as f32),
    })
}

/// The radius of the corners of a rectangle; `None` for any other shape.
fn corner(geometry: &ShapeGeometry, [w, h]: [f64; 2]) -> Option<f64> {
    let ShapeGeometry::Preset { name, adjust } = geometry else {
        return None;
    };
    match name.as_str() {
        "rect" => Some(0.0),
        "roundRect" => {
            let own = adjust.iter().find(|(name, _)| name == "adj");
            let share = own.map_or(16_667, |(_, v)| *v).clamp(0, 50_000);
            Some(w.min(h) * share as f64 / FULL_SCALE as f64)
        }
        _ => None,
    }
}

/// One line from here to there has no inside, whatever its style fills shapes
/// with.
fn has_inside(outline: &OutlinePath) -> bool {
    outline.fill != PathFill::None && outline.path.segs().len() > 2
}

/// The lines of an outline, `width` wide.
fn around_line(outline: &[OutlinePath], width: f64) -> Option<PathItem> {
    if width <= 0.0 {
        return None;
    }
    let mut path = VectorPath::new();
    for line in outline.iter().filter(|p| p.stroke) {
        path.append(&line.path);
    }
    let mut pen = VectorStroke::solid([0; 4], width as f32);
    (pen.cap, pen.join) = (LineCap::Round, LineJoin::Round);
    (!path.is_empty()).then(|| PathItem::stroked(path, pen))
}

/// From the shape's own box to where its shadow lies.
fn placed(shape: &Shape, cast: &ShapeShadow, [sx, sy]: [f64; 2], px: f64) -> Transform {
    let frame = &shape.frame;
    let angle = |v: i64| (v as f64 / 60_000.0).to_radians();
    let from = |side: i64, at: i64| (side as f64 * px * at as f64 / FULL_SCALE as f64) as f32;
    let (x, y) = (
        from(frame.width_emu, cast.align[0]),
        from(frame.height_emu, cast.align[1]),
    );
    let [kx, ky] = cast.skew.map(|v| angle(v).tan());
    let (sin, cos) = angle(cast.direction).sin_cos();
    let away = cast.distance_emu as f64 * px;
    let moved = Transform::translate((away * cos) as f32, (away * sin) as f32);
    let own = Transform::translate(-x, -y)
        .then(Transform([sx, ky, kx, sy, 0.0, 0.0].map(|v| v as f32)))
        .then(Transform::translate(x, y));
    let turned = frame_transform(frame, px);
    if cast.turns {
        own.then(moved).then(turned)
    } else {
        own.then(turned).then(moved)
    }
}

#[cfg(test)]
#[path = "shape_shadow_tests.rs"]
mod tests;
