//! Issue #1179 — the bitmaps that pictures are painted from: those of the
//! pages that have a canvas, no larger than they are drawn, all together
//! within a bound.
//!
//! The browser makes them; the worker asks for them one by one between the
//! commands ([`Engine::wanted_pictures`]), so no key waits for a picture. A
//! photo of 12 megapixels is 48 MB of pixels and is drawn a few hundred wide:
//! the pictures of a document used to be decoded whole, all of them, inside
//! the turn of the command that opened it, and none ever went.
//!
//! A bitmap belongs to a name (`foreign_pictures::bitmaps`) AND to the bytes
//! it was made from. The engine mints `nge_img_<n>` from the current media
//! map, so after an undone insert the same name is another picture (#506):
//! each bitmap carries the [`fingerprint`] of its file.

use crate::Engine;
use crate::foreign_pictures::{self, Media};
use kurbo::Affine;
use render::scene::DisplayCmd;
use std::cell::OnceCell;
use std::collections::HashMap;
use wasm_bindgen::prelude::*;

/// The content fingerprint a bitmap carries: the ONE definition (issue #579),
/// also stamped on a picture the clipboard copies by key only.
pub(crate) use engine::media::media_fingerprint as fingerprint;

/// What all bitmaps may take, in pixels of 4 bytes: 256 MB.
const MAX_PIXELS: f64 = 64.0 * 1024.0 * 1024.0;

/// ... and those among them that no page with a canvas shows, kept for whoever
/// scrolls back: 64 MB.
const MAX_HIDDEN: f64 = MAX_PIXELS / 4.0;

/// A file with at most so many times the pixels that are drawn is decoded as
/// it is: little is to be gained, and it stays sharp when somebody zooms in.
const WORTH_SHRINKING: f64 = 2.0;

/// Nor is a picture of so few pixels made smaller.
const SMALL: f64 = 256.0 * 256.0;

/// So much larger than its bitmap a picture may be drawn before it is decoded
/// again: page sizes are rounded.
const SHARP_ENOUGH: f64 = 1.02;

/// A picture a page shows: the canvas pixels ALL of it would take the way it
/// is drawn. A crop shows a part, and that part is to be sharp.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    pub name: String,
    pub width: f64,
    pub height: f64,
}

/// The pictures of a page that `cmds` paint, each at its largest.
pub(crate) fn shown_in(cmds: &[DisplayCmd]) -> Vec<Shown> {
    let mut transforms: Vec<Affine> = Vec::new();
    let mut shown: Vec<Shown> = Vec::new();
    for cmd in cmds {
        match cmd {
            DisplayCmd::PushTransform(t) => {
                transforms.push(transforms.last().map_or(*t, |outer| *outer * *t));
            }
            DisplayCmd::PopTransform => {
                transforms.pop();
            }
            DisplayCmd::DrawImage {
                rect,
                media_key,
                crop,
                ..
            } => {
                let Some(window) = crop.window() else {
                    continue;
                };
                let [sx0, sy0, sx1, sy1] = window.source;
                let [dx0, dy0, dx1, dy1] = window.dest;
                let [a, b, c, d, ..] = transforms.last().copied().unwrap_or_default().as_coeffs();
                let width = a.hypot(b) * rect.width() * (dx1 - dx0) / (sx1 - sx0);
                let height = c.hypot(d) * rect.height() * (dy1 - dy0) / (sy1 - sy0);
                if !(width.is_finite() && height.is_finite()) {
                    continue;
                }
                match shown.iter_mut().find(|s| s.name == *media_key) {
                    Some(s) => {
                        s.width = s.width.max(width);
                        s.height = s.height.max(height);
                    }
                    None => shown.push(Shown {
                        name: media_key.clone(),
                        width,
                        height,
                    }),
                }
            }
            _ => {}
        }
    }
    shown
}

/// The size a file of `natural` pixels is decoded at to be drawn at
/// `width x height`; `None`: as it is.
fn decoded_size(natural: (u32, u32), width: f64, height: f64) -> Option<(u32, u32)> {
    let (all_wide, all_high) = (f64::from(natural.0), f64::from(natural.1));
    let wide = width.ceil().clamp(1.0, all_wide.max(1.0));
    let high = height.ceil().clamp(1.0, all_high.max(1.0));
    let all = all_wide * all_high;
    (all > SMALL && wide * high * WORTH_SHRINKING < all).then_some((wide as u32, high as u32))
}

