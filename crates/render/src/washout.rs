//! Issue #1033 — a picture in Word's washout, for the canvas.

use wasm_bindgen::{Clamped, JsCast, JsValue};
use web_sys::{ImageBitmap, ImageData, OffscreenCanvas, OffscreenCanvasRenderingContext2d};

/// Rows lightened at a time: the pixels pass through the engine's memory, which
/// never shrinks.
const ROWS: u32 = 256;

/// `picture` with every colour [`engine::washed_out`]; its clear parts stay
/// clear. Done by hand because not every browser has the canvas filters.
pub fn washed_out(picture: &ImageBitmap) -> Result<ImageBitmap, JsValue> {
    let (width, height) = (picture.width(), picture.height());
    let canvas = OffscreenCanvas::new(width, height)?;
    let options = js_sys::Object::new();
    js_sys::Reflect::set(&options, &"willReadFrequently".into(), &JsValue::TRUE)?;
    let ctx: OffscreenCanvasRenderingContext2d = canvas
        .get_context_with_context_options("2d", &options)?
        .ok_or("no 2d context")?
        .unchecked_into();
    ctx.draw_image_with_image_bitmap(picture, 0.0, 0.0)?;
    let mut top = 0;
    while top < height {
        let rows = ROWS.min(height - top);
        let (y, across, down) = (f64::from(top), f64::from(width), f64::from(rows));
        let mut pixels = ctx.get_image_data(0.0, y, across, down)?.data();
        for pixel in pixels.chunks_exact_mut(4) {
            for v in &mut pixel[..3] {
                *v = engine::washed_out(*v);
            }
        }
        let paled = ImageData::new_with_u8_clamped_array_and_sh(Clamped(&pixels), width, rows)?;
        ctx.put_image_data(&paled, 0.0, y)?;
        top += rows;
    }
    canvas.transfer_to_image_bitmap()
}
