//! Issue #856 — a laid-out drawing: what a shape, a group, SmartArt or a
//! chart paints, in a box of its own.
//!
//! Whoever knows the model (engine-wasm) lowers it to a [`DrawingBox`] once,
//! while its paragraph is laid out: paths, pictures and laid-out text in
//! paint order, in px relative to the drawing's top-left corner. Everything
//! downstream only PLACES the box — at its glyph
//! ([`InlinePicture::Drawing`]) or where its float landed
//! ([`crate::FloatBox::drawing`]) — and both painters (`render::scene`,
//! `format-pdf`) walk the same items.
//!
//! A drawing reserves [`DrawingBox::size`]; its paint may reach outside it (a
//! turned shape, a callout's tail, half a line's width), exactly as in Word.

use crate::boxes::{LayoutBlock, PictureFrame, Size};
use crate::vector::{PathItem, Transform};
use std::sync::Arc;

/// One drawing, ready to paint. See the module docs.
#[derive(Debug, Clone)]
pub struct DrawingBox {
    pub size: Size,
    /// In paint order: a later item covers an earlier one.
    pub items: Vec<DrawingItem>,
    /// A hash of everything that decided `items`. It stands in for them in
    /// equality (laid-out text has none of its own): two drawings of one key
    /// and size paint the same.
    pub key: u64,
    /// Issue #1006 — what it is laid out from, where a text in it has fields:
    /// each page shows its own values.
    pub live: Option<LiveDrawing>,
}

/// The model of a [`DrawingBox`], shared with the document.
#[derive(Debug, Clone)]
pub struct LiveDrawing {
    pub drawing: Arc<engine::drawing::Drawing>,
    pub width_emu: i64,
    pub height_emu: i64,
}

impl PartialEq for DrawingBox {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.size == other.size
    }
}

/// One painted thing of a [`DrawingBox`].
#[derive(Debug, Clone)]
pub enum DrawingItem {
    /// Shared with the display list, which holds a page's items for as long
    /// as the page is on screen.
    Path(Arc<PathItem>),
    Image(DrawingImage),
    Text(DrawingText),
    /// Issue #1082 — what follows shows only inside `[x0, y0, x1, y1]`, up to
    /// the [`Self::Unclip`] that belongs to it. Whoever builds a drawing pairs
    /// them.
    Clip([f32; 4]),
    /// Issue #869 — the same for the inside of an outline: where a picture is
    /// cut to a shape. The item's paints say nothing.
    ClipPath(Arc<PathItem>),
    Unclip,
    /// Issue #942 — a shadow: fills of one colour, the largest first, whose
    /// transparencies add up to its soft edge.
    Shadow(Vec<Arc<PathItem>>),
    /// Issue #1372 — a line with square ends on `[x, y, width, height]`. On a
    /// screen it covers whole pixels ([`crate::BorderUnits::line`]) like the
    /// lines of a table; elsewhere it is its [`rule_path`].
    Rule([f32; 4], [u8; 4]),
}

/// A [`DrawingItem::Rule`] as the path it covers.
pub fn rule_path([x, y, w, h]: [f32; 4], color: [u8; 4]) -> PathItem {
    PathItem::filled(crate::VectorPath::rect(x, y, w, h), color)
}

/// A picture inside a drawing (`<pic:pic>` in a group).
#[derive(Debug, Clone, PartialEq)]
pub struct DrawingImage {
    /// The `DocumentTree::media` key of its bytes.
    pub media_key: String,
    /// `[x0, y0, x1, y1]` before [`Self::transform`], which also turns and
    /// mirrors it.
    pub rect: [f32; 4],
    pub crop: engine::ImageCrop,
    pub transform: Transform,
    /// Word's washout ([`engine::washed_out`]).
    pub washout: bool,
}

/// Laid-out text inside a drawing: a label, the text of a grouped shape.
#[derive(Debug, Clone)]
pub struct DrawingText {
    /// Stacked like a cell's content, origins relative to the text's own
    /// top-left corner.
    pub blocks: Vec<LayoutBlock>,
    /// The source text of the paragraphs in `blocks`, by their
    /// `source_paragraph_id` — an index into THIS list, not the document's:
    /// what a reader copies out of an exported PDF.
    pub texts: Vec<String>,
    /// Maps that corner's space to the drawing's.
    pub transform: Transform,
}

/// What an in-line object's sentinel glyph paints
/// ([`crate::PositionedGlyph::picture_frame_at`] is the place).
#[derive(Debug, Clone, PartialEq)]
pub enum InlinePicture {
    /// The `DocumentTree::media` key of a picture (a key no media answers
    /// to paints the placeholder) that fills the box upright and whole.
    Media(String),
    /// Issue #191 — a cropped, turned or mirrored picture, or (issue #1276) one
    /// that takes room past its frame. Boxed: rare, and glyphs are cloned by
    /// the million.
    Framed(Box<FramedPicture>),
    Drawing(Arc<DrawingBox>),
}

