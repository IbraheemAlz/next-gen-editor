//! Issue #935 — the gradient, picture or texture a document has over its page
//! colour ([`engine::PageFill`]), laid out: one drawing for each size of page,
//! painted first on the screen and in a PDF.

use crate::foreign_pictures::move_item;
use crate::shape_layout::ShapeContext;
use engine::drawing::{Drawing, Shape, ShapeFill, ShapeFrame};
use engine::{DocumentTree, PageFill, natural_extent_emu, pixel_size};
use layout::{DrawingBox, DrawingItem, PageBox, Size, Transform};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Pictures side by side on one page, at the most. One so small that a page
/// takes more of them is not drawn: the page keeps its plain colour.
const MAX_TILES: usize = 2_000;

/// Give each of `pages` what `doc` has over its page colour.
pub(crate) fn lay_under(pages: &mut [PageBox], doc: &DocumentTree, shapes: &ShapeContext<'_>) {
    let fill = doc.settings.shown_page_fill();
    let mut made: Vec<(Size, Option<Arc<DrawingBox>>)> = Vec::new();
    for page in pages {
        page.decor.fill = fill.and_then(|fill| {
            if let Some((_, drawing)) = made.iter().find(|(size, _)| *size == page.size) {
                return drawing.clone();
            }
            let drawing = drawing(fill, page.size, doc, shapes).map(Arc::new);
            made.push((page.size, drawing.clone()));
            drawing
        });
    }
}

fn drawing(
    fill: &PageFill,
    page: Size,
    doc: &DocumentTree,
    shapes: &ShapeContext<'_>,
) -> Option<DrawingBox> {
    let painted = |(width_emu, height_emu): (i64, i64)| {
        let shape = Shape {
            frame: ShapeFrame {
                width_emu,
                height_emu,
                ..Default::default()
            },
            fill: fill.paint.clone(),
            ..Default::default()
        };
        let drawing = Drawing {
            width_emu,
            height_emu,
            shapes: vec![shape],
            ..Default::default()
        };
        shapes.drawing(&drawing, width_emu, height_emu)
    };
    let key = match &fill.paint {
        ShapeFill::None => return None,
        ShapeFill::Picture { key, .. } if fill.tiled => key,
        _ => return Some(painted(shapes.emu(page))),
    };
    let file = &doc.media.get(key)?.data;
    let (width, height) = pixel_size(file)?;
    let (width, height) = natural_extent_emu(file, width, height);
    /* On whole pixels: between two that share one the page would shine through
    as a line. */
    let whole = |emu: i64| (engine::emu_to_pt(emu) * shapes.scale).round().max(1.0);
    let step = Size {
        width: whole(width),
        height: whole(height),
    };
    let one = painted(shapes.emu(step));
    let across = (page.width / step.width).ceil() as usize;
    let down = (page.height / step.height).ceil() as usize;
    if across.checked_mul(down).is_none_or(|n| n > MAX_TILES) {
        return None;
    }
    let mut items = vec![DrawingItem::Clip([0.0, 0.0, page.width, page.height])];
    for row in 0..down {
        for column in 0..across {
            let to = Transform::translate(column as f32 * step.width, row as f32 * step.height);
            items.extend(one.items.iter().cloned().map(|mut item| {
                move_item(&mut item, to);
                item
            }));
        }
    }
    items.push(DrawingItem::Unclip);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (one.key, across, down).hash(&mut h);
    (page.width.to_bits(), page.height.to_bits()).hash(&mut h);
    Some(DrawingBox {
        size: page,
        items,
        key: h.finish(),
        live: None,
    })
}
