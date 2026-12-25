//! Issue #900 — text on Canvas2D: one image per run, over whatever is there.
//!
//! `put_image_data` REPLACES the pixels it covers, the clear surround of a
//! letter included, and it knows neither a clip nor a transform. Written
//! letter by letter, each letter wiped the ink of the one before wherever
//! their boxes overlap, and in Arabic one letter stands INSIDE the box of
//! the next: "لا" had no alef on the screen. So the masks of a run are merged
//! into one image ([`merge_run`]), and the back end keeps an account of what
//! it has painted ([`Painted`]): on bare paper and on one colour the image is
//! written as it is, one call for the whole run; over anything else (an
//! underline, a picture, the letters of the run before) it is blended
//! ([`Stamp`]).

use crate::atlas::{GlyphAtlas, GlyphKey};
use crate::scene::GlyphRun;
use kurbo::Rect;
use std::ops::RangeInclusive;
use text_pipeline::{FontError, LoadedFont, RasterizedGlyph};
use wasm_bindgen::{Clamped, JsCast, JsValue};
use web_sys::{ImageData, OffscreenCanvas};

type Ctx = web_sys::OffscreenCanvasRenderingContext2d;

/// What text finds on its place of the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Under {
    /// Nothing: the white of the page's element shows through.
    Bare,
    /// One colour all over.
    Flat([u8; 3]),
    /// Letters, lines, a picture, the edge of a fill.
    Mixed,
}

/// One thing on the canvas; `flat` when it covers `rect` with one colour.
#[derive(Debug, Clone, Copy)]
struct Mark {
    rect: Rect,
    flat: Option<[u8; 3]>,
}

/// What has been painted so far, in canvas px and in painting order, by
/// horizontal bands: a run is compared with what lies near its line and not
/// with everything on the page.
#[derive(Debug, Default)]
pub(crate) struct Painted(Vec<Vec<Mark>>);

const BAND_PX: f64 = 32.0;
/// Taller than any canvas; what lies below counts as in the last band.
const BANDS: usize = 1024;
/// A band with more marks than this keeps one that holds them all.
const MARKS: usize = 1024;

impl Painted {
    fn bands(r: Rect) -> RangeInclusive<usize> {
        /* The cast turns a negative place and NaN into 0. */
        let band = |y: f64| ((y / BAND_PX) as usize).min(BANDS - 1);
        band(r.y0)..=band(r.y1)
    }

    /// `rect` has been painted, all of it with the colour `flat` or with
    /// something else.
    pub(crate) fn add(&mut self, rect: Rect, flat: Option<[u8; 3]>) {
        let bands = Self::bands(rect);
        if self.0.len() <= *bands.end() {
            self.0.resize_with(bands.end() + 1, Vec::new);
        }
        for i in bands {
            let band = &mut self.0[i];
            if band.len() == MARKS {
                let all = band.drain(..).fold(rect, |all, m| all.union(m.rect));
                band.push(Mark {
                    rect: all,
                    flat: None,
                });
            }
            band.push(Mark { rect, flat });
        }
    }

    /// What lies under `r`, a rectangle of whole pixels.
    pub(crate) fn under(&self, r: Rect) -> Under {
        let meets = |m: &Rect| m.x0 < r.x1 && r.x0 < m.x1 && m.y0 < r.y1 && r.y0 < m.y1;
        let mut found = Under::Bare;
        for i in Self::bands(r) {
            let band = self.0.get(i).map_or(&[][..], Vec::as_slice);
            match band.iter().rev().find(|m| meets(&m.rect)) {
                None => {}
                /* It holds all of `r`, so the other bands know it too. */
                Some(Mark {
                    rect,
                    flat: Some(color),
                }) if rect.contains_rect(r) => found = Under::Flat(*color),
                Some(_) => return Under::Mixed,
            }
        }
        found
    }
}

/// One run's glyph masks merged: `width x height` straight RGBA with its
/// corner at the canvas pixel `(x, y)`.
#[derive(Debug, PartialEq)]
pub(crate) struct RunImage {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl RunImage {
    pub(crate) fn rect(&self) -> Rect {
        let (x, y) = (f64::from(self.x), f64::from(self.y));
        Rect::new(x, y, x + f64::from(self.width), y + f64::from(self.height))
    }

