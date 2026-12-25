//! Canvas2D backend — interprets a [`DisplayList`] onto an `OffscreenCanvas`.
//!
//! Text goes through `canvas2d_text` (one image per run), paths through
//! `canvas2d_path`, colour emoji through `color_canvas`. [`paint_glyphs`] is
//! for the Phase 1 harness commands (`RasterizeGlyph` / `ShapeAndRasterize`),
//! which draw without a display list.

use crate::atlas::GlyphAtlas;
use crate::canvas2d_cut::{draw_cut, lone_picture};
use crate::canvas2d_path::{draw_path, trace};
use crate::canvas2d_text::{Painted, Stamp, merge_run};
use crate::scene::{DisplayCmd, DisplayList, GlyphRun, Paint, RunGlyph};
use kurbo::{Affine, Rect};
use std::sync::Arc;
use text_pipeline::LoadedFont;
use wasm_bindgen::JsValue;

/// A run that spreads over more pixels than this (64 MB of image: letters as
/// tall as the page, a hostile stack of marks) is filled from its outlines.
const MAX_RUN_PX: f64 = 16_777_216.0;

/// Paint black glyphs on bare paper.
pub fn paint_glyphs(
    ctx: &web_sys::OffscreenCanvasRenderingContext2d,
    font: &LoadedFont,
    px_size: f32,
    glyphs: Vec<RunGlyph>,
    atlas: &mut GlyphAtlas,
) -> Result<(), JsValue> {
    let canvas = ctx.canvas();
    let page = Rect::new(
        0.0,
        0.0,
        f64::from(canvas.width()),
        f64::from(canvas.height()),
    );
    let run = GlyphRun {
        font: font.id().to_string(),
        px_size,
        paint: Paint::solid(peniko::Color::BLACK),
        glyphs,
        faux_bold: false,
        faux_italic: false,
        x_scale: 1.0,
        overlaps: false,
        contour: None,
    };
    match merge_run(&run, [0; 3], font, atlas, page) {
        Ok(Some(img)) => Stamp::default().put(ctx, img, &mut Painted::default()),
        Ok(None) => Ok(()),
        Err(_) => {
            fill_run(ctx, &run, font, atlas);
            Ok(())
        }
    }
}

