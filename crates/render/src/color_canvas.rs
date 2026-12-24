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

/// The face (its bytes never move) and the glyph.
type Key = (usize, u16);
type Picture = Option<(ColorGlyph, OffscreenCanvas)>;

thread_local! {
    static PICTURES: RefCell<LruCache<Key, Picture>> = RefCell::new(LruCache::new(CAPACITY));
}

/// Paint `run`, whose face [is a colour face](LoadedFont::is_color).
pub(crate) fn paint_run(
    ctx: &OffscreenCanvasRenderingContext2d,
    font: &LoadedFont,
    run: &GlyphRun,
) -> Result<(), JsValue> {
    ctx.save();
    /* The pictures are drawn several times smaller than they are. */
    js_sys::Reflect::set(ctx, &"imageSmoothingQuality".into(), &"high".into())?;
    let painted = PICTURES.with_borrow_mut(|pictures| {
        for g in &run.glyphs {
            let key = (font.data_static().as_ptr() as usize, g.glyph_id);
            let picture = pictures.get_or_insert(key, || load(font, g.glyph_id).ok().flatten());
            let Some((glyph, canvas)) = picture else {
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
    });
    ctx.restore();
    painted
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
    Ok(Some((glyph, canvas)))
}