    /// Mixed with the one colour it stands on, opaque.
    fn on(&mut self, ground: [u8; 3]) {
        for px in self.rgba.chunks_exact_mut(4) {
            let a = u32::from(px[3]);
            for (c, g) in px.iter_mut().zip(ground) {
                *c = ((u32::from(*c) * a + u32::from(g) * (255 - a) + 127) / 255) as u8;
            }
            px[3] = 255;
        }
    }

    /// Replace the canvas's pixels with the image.
    pub(crate) fn write(&self, ctx: &Ctx, x: f64, y: f64) -> Result<(), JsValue> {
        let data = ImageData::new_with_u8_clamped_array_and_sh(
            Clamped(&self.rgba),
            self.width,
            self.height,
        )?;
        ctx.put_image_data(&data, x, y)
    }
}

/// The canvas pixel a glyph's mask starts at: its place cut to whole pixels,
/// as `put_image_data` cuts it. A place no canvas has stays inside `i32`.
fn mask_corner(mask: &RasterizedGlyph, x: f64, y: f64) -> (i32, i32) {
    let px = |v: f64| v.clamp(-1e9, 1e9) as i32;
    (px(x + f64::from(mask.left)), px(y - f64::from(mask.top)))
}

/// Merge the run's masks inside `clip`. Where two overlap (a harakah on its
/// letter, the alef in the lam before it) their coverage adds up. `None`
/// when nothing is left to draw; an error when a letter of it is too large for
/// a mask (issue #1394), for its outline can still be filled.
pub(crate) fn merge_run(
    run: &GlyphRun,
    [r, g, b]: [u8; 3],
    font: &LoadedFont,
    atlas: &mut GlyphAtlas,
    clip: Rect,
) -> Result<Option<RunImage>, FontError> {
    let mut key = GlyphKey::new(
        run.font.clone(),
        0,
        run.px_size,
        run.faux_bold,
        run.faux_italic,
    );
    let mut masks = Vec::with_capacity(run.glyphs.len());
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for glyph in &run.glyphs {
        key.glyph_id = glyph.glyph_id;
        let mask = match atlas.get_or_rasterize(&key, font, run.px_size) {
            Ok(mask) => mask,
            Err(large @ FontError::SizeOutOfRange) => return Err(large),
            Err(_) => continue,
        };
        if mask.alpha.is_empty() {
            continue;
        }
        let (x, y) = mask_corner(&mask, glyph.x, glyph.y);
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x.saturating_add_unsigned(mask.width));
        y1 = y1.max(y.saturating_add_unsigned(mask.height));
        masks.push((x, y, mask));
    }
    x0 = x0.max(clip.x0.floor() as i32);
    y0 = y0.max(clip.y0.floor() as i32);
    x1 = x1.min(clip.x1.ceil() as i32);
    y1 = y1.min(clip.y1.ceil() as i32);
    if x1 <= x0 || y1 <= y0 {
        return Ok(None);
    }
    let (width, height) = (x0.abs_diff(x1), y0.abs_diff(y1));
    let mut rgba = [r, g, b, 0].repeat(width as usize * height as usize);
    for (gx, gy, mask) in masks {
        /* The columns of the mask that lie inside the image. */
        let column = |x: i32| x.saturating_sub(gx).clamp(0, mask.width as i32);
        let (from, to) = (column(x0), column(x1));
        for (line, y) in mask.alpha.chunks_exact(mask.width as usize).zip(gy..) {
            if from >= to || y < y0 || y >= y1 {
                continue;
            }
            let at = y.abs_diff(y0) as usize * width as usize + (gx + from).abs_diff(x0) as usize;
            let inside = &line[from as usize..to as usize];
            for (px, &a) in rgba[at * 4..].chunks_exact_mut(4).zip(inside) {
                let (new, old) = (u32::from(a), u32::from(px[3]));
                px[3] = (new + old - (new * old + 127) / 255) as u8;
            }
        }
    }
    Ok(Some(RunImage {
        x: x0,
        y: y0,
        width,
        height,
        rgba,
    }))
}