/// Interpret a [`DisplayList`] onto a Canvas2D context, clipped to the dirty
/// `clip` region (D3.8). `resolve_font` maps a `FontId` to its `LoadedFont`.
///
/// Fills and strokes are bounded by the canvas clip path. Text is written with
/// `put_image_data`, which the Canvas2D spec exempts from the clip — so a run
/// whose bounding box misses `clip` is culled in the loop, and the image of
/// any other is cut to it.
pub fn render_canvas2d(
    ctx: &web_sys::OffscreenCanvasRenderingContext2d,
    list: &DisplayList,
    atlas: &mut GlyphAtlas,
    resolve_font: impl Fn(&str) -> Option<Arc<LoadedFont>>,
    resolve_image: impl Fn(&str, bool) -> Option<web_sys::ImageBitmap>,
    clip: Rect,
) -> Result<(), JsValue> {
    /* Phase 6c multi-canvas — each canvas is exactly one page card.
    The CSS `.editor-page` element draws the white background + drop
    shadow; the canvas just paints page content over a transparent
    surface. Clearing to a colour here would mask the CSS bg's
    rounded corners / shadow ring; clearing to transparent keeps
    them visible. */
    let canvas = ctx.canvas();
    ctx.clear_rect(
        0.0,
        0.0,
        f64::from(canvas.width()),
        f64::from(canvas.height()),
    );

    ctx.save();
    ctx.begin_path();
    ctx.rect(clip.x0, clip.y0, clip.width(), clip.height());
    ctx.clip();
    /* Issue #1179 — without it a browser reads four pixels of a picture for
    each it paints, whatever lies between them: small letters in a screenshot
    come out in pieces. */
    js_sys::Reflect::set(ctx, &"imageSmoothingQuality".into(), &"high".into())?;

    /* Issue #169 — the active `PushClip` rects, intersected, so the images
    of text (which ignore the canvas clip) can be cut to them. A clip
    pushed under a transform needs no such help: text there is filled from
    its outlines, which the canvas clips itself. So is text inside an outline
    (issue #869, `true`). */
    let mut push_clips: Vec<(Rect, bool)> = Vec::new();
    /* The active transforms, each folded with the ones around it. */
    let mut transforms: Vec<Affine> = Vec::new();
    let mut painted = Painted::default();
    let mut stamp = Stamp::default();
    /* The commands that are painted already. */
    let mut done = 0;

    for (i, cmd) in list.cmds.iter().enumerate() {
        if i < done {
            continue;
        }
        match cmd {
            DisplayCmd::FillRect { rect, paint } => {
                ctx.set_fill_style_str(&css_color(paint));
                ctx.fill_rect(rect.x0, rect.y0, rect.width(), rect.height());
                match transforms.last() {
                    Some(t) => painted.add(t.transform_rect_bbox(*rect), None),
                    /* What a clip leaves of it: nothing else has its colour. */
                    None => {
                        let (shown, cut) = within(&push_clips, *rect);
                        painted.add(shown, (!cut).then(|| paint_rgb(paint)));
                    }
                }
            }
            DisplayCmd::StrokeRect { rect, paint, width } => {
                ctx.set_stroke_style_str(&css_color(paint));
                ctx.set_line_width(*width);
                ctx.stroke_rect(rect.x0, rect.y0, rect.width(), rect.height());
                let outer = rect.inflate(width / 2.0, width / 2.0);
                painted.add(on_canvas(&transforms, outer), None);
            }
            DisplayCmd::DrawGlyphRun(run) => {
                let Some(bbox) = run_bbox(run).map(|b| on_canvas(&transforms, b)) else {
                    continue;
                };
                /* `put_image_data` ignores the clip — cull off-region runs. */
                let hit = clip.intersect(bbox);
                if hit.width() <= 0.0 || hit.height() <= 0.0 {
                    continue;
                }
                let Some(font) = resolve_font(&run.font) else {
                    continue;
                };
                if font.is_color() {
                    crate::color_canvas::paint_run(ctx, &font, run)?;
                    painted.add(bbox, None);
                    continue;
                }
                /* Issue #436 — past the mask rasterizer's cap the glyph is
                filled from its outline instead of being skipped. So is one
                a mask cannot show: a horizontally scaled one (#855: a mask
                has the glyph's own width), turned / scaled text (#856). And
                the parts of a formula (#858), which stand inside each other
                at every size. */
                if run.overlaps
                    || run.contour.is_some()
                    || crate::outline::use_outline(run.px_size)
                    || run.x_scale != 1.0
                    || !transforms.is_empty()
                    || push_clips.last().is_some_and(|c| c.1)
                    || hit.area() > MAX_RUN_PX
                {
                    fill_run(ctx, run, &font, atlas);
                    painted.add(bbox, None);
                    continue;
                }
                let (shown, _) = within(&push_clips, clip);
                match merge_run(run, paint_rgb(&run.paint), &font, atlas, shown) {
                    Ok(Some(img)) => stamp.put(ctx, img, &mut painted)?,
                    Ok(None) => {}
                    /* Issue #1394 — a letter larger than its size says. */
                    Err(_) => {
                        fill_run(ctx, run, &font, atlas);
                        painted.add(bbox, None);
                    }
                }
            }
            DisplayCmd::DrawPageCard { rect, color } => {
                /* Phase 6c multi-canvas — the page card's white fill +
                drop shadow are now drawn by the wrapping
                `.editor-page` CSS element (each page is its own DOM
                node). The canvas paints content over a transparent
                surface; we still emit a white fill here as a safety
                net in case the CSS bg ever fails to apply. No
                shadow — Canvas2D's `shadow*` would blur outside the
                canvas bounds (which are sized exactly to the page)
                and clip invisibly. */
                let paper = Paint::solid(*color);
                ctx.set_fill_style_str(&css_color(&paper));
                ctx.fill_rect(rect.x0, rect.y0, rect.width(), rect.height());
                /* Issue #860 — bare paper is the element's white, which shows
                through the clear parts of a run's image. Coloured paper is a
                ground like any other. */
                if paint_rgb(&paper) != [0xff; 3] {
                    painted.add(*rect, Some(paint_rgb(&paper)));
                }
            }
            DisplayCmd::DrawImage {
                rect,
                media_key,
                crop,
                washout,
            } => {
                /* Phase 7 — inline image. If the worker has already
                decoded the bytes into an `ImageBitmap`, draw it at
                `rect` (Canvas2D's `drawImage` respects clip + transform).
                Cache miss falls back to a gray placeholder rectangle so
                the layout still shows the image's footprint. */
                match resolve_image(media_key, *washout) {
                    Some(bitmap) => draw_image(ctx, &bitmap, rect, crop)?,
                    None => {
                        ctx.set_fill_style_str("#dddddd");
                        ctx.fill_rect(rect.x0, rect.y0, rect.width(), rect.height());
                        ctx.set_stroke_style_str("#999999");
                        ctx.set_line_width(1.0);
                        ctx.stroke_rect(rect.x0, rect.y0, rect.width(), rect.height());
                    }
                }
                painted.add(on_canvas(&transforms, *rect), None);
            }
            DisplayCmd::DrawPath { item, at } => {
                let Some(rect) = crate::path::painted_rect(item, *at) else {
                    continue;
                };
                let rect = on_canvas(&transforms, rect);
                if !clip.overlaps(rect) {
                    continue;
                }
                draw_path(ctx, item, *at)?;
                painted.add(rect, None);
            }
            DisplayCmd::PushClip { rect } => {
                ctx.save();
                ctx.begin_path();
                ctx.rect(rect.x0, rect.y0, rect.width(), rect.height());
                ctx.clip();
                push_clips.push(within(&push_clips, *rect));
            }
            DisplayCmd::PushClipPath { item, at } => {
                let (outline, bounds) = crate::path::clip_outline(item, *at);
                let rule = crate::path::fill_rule(item);
                ctx.save();
                push_clips.push((within(&push_clips, bounds).0, true));
                if let Some((picture, own, length)) = lone_picture(&list.cmds[i + 1..])
                    && let DisplayCmd::DrawImage {
                        rect,
                        media_key,
                        crop,
                        washout,
                    } = picture
                    && let Some(bitmap) = resolve_image(media_key, *washout)
                {
                    let space = transforms.last().map_or(Affine::IDENTITY, |t| *t);
                    let area = on_canvas(&transforms, bounds);
                    let page = Rect::new(0.0, 0.0, canvas.width().into(), canvas.height().into());
                    draw_cut(
                        ctx,
                        (&outline, rule),
                        [space, space * own],
                        area.intersect(clip).intersect(page),
                        |ctx| draw_image(ctx, &bitmap, rect, crop),
                    )?;
                    painted.add(area, None);
                    done = i + 1 + length;
                    continue;
                }
                trace(ctx, &outline);
                match rule {
                    peniko::Fill::NonZero => ctx.clip(),
                    peniko::Fill::EvenOdd => {
                        ctx.clip_with_canvas_winding_rule(web_sys::CanvasWindingRule::Evenodd);
                    }
                }
            }
            DisplayCmd::PopClip => {
                push_clips.pop();
                ctx.restore();
            }
            DisplayCmd::PushTransform(affine) => {
                ctx.save();
                transforms.push(transforms.last().map_or(*affine, |t| *t * *affine));
                let [a, b, c, d, e, f] = affine.as_coeffs();
                ctx.transform(a, b, c, d, e, f)?;
            }
            DisplayCmd::PopTransform => {
                transforms.pop();
                ctx.restore();
            }
        }
    }

    ctx.restore();
    Ok(())
}

