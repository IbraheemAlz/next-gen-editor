//! Issue #1082 — the pictures of a document that no browser decodes. The
//! worker makes bitmaps with the browser's own decoders; a file they do not
//! know was a grey box without a word. What a picture is painted from is
//! decided here, once: from the file itself, from a copy the browser reads
//! (TIFF), or from a drawing: a metafile that has been played, else a light
//! frame that names the format. The drawing is made while the paragraph is laid
//! out, so every painter and the PDF export show the same. The document keeps
//! the file as it came.

use crate::shape_layout::ShapeContext;
use engine::{ImageBlob, ImageFraming, InlineObject};
use format_pdf::{ImageSkipReason, PdfWarning};
use layout::metafile::{self, Metafile};
use layout::{DrawingBox, DrawingImage, DrawingItem, Size, Transform};
use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// The pictures of a document (`DocumentTree::media`).
pub(crate) type Media = HashMap<String, ImageBlob>;

/// What a picture is painted from.
enum Source {
    /// A bitmap the browser makes of the file.
    Bitmap,
    /// … of a PNG copy.
    Converted,
    /// What a metafile draws; the bitmaps in it are pictures of their own
    /// (`metafile::bitmap_key`).
    Played(Arc<Metafile>),
    /// Nothing: a frame with the name of the format stands for it.
    Named(&'static str),
}

fn source(blob: &ImageBlob) -> Source {
    let kind = engine::media::image_type(&blob.data, &blob.content_type);
    match kind {
        Some("image/tiff") if format_pdf::reads_tiff(&blob.data) => Source::Converted,
        Some("image/x-emf" | "image/x-wmf") if let Some(m) = metafile::played(&blob.data) => {
            Source::Played(m)
        }
        Some("image/tiff" | "image/x-emf" | "image/x-wmf" | "image/x-pict" | "image/svg+xml") => {
            Source::Named(engine::media::format_name(kind))
        }
        _ => Source::Bitmap,
    }
}

/// The names of the bitmaps the picture `key` is painted with: its own, or
/// those a metafile holds.
pub(crate) fn bitmaps(key: &str, blob: &ImageBlob) -> Vec<String> {
    /* The parts of a pasted chart travel among the pictures (#968). A picture
    whose file ending says nothing is `application/octet-stream` (#1242). */
    if blob.content_type.starts_with("application/vnd.") {
        return Vec::new();
    }
    match source(blob) {
        Source::Bitmap | Source::Converted => vec![key.to_string()],
        Source::Played(m) => (0..m.bitmaps())
            .map(|number| metafile::bitmap_key(key, number))
            .collect(),
        Source::Named(_) => Vec::new(),
    }
}

/// Whether the page shows only a part of the drawing `blob` is: there is more
/// in it than is kept of one picture (`Metafile::cut_short`).
pub(crate) fn is_cut_short(blob: &ImageBlob) -> bool {
    matches!(source(blob), Source::Played(m) if m.cut_short)
}

/// The file behind a name of [`bitmaps`].
pub(crate) fn file_of<'a>(media: &'a Media, name: &str) -> Option<&'a ImageBlob> {
    let own = media.get(name);
    own.or_else(|| Some(metafile::held_bitmap(media, name)?.0))
}

/// The type and the bytes the browser decodes for a name of [`bitmaps`];
/// `None` where it could only fail.
pub(crate) fn browser_file<'a>(media: &'a Media, name: &str) -> Option<(String, Cow<'a, [u8]>)> {
    let Some(blob) = media.get(name) else {
        let file = metafile::bitmap_file(media, name)?;
        let kind = engine::media::image_type(&file, "image/png")?;
        return Some((kind.to_string(), file.into()));
    };
    let as_it_is = || (blob.content_type.clone(), engine::stored_pixels(&blob.data));
    match source(blob) {
        /* Issue #1097 — decoded as stored: a photo's turn is in the document,
        not in the browser. */
        Source::Bitmap => Some(as_it_is()),
        /* A file that breaks off is reported by the browser like any other. */
        Source::Converted => Some(match format_pdf::tiff_as_png(&blob.data) {
            Some(png) => ("image/png".to_string(), png.into()),
            None => as_it_is(),
        }),
        Source::Played(_) | Source::Named(_) => None,
    }
}