/// Puts the images of the runs on the canvas. The scratch canvas is for those
/// that are blended: `put_image_data` writes the run there, `drawImage`
/// composites it onto the page.
#[derive(Default)]
pub(crate) struct Stamp {
    scratch: Option<(OffscreenCanvas, Ctx)>,
}

impl Stamp {
    /// Put `img` over what `painted` says is there, and add it to that.
    pub(crate) fn put(
        &mut self,
        ctx: &Ctx,
        mut img: RunImage,
        painted: &mut Painted,
    ) -> Result<(), JsValue> {
        let at = img.rect();
        match painted.under(at) {
            Under::Bare => img.write(ctx, at.x0, at.y0)?,
            Under::Flat(color) => {
                img.on(color);
                img.write(ctx, at.x0, at.y0)?;
            }
            Under::Mixed => self.blend(ctx, &img)?,
        }
        painted.add(at, None);
        Ok(())
    }

    fn blend(&mut self, ctx: &Ctx, img: &RunImage) -> Result<(), JsValue> {
        let (canvas, scratch) = self.sized(img.width, img.height)?;
        img.write(scratch, 0.0, 0.0)?;
        let r = img.rect();
        ctx.draw_image_with_offscreen_canvas_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
            canvas,
            0.0,
            0.0,
            r.width(),
            r.height(),
            r.x0,
            r.y0,
            r.width(),
            r.height(),
        )
    }

    /// The scratch canvas, at least `w x h`.
    fn sized(&mut self, w: u32, h: u32) -> Result<(&OffscreenCanvas, &Ctx), JsValue> {
        let (cw, ch) = self
            .scratch
            .as_ref()
            .map_or((0, 0), |(c, _)| (c.width(), c.height()));
        if cw < w || ch < h {
            let canvas = OffscreenCanvas::new(w.max(cw), h.max(ch))?;
            let ctx = canvas
                .get_context("2d")?
                .ok_or_else(|| JsValue::from_str("no 2d context for blended text"))?
                .dyn_into::<Ctx>()?;
            self.scratch = Some((canvas, ctx));
        }
        self.scratch
            .as_ref()
            .map(|(c, x)| (c, x))
            .ok_or_else(|| JsValue::from_str("no canvas for blended text"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Paint, RunGlyph};
    use text_pipeline::{ShapingDirection, shape_text};

    const PAGE: Rect = Rect::new(0.0, 0.0, 600.0, 800.0);

    fn face(name: &str) -> LoadedFont {
        let path = format!("{}/../../ts/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
        LoadedFont::parse(name.to_string(), std::fs::read(path).expect("file")).expect("font")
    }

    /// `text` as the shaper places it, from (40.7, 50.6).
    fn run(font: &LoadedFont, text: &str, dir: ShapingDirection, px: f32) -> GlyphRun {
        let mut pen = 40.7;
        let glyphs = shape_text(font, text, dir, px)
            .glyphs
            .iter()
            .map(|g| {
                let at = RunGlyph {
                    glyph_id: g.glyph_id as u16,
                    x: pen + f64::from(g.x_offset),
                    y: 50.6 - f64::from(g.y_offset),
                };
                pen += f64::from(g.x_advance);
                at
            })
            .collect();
        GlyphRun {
            font: "f".to_string(),
            px_size: px,
            paint: Paint::solid(peniko::Color::from_rgba8(10, 20, 30, 255)),
            glyphs,
            faux_bold: false,
            faux_italic: false,
            x_scale: 1.0,
            overlaps: false,
            contour: None,
        }
    }

    fn latin(text: &str) -> (LoadedFont, GlyphRun) {
        let font = face("LiberationSans-Regular.ttf");
        let run = run(&font, text, ShapingDirection::Ltr, 20.0);
        (font, run)
    }

    fn merged(font: &LoadedFont, run: &GlyphRun, clip: Rect) -> Option<RunImage> {
        merge_run(run, [10, 20, 30], font, &mut GlyphAtlas::new(), clip).expect("masks")
    }

    /// Issue #1394 — a letter a font calls 100 px large can fill 8 800: no mask
    /// is made of it, and its outline is there to be filled.
    #[test]
    fn a_letter_larger_than_its_size_is_left_to_its_outline() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../ts/fonts/LiberationSans-Regular.ttf"
        );
        let units_per_em = 16u16.to_be_bytes();
        let sans = std::fs::read(path).expect("file");
        let giant = text_pipeline::test_fonts::patched(&sans, b"head", 18, &units_per_em);
        let font = LoadedFont::parse("f".to_string(), giant).expect("font");
        let run = run(&font, "H", ShapingDirection::Ltr, 100.0);
        let merged = merge_run(&run, [0; 3], &font, &mut GlyphAtlas::new(), PAGE);
        assert!(matches!(merged, Err(FontError::SizeOutOfRange)));
        let h = run.glyphs[0].glyph_id;
        let outline = crate::outline::glyph_path(&font, h, 100.0, (0.0, 0.0), false, 1.0);
        let height = kurbo::Shape::bounding_box(&outline.expect("an outline")).height();
        assert!(height > 8_000.0, "{height}");
    }

    /// The words of issue #900: whole, whatever box a letter stands in.
    #[test]
    fn no_letter_wipes_the_ink_of_another() {
        let words = ["لا", "السلام", "يجوز", "الأول", "بخط", "مُحَمَّد"];
        for name in ["NotoNaskhArabic-Regular.ttf", "Amiri-Regular.ttf"] {
            let font = face(name);
            for text in words {
                let mut atlas = GlyphAtlas::new();
                let run = run(&font, text, ShapingDirection::Rtl, 16.0);
                let img = merge_run(&run, [0; 3], &font, &mut atlas, PAGE);
                let img = img.expect("masks").expect("ink");
                let mut wiped_by_blits = false;
                for (i, g) in run.glyphs.iter().enumerate() {
                    let place = |g: &RunGlyph, atlas: &mut GlyphAtlas| {
                        let key = GlyphKey::new("f".into(), g.glyph_id, 16.0, false, false);
                        let mask = atlas.get_or_rasterize(&key, &font, 16.0).expect("mask");
                        (mask_corner(&mask, g.x, g.y), mask)
                    };
                    let ((gx, gy), mask) = place(g, &mut atlas);
                    let later: Vec<_> = run.glyphs[i + 1..]
                        .iter()
                        .map(|g| place(g, &mut atlas))
                        .collect();
                    for (j, &a) in mask.alpha.iter().enumerate() {
                        let x = gx + (j as u32 % mask.width) as i32;
                        let y = gy + (j as u32 / mask.width) as i32;
                        let at = (y - img.y) as usize * img.width as usize + (x - img.x) as usize;
                        assert!(img.rgba[at * 4 + 3] >= a, "{name} {text} glyph {i}");
                        wiped_by_blits |= a > 128
                            && later.iter().any(|((lx, ly), m)| {
                                (*lx..lx + m.width as i32).contains(&x)
                                    && (*ly..ly + m.height as i32).contains(&y)
                            });
                    }
                }
                if text == "لا" {
                    assert!(wiped_by_blits, "{name}: the boxes of lam and alef overlap");
                }
            }
        }
    }

    /// A merged glyph is its mask at the pixels `put_image_data` writes.
    #[test]
    fn a_lone_letter_is_its_mask() {
        let (font, r) = latin("H");
        let img = merged(&font, &r, PAGE).expect("ink");
        let key = GlyphKey::new("f".into(), r.glyphs[0].glyph_id, 20.0, false, false);
        let mut atlas = GlyphAtlas::new();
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
        let (font, one) = latin("H");
        let mut twice = one.clone();
        twice.glyphs.extend(one.glyphs.clone());
        let a = merged(&font, &one, PAGE).expect("ink");
        let b = merged(&font, &twice, PAGE).expect("ink");
        assert_eq!(a.rect(), b.rect());
        for (p, q) in a.rgba.chunks_exact(4).zip(b.rgba.chunks_exact(4)) {
            let one = u32::from(p[3]);
            assert_eq!(u32::from(q[3]), one + one - (one * one + 127) / 255);
        }
        let inner = Rect::new(f64::from(a.x) + 2.0, f64::from(a.y) + 3.0, 600.0, 800.0);
        let cut = merged(&font, &one, inner).expect("ink");
        assert_eq!((cut.x, cut.y), (a.x + 2, a.y + 3));
        for row in 0..cut.height as usize {
            let of = |img: &RunImage, row: usize, from: usize, n: usize| {
                let at = (row * img.width as usize + from) * 4;
                img.rgba[at..at + n * 4].to_vec()
            };
            let n = cut.width as usize;
            assert_eq!(of(&cut, row, 0, n), of(&a, row + 3, 2, n));
        }
        let away = Rect::new(300.0, 300.0, 400.0, 400.0);
        assert_eq!(merged(&font, &one, away), None);
    }

    #[test]
    fn a_blank_or_unreachable_run_draws_nothing() {
        let (font, blank) = latin("  ");
        assert_eq!(merged(&font, &blank, PAGE), None);
        let (font, mut far) = latin("HH");
        for x in [f64::MAX, f64::MIN, f64::INFINITY, -1e12] {
            far.glyphs[0].x = x;
            let img = merged(&font, &far, PAGE).expect("the second letter");
            assert!(PAGE.contains_rect(img.rect()));
        }
    }

    #[test]
    fn text_on_one_colour_is_mixed_with_it() {
        let (font, r) = latin("H");
        let mut img = merged(&font, &r, PAGE).expect("ink");
        let alpha: Vec<u8> = img.rgba.chunks_exact(4).map(|p| p[3]).collect();
        img.on([210, 220, 230]);
        for (px, a) in img.rgba.chunks_exact(4).zip(alpha) {
            let want = 210.0 - 200.0 * f64::from(a) / 255.0;
            assert!((f64::from(px[0]) - want).abs() <= 0.51, "{px:?} at {a}");
            assert_eq!((px[1] - px[0], px[2] - px[0], px[3]), (10, 20, 255));
        }
    }

    #[test]
    fn what_lies_under_a_run() {
        const GREEN: [u8; 3] = [0, 128, 0];
        let cell = Rect::new(10.4, 100.0, 210.0, 164.5);
        let word = Rect::new(20.0, 110.0, 60.0, 130.0);
        let mut p = Painted::default();
        assert_eq!(p.under(word), Under::Bare);
        p.add(cell, Some(GREEN));
        assert_eq!(p.under(word), Under::Flat(GREEN));
        /* The pixel column at 10 is only half green. */
        let edge = Rect::new(10.0, 110.0, 60.0, 130.0);
        assert_eq!(p.under(edge), Under::Mixed);
        assert_eq!(p.under(Rect::new(210.0, 110.0, 260.0, 130.0)), Under::Bare);

        /* The word itself: text that only touches it stands on the cell. */
        p.add(word, None);
        assert_eq!(p.under(word), Under::Mixed);
        let next = Rect::new(60.0, 110.0, 90.0, 130.0);
        assert_eq!(p.under(next), Under::Flat(GREEN));

        /* Whatever was there, one colour over all of it is that colour. */
        p.add(Rect::new(15.0, 105.0, 95.0, 135.0), Some([9; 3]));
        assert_eq!(p.under(word), Under::Flat([9; 3]));
    }

    #[test]
    fn a_crowded_band_still_knows_that_something_is_there() {
        let mut p = Painted::default();
        for i in 0..5 * MARKS {
            let x = i as f64;
            p.add(Rect::new(x, 10.0, x + 1.0, 20.0), Some([1; 3]));
        }
        assert!(p.0[0].len() <= MARKS);
        assert_eq!(p.under(Rect::new(3.0, 12.0, 9.0, 14.0)), Under::Mixed);
        assert_eq!(p.under(Rect::new(3.0, 40.0, 9.0, 50.0)), Under::Bare);
        /* Places no canvas has. */
        p.add(Rect::new(0.0, -1e300, 1.0, 1e300), None);
        assert_eq!(p.0.len(), BANDS);
        assert_eq!(p.under(Rect::new(0.0, 1e200, 1.0, 1e201)), Under::Mixed);
    }
}
