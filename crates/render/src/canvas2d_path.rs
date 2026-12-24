//! Issue #856 — vector paths on Canvas2D, and the text that stands on them.
//!
//! The canvas blits glyph masks with `put_image_data`, which REPLACES the
//! pixels under it (the transparent surround of every letter included) and
//! knows neither a clip nor a transform. That is invisible on bare paper and
//! wrong on a drawing: each letter would cut its box out of the shape. So
//! the back end remembers where paths have painted ([`Painted`]) and draws
//! the text that meets one through [`RunStamp`]: the same masks at the same
//! pixels, merged into one image per run and composited.

use crate::atlas::{GlyphAtlas, GlyphKey};
use crate::path;
use crate::scene::GlyphRun;
use kurbo::{Affine, Cap, Join, PathEl, Point, Rect};
use layout::PathItem;
use peniko::color::Srgb;
use peniko::{Brush, Fill, Gradient, GradientKind};
use text_pipeline::{LoadedFont, RasterizedGlyph};
use wasm_bindgen::{Clamped, JsCast, JsValue};
use web_sys::{CanvasGradient, CanvasWindingRule, OffscreenCanvas};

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

fn transform(ctx: &Ctx, t: Affine) -> Result<(), JsValue> {
    let [a, b, c, d, e, f] = t.as_coeffs();
    ctx.transform(a, b, c, d, e, f)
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
        match path::fill_rule(item) {
            Fill::NonZero => ctx.fill(),
            Fill::EvenOdd => ctx.fill_with_canvas_winding_rule(CanvasWindingRule::Evenodd),
        }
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

/// Where paths have painted so far, in canvas px.
#[derive(Debug, Default)]
pub(crate) struct Painted(Vec<Rect>);

impl Painted {
    pub(crate) fn add(&mut self, r: Rect) {
        /* A chart's hundreds of marks all lie on its background. */
        if !self.0.iter().any(|p| p.contains_rect(r)) {
            self.0.push(r);
        }
    }

    /// `true` when what is drawn over `r` may land on a painted path.
    pub(crate) fn meets(&self, r: Rect) -> bool {
        self.0.iter().any(|p| p.overlaps(r))
    }
}

/// One run's glyph masks merged into an image: `width x height` straight
/// RGBA with its corner at `(x, y)`.
#[derive(Debug, PartialEq)]
struct RunImage {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// The canvas pixel a glyph's mask starts at — the one `put_image_data`
/// would pick (it drops the fraction), so stamped and blitted text agree.
fn mask_corner(raster: &RasterizedGlyph, x: f64, y: f64) -> (i32, i32) {
    (
        (x + f64::from(raster.left)) as i32,
        (y - f64::from(raster.top)) as i32,
    )
}

/// Merge the run's masks inside `clip`. Two masks that overlap (a harakah on
/// its letter) add up their coverage. `None` when nothing is left to draw.
fn merge_run(
    run: &GlyphRun,
    [r, g, b]: [u8; 3],
    font: &LoadedFont,
    atlas: &mut GlyphAtlas,
    clip: Rect,
) -> Option<RunImage> {
    let key = |gid: u16| {
        GlyphKey::new(
            run.font.clone(),
            gid,
            run.px_size,
            run.faux_bold,
            run.faux_italic,
        )
    };
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for glyph in &run.glyphs {
        let Some(m) = atlas.get_or_rasterize(&key(glyph.glyph_id), font, run.px_size) else {
            continue;
        };
        let (x, y) = mask_corner(m, glyph.x, glyph.y);
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x.saturating_add_unsigned(m.width));
        y1 = y1.max(y.saturating_add_unsigned(m.height));
    }
    x0 = x0.max(clip.x0.floor() as i32);
    y0 = y0.max(clip.y0.floor() as i32);
    x1 = x1.min(clip.x1.ceil() as i32);
    y1 = y1.min(clip.y1.ceil() as i32);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (width, height) = (x0.abs_diff(x1), y0.abs_diff(y1));
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    for px in rgba.chunks_exact_mut(4) {
        px[..3].copy_from_slice(&[r, g, b]);
    }
    for glyph in &run.glyphs {
        let Some(m) = atlas.get_or_rasterize(&key(glyph.glyph_id), font, run.px_size) else {
            continue;
        };
        let (gx, gy) = mask_corner(m, glyph.x, glyph.y);
        for (row, line) in m.alpha.chunks_exact(m.width.max(1) as usize).enumerate() {
            let y = gy + row as i32;
            if y < y0 || y >= y1 {
                continue;
            }
            for (col, &a) in line.iter().enumerate() {
                let x = gx + col as i32;
                if a == 0 || x < x0 || x >= x1 {
                    continue;
                }
                let i = ((y - y0) as usize * width as usize + (x - x0) as usize) * 4 + 3;
                let (new, old) = (u32::from(a), u32::from(rgba[i]));
                rgba[i] = (new + old - (new * old + 127) / 255) as u8;
            }
        }
    }
    Some(RunImage {
        x: x0,
        y: y0,
        width,
        height,
        rgba,
    })
}

/// The scratch canvas text over a drawing goes through: `put_image_data`
/// writes the run there, `drawImage` composites it onto the page.
#[derive(Default)]
pub(crate) struct RunStamp {
    canvas: Option<(OffscreenCanvas, Ctx)>,
}

impl RunStamp {
    /// Composite `run` inside `clip`.
    pub(crate) fn draw(
        &mut self,
        ctx: &Ctx,
        run: &GlyphRun,
        color: [u8; 3],
        font: &LoadedFont,
        atlas: &mut GlyphAtlas,
        clip: Rect,
    ) -> Result<(), JsValue> {
        let Some(img) = merge_run(run, color, font, atlas, clip) else {
            return Ok(());
        };
        let data = web_sys::ImageData::new_with_u8_clamped_array_and_sh(
            Clamped(&img.rgba),
            img.width,
            img.height,
        )?;
        let (canvas, scratch) = self.sized(img.width, img.height)?;
        scratch.put_image_data(&data, 0.0, 0.0)?;
        let (w, h) = (f64::from(img.width), f64::from(img.height));
        ctx.draw_image_with_offscreen_canvas_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
            canvas,
            0.0,
            0.0,
            w,
            h,
            f64::from(img.x),
            f64::from(img.y),
            w,
            h,
        )
    }

    /// The scratch canvas, at least `w x h`.
    fn sized(&mut self, w: u32, h: u32) -> Result<(&OffscreenCanvas, &Ctx), JsValue> {
        let fits = self
            .canvas
            .as_ref()
            .is_some_and(|(c, _)| c.width() >= w && c.height() >= h);
        if !fits {
            let (cw, ch) = self
                .canvas
                .as_ref()
                .map_or((0, 0), |(c, _)| (c.width(), c.height()));
            let canvas = OffscreenCanvas::new(w.max(cw), h.max(ch))?;
            let ctx = canvas
                .get_context("2d")?
                .ok_or_else(|| JsValue::from_str("no 2d context for the text stamp"))?
                .dyn_into::<Ctx>()?;
            self.canvas = Some((canvas, ctx));
        }
        self.canvas
            .as_ref()
            .map(|(c, x)| (c, x))
            .ok_or_else(|| JsValue::from_str("no text stamp"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Paint, RunGlyph};

    fn liberation() -> LoadedFont {
        let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
        LoadedFont::parse("lib".to_string(), bytes).expect("font")
    }

    fn run(font: &LoadedFont, text: &str, step: f64) -> GlyphRun {
        GlyphRun {
            font: "lib".to_string(),
            px_size: 20.0,
            paint: Paint::solid(peniko::Color::from_rgba8(10, 20, 30, 255)),
            glyphs: text
                .chars()
                .enumerate()
                .map(|(i, c)| RunGlyph {
                    glyph_id: font.glyph_id(c).expect("glyph"),
                    x: 40.7 + i as f64 * step,
                    y: 50.6,
                })
                .collect(),
            faux_bold: false,
            faux_italic: false,
            x_scale: 1.0,
            bg_color: None,
            composite: false,
            overlaps: false,
        }
    }

    const PAGE: Rect = Rect::new(0.0, 0.0, 600.0, 800.0);

    /// A stamped glyph is the blitted one: the mask's own coverage at the
    /// pixels `put_image_data` writes.
    #[test]
    fn a_stamped_glyph_is_its_mask_where_the_blit_puts_it() {
        let font = liberation();
        let mut atlas = GlyphAtlas::new();
        let r = run(&font, "H", 0.0);
        let img = merge_run(&r, [10, 20, 30], &font, &mut atlas, PAGE).expect("ink");
        let key = GlyphKey::new("lib".into(), r.glyphs[0].glyph_id, 20.0, false, false);
        let m = atlas.get_or_rasterize(&key, &font, 20.0).expect("mask");
        assert_eq!((img.width, img.height), (m.width, m.height));
        assert_eq!(
            (img.x, img.y),
            (
                (40.7 + f64::from(m.left)).trunc() as i32,
                (50.6 - f64::from(m.top)).trunc() as i32
            )
        );
        for (px, a) in img.rgba.chunks_exact(4).zip(&m.alpha) {
            assert_eq!(px, &[10, 20, 30, *a]);
        }
    }

    /// Where two masks meet the coverage adds up (never past opaque), and
    /// the image is cut to the clip.
    #[test]
    fn masks_merge_and_are_cut_to_the_clip() {
        let font = liberation();
        let mut atlas = GlyphAtlas::new();
        let one = run(&font, "H", 0.0);
        let twice = run(&font, "HH", 0.0);
        let a = merge_run(&one, [0; 3], &font, &mut atlas, PAGE).expect("ink");
        let b = merge_run(&twice, [0; 3], &font, &mut atlas, PAGE).expect("ink");
        assert_eq!((a.width, a.height), (b.width, b.height));
        for (p, q) in a.rgba.chunks_exact(4).zip(b.rgba.chunks_exact(4)) {
            let one = u32::from(p[3]);
            let want = one + one - (one * one + 127) / 255;
            assert_eq!(u32::from(q[3]), want);
        }
        let half = Rect::new(0.0, 0.0, f64::from(a.x) + 3.0, 800.0);
        let cut = merge_run(&one, [0; 3], &font, &mut atlas, half).expect("ink");
        assert_eq!((cut.x, cut.width, cut.height), (a.x, 3, a.height));
        let away = Rect::new(300.0, 300.0, 400.0, 400.0);
        assert_eq!(merge_run(&one, [0; 3], &font, &mut atlas, away), None);
    }

    #[test]
    fn a_blank_run_stamps_nothing() {
        let font = liberation();
        let mut atlas = GlyphAtlas::new();
        let r = run(&font, "  ", 5.0);
        assert_eq!(merge_run(&r, [0; 3], &font, &mut atlas, PAGE), None);
    }

    #[test]
    fn painted_paths_are_met_by_what_lies_on_them() {
        let mut p = Painted::default();
        assert!(!p.meets(PAGE));
        p.add(Rect::new(10.0, 10.0, 110.0, 60.0));
        p.add(Rect::new(20.0, 20.0, 30.0, 30.0));
        assert_eq!(p.0.len(), 1, "inside what is there");
        assert!(p.meets(Rect::new(100.0, 50.0, 300.0, 70.0)));
        assert!(!p.meets(Rect::new(120.0, 10.0, 300.0, 70.0)));
    }

    #[test]
    fn colours_keep_their_alpha() {
        assert_eq!(css([0x44, 0x72, 0xC4, 255]), "#4472c4");
        assert_eq!(css([1, 2, 3, 51]), "rgba(1,2,3,0.2000)");
    }
}