/// A bitmap of the browser's, or a stand-in for one in a test.
pub(crate) trait Bitmap: Clone {
    fn size(&self) -> (u32, u32);
    /// Give the pixels back now, not when the collector comes by.
    fn close(&self);
    /// Issue #1033 - the same in Word's washout.
    fn washed_out(&self) -> Option<Self>;
}

impl Bitmap for web_sys::ImageBitmap {
    fn size(&self) -> (u32, u32) {
        (self.width(), self.height())
    }

    fn close(&self) {
        web_sys::ImageBitmap::close(self);
    }

    fn washed_out(&self) -> Option<Self> {
        render::washout::washed_out(self).ok()
    }
}

struct Held<B> {
    bitmap: B,
    fingerprint: u64,
    /// The size it was asked for; `None` for all the pixels of its file.
    made_for: Option<(f64, f64)>,
    /// The page that showed it last.
    page: usize,
    washed: OnceCell<Option<B>>,
}

impl<B: Bitmap> Held<B> {
    fn pixels(&self) -> f64 {
        let (w, h) = self.bitmap.size();
        let copies = if matches!(self.washed.get(), Some(Some(_))) {
            2.0
        } else {
            1.0
        };
        f64::from(w) * f64::from(h) * copies
    }

    fn close(&self) {
        self.bitmap.close();
        if let Some(Some(washed)) = self.washed.get() {
            washed.close();
        }
    }

    /// Whether it is sharp at `width x height`.
    fn serves(&self, width: f64, height: f64) -> bool {
        self.made_for.is_none_or(|(w, h)| {
            /* A distorted picture is asked for with one long side. */
            width <= w * SHARP_ENOUGH && height <= h * SHARP_ENOUGH
        })
    }
}

/// A picture the worker is to have decoded.
#[derive(Clone, Debug, PartialEq, ::serde::Serialize)]
pub(crate) struct Wanted {
    name: String,
    /// The fingerprint of its file: which picture the name means.
    sign: String,
    width: u32,
    height: u32,
}

/// What one page shows.
pub(crate) struct OnPage {
    pub page: usize,
    pub shown: Vec<Shown>,
}

/// The bitmaps there are, by name.
pub(crate) struct Bitmaps<B: Bitmap>(HashMap<String, Held<B>>);

impl<B: Bitmap> Default for Bitmaps<B> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<B: Bitmap> Bitmaps<B> {
    /// What the painter draws for `name`.
    pub fn get(&self, name: &str, washout: bool) -> Option<B> {
        let held = self.0.get(name)?;
        if !washout {
            return Some(held.bitmap.clone());
        }
        let washed = held.washed.get_or_init(|| held.bitmap.washed_out());
        Some(washed.as_ref().unwrap_or(&held.bitmap).clone())
    }

    /// The pixels of the file behind `name`, if its bitmap has them all.
    pub fn whole_size(&self, name: &str) -> Option<(u32, u32)> {
        let held = self.0.get(name)?;
        held.made_for.is_none().then(|| held.bitmap.size())
    }

    pub fn put(&mut self, name: String, bitmap: B, fingerprint: u64, made_for: Option<(f64, f64)>) {
        let page = self.0.get(&name).map_or(0, |old| old.page);
        let new = Held {
            bitmap,
            fingerprint,
            made_for,
            page,
            washed: OnceCell::new(),
        };
        if let Some(old) = self.0.insert(name, new) {
            old.close();
        }
    }

    pub fn clear(&mut self) {
        for (_, held) in self.0.drain() {
            held.close();
        }
    }

