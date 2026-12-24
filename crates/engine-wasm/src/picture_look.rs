//! Issue #1338 — a picture as its file shows it (`engine::InlineObject::look`):
//! with a border, with something behind it, cut to a shape. Such a picture
//! paints as a drawing, so page and PDF show the same; its media key, its
//! frame and its turn stay the picture's.

use crate::shape_layout::ShapeContext;
use engine::ImageFraming;
use engine::drawing::{Shape, ShapeFill, ShapeFrame};
use layout::shape::paint_shape;
use layout::{DrawingBox, DrawingItem, InlinePicture, Size};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

impl ShapeContext<'_> {
    /// The picture `key` in a frame of `size`, shown in `look`.
    pub fn shown_picture(
        &self,
        key: &str,
        size: Size,
        framing: ImageFraming,
        look: Option<&Shape>,
    ) -> InlinePicture {
        let key = key.to_string();
        let Some(look) = look else {
            /* Issue #1082 — a format no browser decodes. */
            return match self.picture(&key, size, &framing) {
                Some(drawn) => InlinePicture::drawn(key, size, framing, drawn),
                None => InlinePicture::new(key, size, framing),
            };
        };
        let drawn = Arc::new(self.framed(&key, size, &framing, look));
        /* The drawing holds what the crop leaves; the painter turns it. */
        let framing = ImageFraming {
            crop: Default::default(),
            washout: false,
            ..framing
        };
        InlinePicture::drawn(key, size, framing, drawn)
    }

    /// What lies behind the picture, the picture, its border.
    fn framed(&self, key: &str, size: Size, framing: &ImageFraming, look: &Shape) -> DrawingBox {
        let (width_emu, height_emu) = self.emu(size);
        let of = |fill: ShapeFill| Shape {
            frame: ShapeFrame {
                width_emu,
                height_emu,
                ..Default::default()
            },
            geometry: look.geometry.clone(),
            fill,
            ..Default::default()
        };
        let mut items = paint_shape(&of(look.fill.clone()), self.px()).items;
        let picture = of(ShapeFill::Picture {
            key: key.to_string(),
            crop: framing.crop,
        });
        for mut item in paint_shape(&picture, self.px()).items {
            if let DrawingItem::Image(im) = &mut item {
                im.washout = framing.washout;
                if let Some(drawn) = self.grouped_picture(im) {
                    items.extend(drawn);
                    continue;
                }
            }
            items.push(item);
        }
        /* Word draws it around the picture, not over its edge (measured:
        40 pt and a border of 12 pt are 64 pt from edge to edge). */
        if let Some(line) = &look.line {
            let mut border = of(ShapeFill::None);
            let by = line.width_emu.max(0);
            border.frame.x_emu -= by / 2;
            border.frame.y_emu -= by / 2;
            border.frame.width_emu += by;
            border.frame.height_emu += by;
            border.line = Some(line.clone());
            items.extend(paint_shape(&border, self.px()).items);
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (look, key, width_emu, height_emu, framing.crop).hash(&mut h);
        (framing.washout, self.scale.to_bits(), items.len()).hash(&mut h);
        DrawingBox {
            size,
            items,
            key: h.finish(),
            live: None,
        }
    }
}

#[cfg(all(test, feature = "fuzz-native", not(target_arch = "wasm32")))]
#[path = "picture_look_tests.rs"]
mod tests;