/// The letters of `run`, each filled from its outline.
fn fill_run(
    ctx: &web_sys::OffscreenCanvasRenderingContext2d,
    run: &GlyphRun,
    font: &LoadedFont,
    atlas: &mut GlyphAtlas,
) {
    let color = css_color(&run.paint);
    let bold = run
        .faux_bold
        .then(|| crate::outline::faux_bold_stroke(run.px_size));
    for g in &run.glyphs {
        match crate::outline::glyph_path(
            font,
            g.glyph_id,
            run.px_size,
            (g.x, g.y),
            run.faux_italic,
            run.x_scale,
        ) {
            Ok(path) => match run.contour {
                Some(width) => draw_contour(ctx, &path, &color, width),
                None => fill_outline(ctx, &path, &color, bold),
            },
            Err(_) => atlas.note_refused(),
        }
    }
}

/// What the innermost of `clips` leaves of `r`, and whether an outline cuts it.
fn within(clips: &[(Rect, bool)], r: Rect) -> (Rect, bool) {
    clips
        .last()
        .map_or((r, false), |(rect, cut)| (rect.intersect(r), *cut))
}

/// The canvas px `r` covers under the innermost of `transforms`.
fn on_canvas(transforms: &[Affine], r: Rect) -> Rect {
    transforms.last().map_or(r, |t| t.transform_rect_bbox(r))
}