    /// What `pages` still want, in their order: a picture without a bitmap of
    /// its file, or with one that is too small by now. What no page shows goes
    /// first when there is no room, the farthest page's before the others'.
    pub fn wanted(&mut self, pages: &[OnPage], media: &Media) -> Vec<Wanted> {
        if media.is_empty() && self.0.is_empty() {
            return Vec::new();
        }
        let mut all: Vec<Shown> = Vec::new();
        for OnPage { page, shown } in pages {
            for s in shown {
                if let Some(held) = self.0.get_mut(&s.name) {
                    held.page = *page;
                }
                match all.iter_mut().find(|a| a.name == s.name) {
                    Some(a) => {
                        a.width = a.width.max(s.width);
                        a.height = a.height.max(s.height);
                    }
                    None => all.push(s.clone()),
                }
            }
        }
        let files: Vec<File> = all
            .into_iter()
            .filter_map(|shown| {
                let blob = foreign_pictures::file_of(media, &shown.name)?;
                Some(File {
                    shown,
                    fingerprint: fingerprint(&blob.data),
                    natural: engine::pixel_size(&blob.data),
                })
            })
            .collect();
        let factor = room_for_all(&files);
        let crowded = self.make_room(pages, &files, media);
        files
            .into_iter()
            .filter(|file| {
                let (width, height) = (file.shown.width * factor, file.shown.height * factor);
                /* One that is far too large gives way, too. */
                let too_large = |held: &Held<B>| {
                    crowded && file.natural.is_some() && held.pixels() > 4.0 * file.pixels(factor)
                };
                !self.0.get(&file.shown.name).is_some_and(|held| {
                    held.fingerprint == file.fingerprint
                        && held.serves(width, height)
                        && !too_large(held)
                })
            })
            .map(|file| {
                let side = |s: f64| (s * factor).ceil().clamp(1.0, f64::from(u32::MAX)) as u32;
                Wanted {
                    sign: format!("{:016x}", file.fingerprint),
                    width: side(file.shown.width),
                    height: side(file.shown.height),
                    name: file.shown.name,
                }
            })
            .collect()
    }

    /// Let go of what no page shows until the bounds hold, a picture the
    /// document has no more before the others; whether that was not enough.
    fn make_room(&mut self, pages: &[OnPage], files: &[File], media: &Media) -> bool {
        let away = |page: usize| pages.iter().map(|p| p.page.abs_diff(page)).min();
        let mut hidden: Vec<((bool, Option<usize>), String)> = self
            .0
            .iter()
            .filter(|(name, _)| !files.iter().any(|f| f.shown.name == **name))
            .map(|(name, held)| {
                let gone = foreign_pictures::file_of(media, name).is_none();
                ((gone, away(held.page)), name.clone())
            })
            .collect();
        engine::sort::natural(&mut hidden);
        let of_hidden = hidden.iter().filter_map(|(_, name)| self.0.get(name));
        let mut unseen: f64 = of_hidden.map(Held::pixels).sum();
        let mut all: f64 = self.0.values().map(Held::pixels).sum();
        while all > MAX_PIXELS || unseen > MAX_HIDDEN {
            let farthest = hidden.pop().and_then(|(_, name)| self.0.remove(&name));
            let Some(held) = farthest else {
                return true;
            };
            all -= held.pixels();
            unseen -= held.pixels();
            held.close();
        }
        false
    }
}

/// The file behind a picture the pages show.
struct File {
    shown: Shown,
    fingerprint: u64,
    /// Its pixels, where its header says so.
    natural: Option<(u32, u32)>,
}

impl File {
    /// The pixels of its bitmap, made for `factor` times the size it is drawn.
    fn pixels(&self, factor: f64) -> f64 {
        let (width, height) = (self.shown.width * factor, self.shown.height * factor);
        let Some(natural) = self.natural else {
            return width * height;
        };
        let (w, h) = decoded_size(natural, width, height).unwrap_or(natural);
        f64::from(w) * f64::from(h)
    }
}

/// How much smaller than drawn the pictures of the pages are decoded so that
/// all of them have room: 1, but for a page full of heavily cropped photos.
fn room_for_all(files: &[File]) -> f64 {
    let mut factor = 1.0;
    for _ in 0..24 {
        if files.iter().map(|f| f.pixels(factor)).sum::<f64>() <= MAX_PIXELS {
            break;
        }
        factor *= 0.7;
    }
    factor
}