/// Issue #191 — a picture with the frame it is cropped, turned or mirrored
/// in.
#[derive(Debug, Clone, PartialEq)]
pub struct FramedPicture {
    pub media_key: String,
    pub frame: PictureFrame,
    /// Issue #1082 — what paints in place of the file's pixels where the file
    /// is in a format nobody decodes: a metafile played, or a frame that names
    /// the format. As large as the WHOLE picture is in this frame
    /// ([`whole_picture`]); the painters place, cut and turn it as they do a
    /// bitmap.
    pub drawn: Option<Arc<DrawingBox>>,
}

/// Issue #1082 — where the whole picture lies in a frame of `size` that shows
/// a crop of it, `[x, y, width, height]` from the frame's corner. `None` when
/// the crop leaves nothing to paint.
pub fn whole_picture(size: Size, crop: &engine::ImageCrop) -> Option<[f32; 4]> {
    let [x, y, w, h] = crop.picture_rect()?;
    let (across, down) = (f64::from(size.width), f64::from(size.height));
    Some([x * across, y * down, w * across, h * down].map(|v| v as f32))
}

impl InlinePicture {
    /// The picture `media_key` names, in a frame of `size`.
    pub fn new(media_key: String, size: Size, framing: engine::ImageFraming) -> Self {
        if framing.is_identity() {
            return InlinePicture::Media(media_key);
        }
        Self::framed(media_key, size, framing, None)
    }

    /// The same picture in a room of the line that is not its frame.
    pub fn with_frame(self, size: Size) -> Self {
        match self {
            InlinePicture::Media(key) => Self::framed(key, size, Default::default(), None),
            framed => framed,
        }
    }

    /// [`Self::new`] for a picture that paints as `drawn`.
    pub fn drawn(
        media_key: String,
        size: Size,
        framing: engine::ImageFraming,
        drawn: Arc<DrawingBox>,
    ) -> Self {
        Self::framed(media_key, size, framing, Some(drawn))
    }

    fn framed(
        media_key: String,
        size: Size,
        framing: engine::ImageFraming,
        drawn: Option<Arc<DrawingBox>>,
    ) -> Self {
        InlinePicture::Framed(Box::new(FramedPicture {
            media_key,
            frame: PictureFrame { size, framing },
            drawn,
        }))
    }

    /// The media key of a picture; `None` for a drawing.
    pub fn media_key(&self) -> Option<&str> {
        match self {
            InlinePicture::Media(key) => Some(key),
            InlinePicture::Framed(p) => Some(&p.media_key),
            InlinePicture::Drawing(_) => None,
        }
    }

    /// A picture's crop, rotation and flips (a drawing's are in its paths).
    pub fn framing(&self) -> engine::ImageFraming {
        match self {
            InlinePicture::Framed(p) => p.frame.framing,
            InlinePicture::Media(_) | InlinePicture::Drawing(_) => Default::default(),
        }
    }

    /// The drawing that paints, when no bitmap does.
    pub fn drawing(&self) -> Option<&Arc<DrawingBox>> {
        match self {
            InlinePicture::Drawing(d) => Some(d),
            InlinePicture::Framed(p) => p.drawn.as_ref(),
            InlinePicture::Media(_) => None,
        }
    }
}

impl DrawingBox {
    /// Every picture the drawing paints.
    pub fn images(&self) -> impl Iterator<Item = &DrawingImage> {
        self.items.iter().filter_map(|i| match i {
            DrawingItem::Image(im) => Some(im),
            _ => None,
        })
    }

    /// Every text item (font collection, text extraction).
    pub fn texts(&self) -> impl Iterator<Item = &DrawingText> {
        self.items.iter().filter_map(|i| match i {
            DrawingItem::Text(t) => Some(t),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Glyphs are cloned by the million: a drawing rides in the space the
    /// picture's key already took.
    #[test]
    fn an_inline_picture_costs_a_glyph_nothing() {
        assert_eq!(
            std::mem::size_of::<Option<InlinePicture>>(),
            std::mem::size_of::<Option<String>>()
        );
    }

    #[test]
    fn a_drawing_is_equal_by_its_key_and_size() {
        let d = |key: u64, width: f32| DrawingBox {
            size: Size { width, height: 5.0 },
            items: Vec::new(),
            key,
            live: None,
        };
        assert_eq!(d(1, 10.0), d(1, 10.0));
        assert_ne!(d(1, 10.0), d(2, 10.0));
        assert_ne!(d(1, 10.0), d(1, 11.0));
    }
}
