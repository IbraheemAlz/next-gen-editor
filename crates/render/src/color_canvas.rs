//! Issue #861 — colour emoji on Canvas2D. A glyph of a colour-bitmap face is
//! a picture: it is composited with `drawImage`, never written with
//! `put_image_data`, which would cut its transparent corners out of a
//! highlight or a neighbour. It takes neither the text's colour nor a faux
//! weight or slant.

use crate::scene::GlyphRun;
use lru::LruCache;
use std::cell::RefCell;
use std::num::NonZeroUsize;
use text_pipeline::{ColorGlyph, LoadedFont};
use wasm_bindgen::{Clamped, JsCast, JsValue};
use web_sys::{ImageData, OffscreenCanvas, OffscreenCanvasRenderingContext2d};

/// Decoded pictures kept: about 70 KB each in Noto Color Emoji.
const CAPACITY: NonZeroUsize = NonZeroUsize::new(256).expect("non-zero");
/// The pixels of them (64 MB): another face's may be fifty times as large
/// (`text_pipeline::color_glyph::MAX_PICTURE_PX`, issue #1394).
const MAX_KEPT_PX: u32 = 16_777_216;

/// The face ([`LoadedFont::serial`]) and the glyph.
type Key = (u64, u16);
type Picture = Option<(ColorGlyph<'static>, OffscreenCanvas)>;

thread_local! {
    static PICTURES: RefCell<LruCache<Key, Picture>> = RefCell::new(LruCache::new(CAPACITY));
}

/// Paint `run`, whose face [is a colour face](LoadedFont::is_color).
pub(crate) fn paint_run(
    ctx: &OffscreenCanvasRenderingContext2d,
    font: &LoadedFont,
    run: &GlyphRun,
) -> Result<(), JsValue> {
    PICTURES.with_borrow_mut(|pictures| {
        for g in &run.glyphs {
            let key = (font.serial(), g.glyph_id);
            if !pictures.contains(&key) {
                pictures.push(key, load(font, g.glyph_id).ok().flatten());
                while pictures.len() > 1 && pixels(pictures) > MAX_KEPT_PX {
                    pictures.pop_lru();
                }
            }
            let Some(Some((glyph, canvas))) = pictures.get(&key) else {
                continue;
            };
            let [x, y, w, h] = glyph
                .rect_at(g.x as f32, g.y as f32, run.px_size, run.x_scale)
                .map(|v| f64::from(v.round()));
            ctx.draw_image_with_offscreen_canvas_and_dw_and_dh(
                canvas,
                x,
                y,
                w.max(1.0),
                h.max(1.0),
            )?;
        }
        Ok(())
    })
}

fn pixels(pictures: &LruCache<Key, Picture>) -> u32 {
    let of = |(_, picture): (&Key, &Picture)| {
        (picture.as_ref()).map_or(0, |(_, canvas)| canvas.width() * canvas.height())
    };
    pictures.iter().map(of).sum()
}

fn load(font: &LoadedFont, gid: u16) -> Result<Picture, JsValue> {
    let (Some(glyph), Some(bitmap)) = (font.color_glyph(gid), font.color_bitmap(gid)) else {
        return Ok(None);
    };
    let canvas = OffscreenCanvas::new(bitmap.width, bitmap.height)?;
    let Some(ctx) = canvas.get_context("2d")? else {
        return Ok(None);
    };
    let ctx: OffscreenCanvasRenderingContext2d = ctx.unchecked_into();
    let pixels = ImageData::new_with_u8_clamped_array_and_sh(
        Clamped(&bitmap.rgba),
        bitmap.width,
        bitmap.height,
    )?;
    ctx.put_image_data(&pixels, 0.0, 0.0)?;
    Ok(Some((glyph.place(), canvas)))
}
