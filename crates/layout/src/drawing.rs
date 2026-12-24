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

/// What an in-line object's sentinel glyph paints. Pictures and drawings
/// alike stand on the baseline, `x_advance` wide and
/// `inline_object_height` tall.
#[derive(Debug, Clone, PartialEq)]
pub enum InlinePicture {
    /// The `DocumentTree::media` key of a picture (a key no media answers
    /// to paints the placeholder) that fills the box upright and whole.
    Media(String),
    /// Issue #191 — a cropped, turned or mirrored picture. Boxed: rare, and
    /// glyphs are cloned by the million.
    Framed(Box<FramedPicture>),
    Drawing(Arc<DrawingBox>),
}

/// Issue #191 — a picture with the frame it is cropped, turned or mirrored
/// in; an in-line one stands centred in the box its glyph reserves.
#[derive(Debug, Clone, PartialEq)]
pub struct FramedPicture {
    pub media_key: String,
    pub frame: PictureFrame,
}

impl InlinePicture {
    /// The picture `media_key` names, in a frame of `size`.
    pub fn new(media_key: String, size: Size, framing: engine::ImageFraming) -> Self {
        if framing.is_identity() {
            return InlinePicture::Media(media_key);
        }
        InlinePicture::Framed(Box::new(FramedPicture {
            media_key,
            frame: PictureFrame { size, framing },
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

    /// The drawing, when it is one.
    pub fn drawing(&self) -> Option<&Arc<DrawingBox>> {
        match self {
            InlinePicture::Drawing(d) => Some(d),
            InlinePicture::Media(_) | InlinePicture::Framed(_) => None,
        }
    }
}

impl DrawingBox {
    /// Every media key the drawing paints.
    pub fn media_keys(&self) -> impl Iterator<Item = &str> {
        self.items.iter().filter_map(|i| match i {
            DrawingItem::Image(im) => Some(im.media_key.as_str()),
            DrawingItem::Path(_) | DrawingItem::Text(_) => None,
        })
    }

    /// Every text item (font collection, text extraction).
    pub fn texts(&self) -> impl Iterator<Item = &DrawingText> {
        self.items.iter().filter_map(|i| match i {
            DrawingItem::Text(t) => Some(t),
            DrawingItem::Path(_) | DrawingItem::Image(_) => None,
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