/// Mix into a layout key what the pictures of `obj` are drawn from: a key of
/// [`Media`] says nothing about the file behind it. Nothing is mixed in for an
/// object without such a picture.
pub(crate) fn hash_drawn(obj: &InlineObject, media: Option<&Media>, state: &mut impl Hasher) {
    let Some(media) = media else {
        return;
    };
    let in_drawing = obj.drawing.as_deref().into_iter();
    let keys = in_drawing
        .flat_map(|d| d.media_keys())
        .chain(obj.kind.image_media_key());
    for blob in keys.filter_map(|key| media.get(key)) {
        if !matches!(source(blob), Source::Bitmap | Source::Converted) {
            0x1082_u16.hash(state);
            engine::media::media_fingerprint(&blob.data).hash(state);
        }
    }
}

/// Which of the pictures an export painted as drawings (`drawn`, media keys)
/// it only named: what its report says is missing.
pub(crate) fn named(drawn: &[String], media: &Media) -> Vec<PdfWarning> {
    drawn
        .iter()
        .filter_map(|key| match source(media.get(key)?) {
            Source::Named(format) => Some(PdfWarning::ImageSkipped {
                rel_id: key.clone(),
                reason: ImageSkipReason::UnsupportedFormat { format },
            }),
            _ => None,
        })
        .collect()
}

impl ShapeContext<'_> {
    /// What paints for the picture `key` in a frame of `size` that shows
    /// the crop of `framing`, as `layout::FramedPicture::drawn` wants it; `None`
    /// for a picture that has a bitmap.
    pub fn picture(
        &self,
        key: &str,
        size: Size,
        framing: &ImageFraming,
    ) -> Option<Arc<DrawingBox>> {
        let from = source(self.sctx.media?.get(key)?);
        let (Source::Played(_) | Source::Named(_)) = &from else {
            return None;
        };
        let [dx, dy, width, height] = layout::whole_picture(size, &framing.crop)?;
        let whole = Size { width, height };
        let format = match from {
            Source::Played(file) => {
                let fonts = self.fonts;
                let look = (self.scale, framing.washout);
                return Some(crate::played_metafile::drawing(
                    &file, key, whole, look, fonts,
                ));
            }
            Source::Named(format) => format,
            _ => return None,
        };
        let label = format!("Picture in the format {format}");
        let mut items = Vec::new();
        self.placeholder(&[label.as_str(), format], self.emu(size), &mut items);
        /* The frame and its words stand in what the crop leaves. */
        for item in &mut items {
            move_item(item, Transform::translate(-dx, -dy));
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (label, size.width.to_bits(), size.height.to_bits()).hash(&mut h);
        (dx.to_bits(), dy.to_bits()).hash(&mut h);
        Some(Arc::new(DrawingBox {
            size: whole,
            items,
            key: h.finish(),
            live: None,
        }))
    }

    /// The items of a picture inside a group, when it has no bitmap.
    pub fn grouped_picture(&self, im: &DrawingImage) -> Option<Vec<DrawingItem>> {
        let [x0, y0, x1, y1] = im.rect;
        let size = Size {
            width: x1 - x0,
            height: y1 - y0,
        };
        let framing = ImageFraming {
            crop: im.crop,
            washout: im.washout,
            ..Default::default()
        };
        let mut items = self.picture(&im.media_key, size, &framing)?.items.clone();
        let [dx, dy, _, _] = layout::whole_picture(size, &im.crop)?;
        let place = Transform::translate(x0 + dx, y0 + dy).then(im.transform);
        for item in &mut items {
            move_item(item, place);
        }
        Some(items)
    }
}

/// Paint `item` where `t` takes it.
pub(crate) fn move_item(item: &mut DrawingItem, t: Transform) {
    match item {
        DrawingItem::Path(p) | DrawingItem::ClipPath(p) => {
            let p = std::sync::Arc::make_mut(p);
            p.transform = p.transform.then(t);
        }
        DrawingItem::Shadow(fills) => {
            for p in fills.iter_mut().map(std::sync::Arc::make_mut) {
                p.transform = p.transform.then(t);
            }
        }
        DrawingItem::Image(im) => im.transform = im.transform.then(t),
        DrawingItem::Text(text) => text.transform = text.transform.then(t),
        DrawingItem::Rule(rect, color) => {
            let mut path = layout::rule_path(*rect, *color);
            path.transform = t;
            *item = DrawingItem::Path(std::sync::Arc::new(path));
        }
        /* The box around a turned one. */
        DrawingItem::Clip(rect) => *rect = t.map_rect(*rect),
        DrawingItem::Unclip => {}
    }
}

#[cfg(test)]
#[path = "foreign_picture_tests.rs"]
pub(crate) mod tests;