/// `bitmap` in the frame `rect`. Issue #191 — of a cropped picture the window
/// the crop leaves, stretched over the frame: an edge that pads covers no
/// picture, and a crop that leaves nothing paints nothing.
fn draw_image(
    ctx: &web_sys::OffscreenCanvasRenderingContext2d,
    bitmap: &web_sys::ImageBitmap,
    rect: &Rect,
    crop: &engine::ImageCrop,
) -> Result<(), JsValue> {
    if crop.is_none() {
        return ctx.draw_image_with_image_bitmap_and_dw_and_dh(
            bitmap,
            rect.x0,
            rect.y0,
            rect.width(),
            rect.height(),
        );
    }
    let Some(w) = crop.window() else {
        return Ok(());
    };
    let (bw, bh) = (f64::from(bitmap.width()), f64::from(bitmap.height()));
    let [sx0, sy0, sx1, sy1] = w.source;
    let [dx0, dy0, dx1, dy1] = w.dest;
    ctx.draw_image_with_image_bitmap_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
        bitmap,
        sx0 * bw,
        sy0 * bh,
        (sx1 - sx0) * bw,
        (sy1 - sy0) * bh,
        rect.x0 + dx0 * rect.width(),
        rect.y0 + dy0 * rect.height(),
        (dx1 - dx0) * rect.width(),
        (dy1 - dy0) * rect.height(),
    )
}

/// Fill a glyph outline on the canvas (issue #436). Fills respect the canvas
/// clip (unlike `put_image_data`), so no manual crop is needed. Faux bold
/// strokes the outline `radius` wide after shifting half a radius down and
/// right, matching the mask path's down-right dilation.
fn fill_outline(
    ctx: &web_sys::OffscreenCanvasRenderingContext2d,
    path: &kurbo::BezPath,
    color: &str,
    bold_radius: Option<f64>,
) {
    ctx.save();
    if let Some(r) = bold_radius {
        let _ = ctx.translate(r / 2.0, r / 2.0);
    }
    trace(ctx, path);
    ctx.set_fill_style_str(color);
    ctx.fill();
    if let Some(r) = bold_radius {
        ctx.set_stroke_style_str(color);
        ctx.set_line_width(r);
        ctx.set_line_join("round");
        ctx.stroke();
    }
    ctx.restore();
}

/// Issue #1208 — draw the line around a glyph and leave its inside free.
fn draw_contour(
    ctx: &web_sys::OffscreenCanvasRenderingContext2d,
    path: &kurbo::BezPath,
    color: &str,
    width: f64,
) {
    ctx.save();
    trace(ctx, path);
    ctx.set_stroke_style_str(color);
    ctx.set_line_width(width);
    ctx.set_line_join("round");
    ctx.stroke();
    ctx.restore();
}

/// Conservative bounding box of a glyph run — the pen extents padded by the
/// run's pixel size to cover ascenders, descenders, and side bearings. `None`
/// for an empty run.
fn run_bbox(run: &GlyphRun) -> Option<Rect> {
    if run.glyphs.is_empty() {
        return None;
    }
    let mut x0 = f64::MAX;
    let mut y0 = f64::MAX;
    let mut x1 = f64::MIN;
    let mut y1 = f64::MIN;
    for g in &run.glyphs {
        x0 = x0.min(g.x);
        y0 = y0.min(g.y);
        x1 = x1.max(g.x);
        y1 = y1.max(g.y);
    }
    let pad = f64::from(run.px_size);
    let wide = pad * f64::from(run.x_scale.max(1.0));
    /* To the right the last glyph itself: an emoji is 1.25 em wide. */
    Some(Rect::new(
        x0 - wide,
        y0 - 2.0 * pad,
        x1 + 1.5 * wide,
        y1 + pad,
    ))
}

/// Solid-paint channels as `[r, g, b, a]` u8. Non-solid brushes fall back to
/// opaque black (batch 1 emits only solid paints).
fn solid_rgba8(paint: &Paint) -> [u8; 4] {
    match &paint.brush {
        peniko::Brush::Solid(color) => {
            let [r, g, b, a] = color.components;
            let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            [q(r), q(g), q(b), q(a)]
        }
        _ => [0, 0, 0, 255],
    }
}

fn css_color(paint: &Paint) -> String {
    let [r, g, b, _] = solid_rgba8(paint);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn paint_rgb(paint: &Paint) -> [u8; 3] {
    let [r, g, b, _] = solid_rgba8(paint);
    [r, g, b]
}