#[wasm_bindgen]
impl Engine {
    /// Issue #1179 — the pictures the pages with a canvas have no bitmap for,
    /// or none that is sharp by now, the page in view first, as `{ name, sign,
    /// width, height }`: an empty list on the common path, so the worker asks
    /// after every paint. Which page shows what is read off the display lists,
    /// so ask when the pages are painted.
    pub fn wanted_pictures(&mut self) -> Result<JsValue, JsValue> {
        let pages = self.pages_on_show();
        let media = &self.undo.current().media;
        serde_wasm_bindgen::to_value(&self.image_cache.wanted(&pages, media))
            .map_err(|e| JsValue::from_str(&format!("encode the wanted pictures: {e}")))
    }

    /// The file behind the picture `name` for the browser's decoder, and the
    /// size to decode it at to be drawn at `width x height`: `{ mime, bytes,
    /// width, height }`, the last two 0 for "as it is". `undefined` when
    /// nothing a browser reads stands behind the name (any more).
    pub fn picture_file(&self, name: &str, width: u32, height: u32) -> Result<JsValue, JsValue> {
        let media = &self.undo.current().media;
        let Some((mime, bytes)) = foreign_pictures::browser_file(media, name) else {
            return Ok(JsValue::UNDEFINED);
        };
        let (width, height) = engine::pixel_size(&bytes)
            .and_then(|natural| decoded_size(natural, f64::from(width), f64::from(height)))
            .unwrap_or((0, 0));
        let file = js_sys::Object::new();
        let set = |name: &str, value: JsValue| js_sys::Reflect::set(&file, &name.into(), &value);
        set("mime", mime.into())?;
        /* Straight out of the document: the engine's memory never shrinks. */
        set("bytes", js_sys::Uint8Array::from(&bytes[..]).into())?;
        set("width", width.into())?;
        set("height", height.into())?;
        Ok(file.into())
    }

    /// The bitmap the browser made of the picture a [`Self::wanted_pictures`]
    /// entry names, for being drawn at `width x height` (0: it has all the
    /// pixels of its file). `false`, and the bitmap is closed, when the name
    /// means another picture by now.
    pub fn register_picture(
        &mut self,
        name: String,
        sign: &str,
        width: u32,
        height: u32,
        bitmap: web_sys::ImageBitmap,
    ) -> bool {
        let now = foreign_pictures::file_of(&self.undo.current().media, &name)
            .map(|file| fingerprint(&file.data));
        let Some(sign) = now.filter(|now| format!("{now:016x}") == sign) else {
            bitmap.close();
            return false;
        };
        let made_for = (width > 0).then(|| (f64::from(width), f64::from(height)));
        /* Issue #497 — a page that shows it paints differently now, though its
        display list is the same. */
        for slot in self.page_ctxs.iter_mut().flatten() {
            let names_it = |cmd: &DisplayCmd| {
                matches!(cmd, DisplayCmd::DrawImage { media_key, .. } if *media_key == name)
            };
            if let Some((_, list)) = &slot.painted {
                slot.outdated |= list.cmds.iter().any(names_it);
            }
        }
        self.image_cache.put(name, bitmap, sign, made_for);
        true
    }
}

impl Engine {
    /// The pages with a canvas and what they show, the nearest to the middle
    /// of the view first.
    fn pages_on_show(&self) -> Vec<OnPage> {
        /* The WebGPU painter draws no pictures (issue #1). */
        if self.vello.is_some() {
            return Vec::new();
        }
        let view = &self.lazy_layout;
        let middle = (view.viewport_y + view.viewport_h / 2.0) * self.scale();
        let away = |page: usize| {
            let dims = &self.last_paint_dims;
            let side = |sides: &[f32]| sides.get(page).copied().unwrap_or_default();
            (side(&dims.page_tops) + side(&dims.page_heights) / 2.0 - middle).abs()
        };
        let mut pages: Vec<(f32, OnPage)> = Vec::new();
        for (page, slot) in self.page_ctxs.iter().enumerate() {
            let list = slot.as_ref().and_then(|slot| slot.painted.as_ref());
            if let Some((_, list)) = list {
                let shown = shown_in(&list.cmds);
                pages.push((away(page), OnPage { page, shown }));
            }
        }
        engine::sort::by(&mut pages, |a, b| a.0.total_cmp(&b.0));
        pages.into_iter().map(|(_, page)| page).collect()
    }
}

#[cfg(test)]
#[path = "page_pictures_tests.rs"]
mod tests;
