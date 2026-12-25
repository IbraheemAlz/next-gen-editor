//! Backend-agnostic display list + page scene builder
//! (PHASE_3_RENDER_RTL.md §9.1).
//!
//! Layout produces the hierarchical box tree ([`layout::PageBox`]);
//! [`build_page_scene`] walks `PageBox` → `ParagraphBox` → `LineBox` →
//! `VisualRun`, accumulating parent-relative origins into absolute positions,
//! and lowers it to a linear [`DisplayList`] any backend interprets. `kurbo`
//! is the geometry vocabulary, `peniko` the paint vocabulary.

use crate::text_lines::TextLines;
use kurbo::{Affine, Point, Rect};
use layout::letter_paint::{self, LetterInk};
use layout::{
    BorderUnits, CheckBoxShape, DrawingBox, DrawingItem, FloatLayer, InlinePicture, LayoutBlock,
    Mark, MarkSheet, NoteBand, PageBox, ParagraphBox, PathItem, PatternBudget, TableBox,
    VectorPaint,
};
use peniko::{Brush, Color};
use std::sync::Arc;

/// Font identifier — a key into the engine's font map.
pub type FontId = String;

/// A solid paint. Wraps a `peniko::Brush`; batch 1 only ever uses `Solid`.
#[derive(Debug, Clone, PartialEq)]
pub struct Paint {
    pub brush: Brush,
}

impl Paint {
    pub fn solid(color: Color) -> Self {
        Self {
            brush: Brush::Solid(color),
        }
    }

    /// The `[r, g, b, a]` channels of a solid paint (`None` for any other
    /// brush). Lets a caller inspect a display list without naming
    /// `peniko`.
    pub fn solid_rgba8(&self) -> Option<[u8; 4]> {
        match &self.brush {
            Brush::Solid(color) => {
                let [r, g, b, a] = color.components;
                let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                Some([q(r), q(g), q(b), q(a)])
            }
            _ => None,
        }
    }
}

/// One positioned glyph in a run. `x`/`y` is the baseline pen position; the
/// backend adds the rasterized glyph's bearing. On a screen `y` is a whole
/// pixel row (issue #1213), but for turned text and inside a formula.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunGlyph {
    pub glyph_id: u16,
    pub x: f64,
    pub y: f64,
}

/// A run of glyphs sharing one font, pixel size, and paint.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphRun {
    pub font: FontId,
    pub px_size: f32,
    pub paint: Paint,
    pub glyphs: Vec<RunGlyph>,
    /// Render with synthetic bold / italic — no real face variant exists
    /// (Backlog #1).
    pub faux_bold: bool,
    pub faux_italic: bool,
    /// Issue #855 — `<w:w>`: the glyphs' horizontal scale about their pen
    /// positions, 1 for their own width.
    pub x_scale: f32,
    /// Issue #858 — the glyphs stand inside each other's boxes, as in a
    /// formula (a root's degree, a limit, an accent): the outlines are
    /// filled. `put_image_data` replaces every pixel of a glyph's box, so a
    /// mask would wipe the ink the formula already has there.
    pub overlaps: bool,
    /// Issue #1208 — only the contour of the glyphs is drawn, a line this wide.
    pub contour: Option<f64>,
}

/// One backend-agnostic drawing command.
#[derive(Debug, Clone, PartialEq)]
pub enum DisplayCmd {
    FillRect {
        rect: Rect,
        paint: Paint,
    },
    StrokeRect {
        rect: Rect,
        paint: Paint,
        width: f64,
    },
    DrawGlyphRun(GlyphRun),
    /// Phase 7 — paint an inline image at `rect`. Issue #224 —
    /// `media_key` (renamed from `rel_id`; internal, no wire impact) is
    /// the `DocumentTree::media` key the engine stashed for the image;
    /// the backend looks the decoded bitmap up via its image-cache
    /// callback and falls back to a placeholder rectangle on miss
    /// (image bytes not yet decoded, or the key resolved nothing).
    ///
    /// Issue #191 — `crop` is the picture's crop rectangle: the window it
    /// leaves ([`engine::ImageCrop::window`]) fills `rect`, or — with a
    /// negative (padding) edge — part of it. A turned or mirrored picture
    /// is the same command inside a [`Self::PushTransform`] about the
    /// rect's centre ([`push_picture`]).
    DrawImage {
        rect: Rect,
        media_key: String,
        crop: engine::ImageCrop,
        /// Issue #934 — in Word's washout: every pixel is
        /// [`engine::washed_out`], and covers what it covered.
        washout: bool,
    },
    /// Issue #856 — one path of a drawing: filled, then stroked, with its
    /// own transform and the drawing's top-left corner at `at`. What its
    /// numbers mean to a painter is [`crate::path`]. Culled by
    /// [`crate::path::painted_rect`] where a back end culls at all.
    DrawPath {
        item: Arc<PathItem>,
        at: Point,
    },
    /// UI-polish sprint — paint one page "card" (Google Docs / Word
    /// print-layout look): a white rectangle floating over the gray
    /// desk background with a soft drop shadow underneath. Backends
    /// route this through their native shadow primitive
    /// (`ctx.shadow*` on Canvas2D); the standalone command keeps
    /// the renderer free of paint-state side effects that a plain
    /// `FillRect` would leak to subsequent draws.
    ///
    /// Issue #860 — `color` is the paper: the document's page colour, white
    /// without one.
    DrawPageCard {
        rect: Rect,
        color: Color,
    },
    PushClip {
        rect: Rect,
    },
    /// Issue #869 — the same for the inside of a path, placed like the one of
    /// a [`Self::DrawPath`]; closed by a [`Self::PopClip`] too.
    PushClipPath {
        item: Arc<PathItem>,
        at: Point,
    },
    PopClip,
    PushTransform(Affine),
    PopTransform,
}

/// An ordered list of drawing commands — the renderer's sole input.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DisplayList {
    pub cmds: Vec<DisplayCmd>,
    /// Issue #1020 — where a page is drawn more simply than it asks for.
    pub degraded: Vec<layout::LayoutDegradation>,
}

/* Page chrome colours — fixed in the PoC; configurable in a later batch. */
fn page_color() -> Color {
    Color::from_rgba8(0xff, 0xff, 0xff, 0xff)
}
fn border_color() -> Color {
    Color::from_rgba8(0xcc, 0xcc, 0xcc, 0xff)
}

/// Google Docs / Word print-layout "desk" colour the white pages float
/// over. The backend clears the entire canvas to this before walking
/// the display list so inter-page gaps show through naturally.
pub fn desk_background_color() -> Color {
    Color::from_rgba8(0xe8, 0xea, 0xed, 0xff)
}

/// Lower a laid-out [`PageBox`] into a [`DisplayList`].
///
/// Pure traversal — layout already owns every coordinate. Emits a white page
/// fill and a 1px border inset 0.5px, then walks `PageBox` → `ParagraphBox` →
/// `LineBox` → `VisualRun`. Each level's `origin` is parent-relative, so the
/// accumulated origin reaches absolute glyph positions; font size and colour
/// come from each run's `attrs` (no `PaintConfig` side channel).
pub fn build_page_scene(page: &PageBox) -> DisplayList {
    build_document_scene(std::slice::from_ref(page), 0.0)
}

/// Phase 6c multi-canvas refactor — emit one page's scene with its
/// origin at `(0, 0)` in the target canvas. Used by the per-page
/// canvas architecture: each `<canvas>` element gets exactly one page
/// painted into it, so `page_top` accumulation is unnecessary and
/// hit-testing routes through `page_index + local_coords`.
pub fn build_single_page_scene(page: &PageBox) -> DisplayList {
    build_document_scene(std::slice::from_ref(page), 0.0)
}

/// Vertical gap between consecutive pages, in layout points at `scale = 1`.
/// `48 pt` × `4/3 screen-DPI scale` ≈ 64 CSS px between pages — wide
/// enough that desk-grey clearly separates one A4 sheet from the next
/// and the eye reads them as physically distinct cards. The renderer
/// multiplies by `scale` at the call site, so the gap grows / shrinks
/// with the document zoom.
pub const PAGE_GAP_PT: f32 = 48.0;

/// Phase 6 — lower a paginated document (one or more `PageBox`es) into a
/// single `DisplayList`. Pages stack vertically with `gap` pt of empty
/// space between them; absolute Y inside a page = `page_top + content_y`.
pub fn build_document_scene(pages: &[PageBox], gap: f32) -> DisplayList {
    build_marked_scene(pages, gap, &[])
}

/// Issue #1261 — [`build_document_scene`] with the formatting marks of each
/// page (`marks[i]` for `pages[i]`; a page without a sheet shows none).
pub fn build_marked_scene<'a>(
    pages: &'a [PageBox],
    gap: f32,
    marks: &'a [MarkSheet<'a>],
) -> DisplayList {
    let mut cmds: Vec<DisplayCmd> = Vec::new();
    let mut degraded = Vec::new();
    let mut top = 0.0_f32;
    for (index, page) in pages.iter().enumerate() {
        let w = page.size.width as f64;
        let h = page.size.height as f64;
        let t = top as f64;
        /* UI polish — one "page card" per `PageBox`: the backend draws
        the white fill with a soft drop shadow underneath, giving the
        Google Docs / Word print-layout look (distinct sheets floating
        on the gray desk). No explicit border — the shadow does the
        edge separation work. */
        cmds.push(DisplayCmd::DrawPageCard {
            rect: Rect::new(0.0, t, w, t + h),
            color: match page.decor.background {
                Some([r, g, b]) => Color::from_rgba8(r, g, b, 0xff),
                None => page_color(),
            },
        });
        /* Avoid unused-function lints — both helpers are kept available
        for callers that want the legacy chrome (e.g. PDF preview thumbs
        that don't want a shadow). */
        let _ = border_color();

        let content_x = page.margins.left;
        let content_y = top + page.margins.top;
        /* Issue #647 — border widths scale with the page (zoom × device
        pixel ratio), like the text beside them. */
        let patterns = PatternBudget::page();
        let units = BorderUnits::screen(page.scale)
            .within(&patterns)
            .with_marks(marks.get(index));
        let paint_floats = |layer: FloatLayer, cmds: &mut Vec<DisplayCmd>| {
            paint_layer(&page.floats, layer, (0.0, top), units, cmds);
        };

        /* Issue #935 — what the document has over its page colour. */
        if let Some(fill) = page.decor.fill.as_deref() {
            paint_drawing(fill, 0.0, top, units, &mut cmds);
        }
        /* Issue #1009 — the header and the footer whole, then the body:
        `FloatLayer`. */
        paint_floats(FloatLayer::BandBehind, &mut cmds);
        /* Issue #328 — a `w:zOrder="back"` page border sits under every
        band and body glyph. */
        if let Some(b) = page.decor.borders.as_ref().filter(|b| b.behind) {
            paint_page_borders(b, top, units, &mut cmds);
        }

        /* Phase 6 — the bands painted before the body so a wide header
        doesn't sit on top of body text. Phase 3 (#39): band placement comes
        from `PageBox::header_band_top()` — the document's real
        `<w:pgMar w:header>` offset, shared with engine-wasm's story
        hit-testing so paint and caret geometry cannot diverge. */
        let host = Host::default();
        let bands = [
            (page.header.as_ref(), page.header_band_top()),
            (page.footer.as_ref(), page.footer_band_top()),
        ];
        for (band, band_top) in bands {
            let Some(hf) = band else { continue };
            let y = top + band_top;
            /* Issue #72 — bands are block lists now; `paint_blocks`
            dispatches tables through the same painter the body uses. */
            paint_blocks(&hf.blocks, content_x, y, host, units, &mut cmds);
        }
        paint_floats(FloatLayer::BandFront, &mut cmds);

        paint_floats(FloatLayer::BodyBehind, &mut cmds);
        paint_blocks(&page.blocks, content_x, content_y, host, units, &mut cmds);
        /* Issue #460 — `<w:cols w:sep>`: a line down the middle of every
        gap between columns, over each column region's height (the
        paginator stamps the regions; PDF paints the same rules). */
        let rule_w = layout::COLUMN_RULE_WIDTH * page.scale;
        for region in &page.decor.columns {
            for (x, y0, y1) in region.separator_rules() {
                let at = [content_x + x - rule_w / 2.0, content_y + y0];
                let line = [at[0], at[1], rule_w, y1 - y0];
                push_line(line, [0, 0, 0, 0xff], units, &mut cmds);
            }
        }
        /* Issue #328 — line numbers (page-relative gutter runs). */
        for n in &page.decor.line_numbers {
            paint_line(&n.line, (0.0, top), as_it_is, units, &mut cmds);
        }
        /* Issue #47 — the bars beside changed lines. */
        let changed = page.change_bars();
        for &(x, y, w, h) in &changed.bars {
            push_line([x, top + y, w, h], changed.color, units, &mut cmds);
        }

        /* Issue #80 — note bands. The paginator owns placement
        (`NoteBand::y`, page-relative) and already reserved the heights,
        so entries always fit; the endnote band trails the body, the
        footnote band sits at the page bottom (or beneath the text).
        Each opens with its separator (issue #928): a line 2 inches long
        for a fresh band, as wide as the text when the band continues a
        note cut on the previous page. */
        for notes in [&page.endnotes, &page.footnotes] {
            paint_note_band(notes, page, top, content_x, host, units, &mut cmds);
        }

        /* Issue #69 — what floats in front of the body closes the page, over
        the text and the footnotes. */
        paint_floats(FloatLayer::BodyFront, &mut cmds);
        /* Issue #328 — the default (`front`) page border closes the
        page, over the text. */
        if let Some(b) = page.decor.borders.as_ref().filter(|b| !b.behind) {
            paint_page_borders(b, top, units, &mut cmds);
        }

        if patterns.ran_out() {
            degraded.push(layout::LayoutDegradation {
                reason: layout::DegradeReason::BorderPatternCapped,
                page: index as u32,
            });
        }
        top += page.size.height + gap;
    }
    DisplayList { cmds, degraded }
}

/// Issue #80 — paint one note band: separator rule + every entry's
/// blocks through the body's own block painter.
fn paint_note_band(
    band: &NoteBand,
    page: &PageBox,
    page_top: f32,
    content_x: f32,
    host: Host,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    let band_top = page_top + band.y;
    for (x, y, w, h) in band.separator_rules(page) {
        let color = [0x55, 0x55, 0x55, 0xff];
        push_line([x, page_top + y, w, h], color, units, cmds);
    }
    /* Issue #722 — the lines between columns of notes. */
    for (x, y, w, h) in band.column_rules(page) {
        push_line([x, page_top + y, w, h], [0, 0, 0, 0xff], units, cmds);
    }
    for entry in &band.entries {
        let entry_top = band_top + entry.origin.y;
        let entry_x = content_x + entry.origin.x;
        paint_blocks(&entry.blocks, entry_x, entry_top, host, units, cmds);
    }
}

/// A line of the page itself, beside or between its text: it fills
/// `[x, y, width, height]` ([`BorderUnits::line`]).
fn push_line(
    line: [f32; 4],
    [r, g, b, a]: [u8; 4],
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    let [x0, y0, x1, y1] = units.line(line.map(f64::from));
    cmds.push(DisplayCmd::FillRect {
        rect: Rect::new(x0, y0, x1, y1),
        paint: Paint::solid(Color::from_rgba8(r, g, b, a)),
    });
}

/// Issue #69 / #165 / #197 — one layer of the floating objects of a page or of
/// a text box's story (inside the box's clip), the lowest `z_order`
/// (`relativeHeight`) first; equal ones keep anchor order. `base` is where
/// their origins count from: the page's top-left corner (not the content
/// area), the box's content rect. What paints at all is
/// [`layout::FloatBox::paints`]'s call.
fn paint_layer(
    floats: &[layout::FloatBox],
    layer: FloatLayer,
    (base_x, base_y): (f32, f32),
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    for f in layer.of(floats) {
        paint_float(f, base_x, base_y, units, cmds);
    }
}

/// One floating object whose origin counts from `(base_x, base_y)`.
fn paint_float(
    f: &layout::FloatBox,
    base_x: f32,
    base_y: f32,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    if f.text_box.is_some() {
        paint_text_box(f, base_x, base_y, units, cmds);
        return;
    }
    let x0 = (base_x + f.origin.x) as f64;
    let y0 = (base_y + f.origin.y) as f64;
    let rect = Rect::new(x0, y0, x0 + f.size.width as f64, y0 + f.size.height as f64);
    match f.drawing.as_deref() {
        Some(d) => paint_framed_drawing(d, rect, &f.framing, units, cmds),
        None => push_picture(cmds, rect, f.rel_id.clone(), &f.framing),
    }
}

/// A drawing in the frame `rect` of its object. A shape's holds its own turn
/// and has no framing; one that stands for a picture (issue #1082) is turned,
/// mirrored and cut to its crop like a bitmap.
fn paint_framed_drawing(
    d: &DrawingBox,
    rect: Rect,
    framing: &engine::ImageFraming,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    if framing.is_identity() {
        paint_drawing(d, rect.x0 as f32, rect.y0 as f32, units, cmds);
        return;
    }
    let size = layout::Size {
        width: rect.width() as f32,
        height: rect.height() as f32,
    };
    let Some([dx, dy, _, _]) = layout::whole_picture(size, &framing.crop) else {
        return;
    };
    let units = if framing.is_upright() {
        units
    } else {
        units.turned()
    };
    in_frame(cmds, rect, framing, |cmds| {
        let cut = !framing.crop.is_none();
        if cut {
            cmds.push(DisplayCmd::PushClip { rect });
        }
        paint_drawing(d, rect.x0 as f32 + dx, rect.y0 as f32 + dy, units, cmds);
        if cut {
            cmds.push(DisplayCmd::PopClip);
        }
    });
}

/// Issue #856 — paint a drawing with its top-left corner at `(x, y)`: its
/// items in order, each through the command its kind has already. Text and
/// pictures that only move are placed where they land; a turned or scaled
/// one paints under a transform.
fn paint_drawing(
    drawing: &DrawingBox,
    x: f32,
    y: f32,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    let at = Point::new(f64::from(x), f64::from(y));
    for item in &drawing.items {
        match item {
            DrawingItem::Path(path) => cmds.push(DisplayCmd::DrawPath {
                item: path.clone(),
                at,
            }),
            DrawingItem::Image(im) => {
                let [x0, y0, x1, y1] = im.rect;
                under_transform(im.transform, x, y, cmds, |dx, dy, cmds| {
                    cmds.push(DisplayCmd::DrawImage {
                        rect: Rect::new(
                            f64::from(dx + x0),
                            f64::from(dy + y0),
                            f64::from(dx + x1),
                            f64::from(dy + y1),
                        ),
                        media_key: im.media_key.clone(),
                        crop: im.crop,
                        washout: im.washout,
                    });
                });
            }
            DrawingItem::Text(t) => {
                /* The words of a picture: no caret goes there. */
                let units = units_under(t.transform, units).with_marks(None);
                under_transform(t.transform, x, y, cmds, |dx, dy, cmds| {
                    paint_blocks(&t.blocks, dx, dy, Host::default(), units, cmds);
                });
            }
            DrawingItem::Clip([x0, y0, x1, y1]) => cmds.push(DisplayCmd::PushClip {
                rect: Rect::new(
                    f64::from(x + x0),
                    f64::from(y + y0),
                    f64::from(x + x1),
                    f64::from(y + y1),
                ),
            }),
            DrawingItem::ClipPath(path) => cmds.push(DisplayCmd::PushClipPath {
                item: path.clone(),
                at,
            }),
            DrawingItem::Unclip => cmds.push(DisplayCmd::PopClip),
            DrawingItem::Shadow(fills) => cmds.extend(fills.iter().map(|fill| {
                let item = fill.clone();
                DisplayCmd::DrawPath { item, at }
            })),
            DrawingItem::Rule([dx, dy, w, h], color) => {
                push_line([x + dx, y + dy, *w, *h], *color, units, cmds);
            }
        }
    }
}

/// Paint `draw` in the space `t` maps into the drawing at `(x, y)`: at the
/// offset it amounts to, or between a push and a pop of the transform.
fn under_transform(
    t: layout::Transform,
    x: f32,
    y: f32,
    cmds: &mut Vec<DisplayCmd>,
    draw: impl FnOnce(f32, f32, &mut Vec<DisplayCmd>),
) {
    if !t.is_finite() {
        return;
    }
    if let Some((dx, dy)) = t.as_translation() {
        draw(x + dx, y + dy, cmds);
        return;
    }
    let [a, b, c, d, e, f] = t.then(layout::Transform::translate(x, y)).0;
    cmds.push(DisplayCmd::PushTransform(Affine::new(
        [a, b, c, d, e, f].map(f64::from),
    )));
    draw(0.0, 0.0, cmds);
    cmds.push(DisplayCmd::PopTransform);
}

/// The units of what `t` maps into the page: only what it just moves has whole
/// pixels to stand on (issue #1213).
fn units_under(t: layout::Transform, units: BorderUnits<'_>) -> BorderUnits<'_> {
    if t.as_translation().is_some() {
        units
    } else {
        units.turned()
    }
}

/// Issue #191 — what `draw` paints in the UNROTATED frame `rect`, as
/// `framing` turns it: "mirror, then turn clockwise" about the frame's centre;
/// nothing around an upright one.
fn in_frame(
    cmds: &mut Vec<DisplayCmd>,
    rect: Rect,
    framing: &engine::ImageFraming,
    draw: impl FnOnce(&mut Vec<DisplayCmd>),
) {
    if framing.is_upright() {
        draw(cmds);
        return;
    }
    let [a, b, c, d] = framing.matrix_y_down();
    let centre = rect.center().to_vec2();
    cmds.push(DisplayCmd::PushTransform(
        Affine::translate(centre)
            * Affine::new([a, b, c, d, 0.0, 0.0])
            * Affine::translate(-centre),
    ));
    draw(cmds);
    cmds.push(DisplayCmd::PopTransform);
}

/// Issue #191 — the ONE lowering of a bitmap: `rect` is its UNROTATED frame,
/// `framing` what it does inside ([`in_frame`]).
fn push_picture(
    cmds: &mut Vec<DisplayCmd>,
    rect: Rect,
    media_key: String,
    framing: &engine::ImageFraming,
) {
    let draw = DisplayCmd::DrawImage {
        rect,
        media_key,
        crop: framing.crop,
        washout: framing.washout,
    };
    in_frame(cmds, rect, framing, |cmds| cmds.push(draw));
}

/// Issues #862 / #275 — the lines of a drawn check box: filled rectangles,
/// the slanted ones turned about their middle.
fn push_check_box(
    cmds: &mut Vec<DisplayCmd>,
    mut shape: CheckBoxShape,
    color: Color,
    units: BorderUnits,
) {
    let stroke = units.thick(f64::from(shape.stroke));
    if units.whole {
        let at = |v: f32| units.at(f64::from(v)) as f32;
        shape.at = layout::Point {
            x: at(shape.at.x),
            y: at(shape.at.y),
        };
        shape.side = units.length(f64::from(shape.side)) as f32;
        shape.stroke = stroke as f32;
    }
    let half = stroke / 2.0;
    for [a, b] in shape.strokes() {
        let (dx, dy) = (f64::from(b.x - a.x), f64::from(b.y - a.y));
        let centre = kurbo::Vec2::new(f64::from(a.x + b.x) / 2.0, f64::from(a.y + b.y) / 2.0);
        let fill = |w: f64, h: f64| DisplayCmd::FillRect {
            rect: Rect::new(
                centre.x - w / 2.0,
                centre.y - h / 2.0,
                centre.x + w / 2.0,
                centre.y + h / 2.0,
            ),
            paint: Paint::solid(color),
        };
        if dy == 0.0 {
            cmds.push(fill(dx.abs(), half * 2.0));
        } else if dx == 0.0 {
            cmds.push(fill(half * 2.0, dy.abs()));
        } else {
            cmds.push(DisplayCmd::PushTransform(
                Affine::translate(centre)
                    * Affine::rotate(dy.atan2(dx))
                    * Affine::translate(-centre),
            ));
            cmds.push(fill(dx.hypot(dy), half * 2.0));
            cmds.push(DisplayCmd::PopTransform);
        }
    }
}

/// Issue #83 — paint one text box: shape fill, the story clipped to the
/// shape rect, then the outline on top. The clip is belt and braces:
/// Canvas2D blits glyphs with `put_image_data`, which ignores the clip,
/// so lines starting at or past the shape's bottom edge are also culled
/// here, and (issue #169) the Canvas2D backend crops the blits of the
/// line straddling the edge to the active clip; exact on Vello / PDF.
///
/// `(base_x, base_y)` is the absolute origin `f.origin` is relative to:
/// the page's top-left for a page float, the parent box's content rect
/// for a nested one (issue #165). Nested boxes paint inside the
/// parent's clip — `behindDoc` ones under the parent story's text, the
/// rest over it, each group in `z_order` — recursing through the same
/// function (depth bounded by the layout's nesting cap).
fn paint_text_box(
    f: &layout::FloatBox,
    base_x: f32,
    base_y: f32,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    let Some(tb) = f.text_box.as_deref() else {
        return;
    };
    if f.size.width <= 0.0 || f.size.height <= 0.0 {
        return;
    }
    let x0 = (base_x + f.origin.x) as f64;
    let y0 = (base_y + f.origin.y) as f64;
    let rect = Rect::new(x0, y0, x0 + f.size.width as f64, y0 + f.size.height as f64);
    /* Issue #856 — a shape that is no plain rectangle: its own geometry,
    fill and line, under the story. */
    if let Some(d) = f.drawing.as_deref() {
        paint_drawing(d, base_x + f.origin.x, base_y + f.origin.y, units, cmds);
    }
    if let Some([r, g, b, a]) = tb.source.fill {
        cmds.push(DisplayCmd::FillRect {
            rect,
            paint: Paint::solid(Color::from_rgba8(r, g, b, a)),
        });
    }
    if let Some((origin, _)) = f.text_box_content_rect() {
        let content_x = base_x + origin.x;
        let content_y = base_y + origin.y;
        /* Content-relative y past which nothing is visible. */
        let limit = f.origin.y + f.size.height - origin.y;
        cmds.push(DisplayCmd::PushClip { rect });
        let at = (content_x, content_y);
        paint_layer(&tb.floats, FloatLayer::BodyBehind, at, units, cmds);
        let host = Host {
            limit: Some(limit),
            ..Host::default()
        };
        paint_blocks(&tb.blocks, content_x, content_y, host, units, cmds);
        paint_layer(&tb.floats, FloatLayer::BodyFront, at, units, cmds);
        cmds.push(DisplayCmd::PopClip);
    }
    if let Some(([r, g, b, a], w)) = tb.source.outline
        && w > 0.0
    {
        cmds.push(DisplayCmd::StrokeRect {
            rect,
            paint: Paint::solid(Color::from_rgba8(r, g, b, a)),
            width: w as f64,
        });
    }
}

/// The pixels a background in `area` covers (`BorderUnits::fill`: the ones
/// its border lines are drawn on).
fn filled(area: [f32; 4], units: BorderUnits) -> Rect {
    let [x0, y0, x1, y1] = units.fill(area.map(f64::from));
    Rect::new(x0, y0, x1, y1)
}

/// What a container tells the painter of its blocks.
#[derive(Clone, Copy, Default)]
struct Host {
    /// Lines of a clipped container that start past this y are dropped
    /// ([`LayoutBlock::clip_lines_at`]).
    limit: Option<f32>,
    /// The horizontal extent paragraph borders and shading may paint in (a
    /// table cell's box).
    decor_clip: Option<(f32, f32)>,
    /// Between which heights the box of a paragraph is seen: the lines of a
    /// table cell go over it ([`layout::seen_in_cell`]).
    seen: Option<[f64; 2]>,
}

/// Recursive dispatcher — the blocks of one container: a page's body, a
/// band, a note, a text box, a table cell (Phase 5 PR 2: a cell can carry
/// paragraphs + nested tables). `base_x` / `base_y` is the container's
/// content origin in absolute page coordinates; each block's own `origin`
/// is added on top.
///
/// It takes the whole list because a run of identically bordered
/// paragraphs paints ONE border box (issue #648): the first one paints it
/// — with every member's shading — before its own text.
fn paint_blocks(
    blocks: &[LayoutBlock],
    base_x: f32,
    base_y: f32,
    host: Host,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    let Host {
        limit,
        decor_clip,
        seen,
    } = host;
    for (i, block) in blocks.iter().enumerate() {
        let clipped = limit.and_then(|y| block.clip_lines_at(y));
        if clipped.is_none() && limit.is_some_and(|y| block.origin().y >= y) {
            continue;
        }
        match clipped.as_ref().unwrap_or(block) {
            LayoutBlock::Paragraph(p) => {
                let mut decor = layout::paragraph_decor(blocks, i, units, decor_clip);
                if let Some(seen) = seen {
                    decor.seen_between(seen.map(|y| y as f32 - base_y), units);
                }
                paint_paragraph_decor(&decor, base_x, base_y, units, cmds);
                paint_paragraph(p, base_x, base_y, units, cmds);
            }
            LayoutBlock::Table(t) => paint_table(t, base_x, base_y, units, cmds),
        }
    }
}

/// `<w:shd>` fills, then `<w:pBdr>` edges and the lines of bar tab stops
/// (issue #880) — before the text, so the glyphs draw on top (Word's
/// compositing order).
fn paint_paragraph_decor(
    decor: &layout::ParagraphDecor,
    base_x: f32,
    base_y: f32,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    for ([x0, y0, x1, y1], shade) in &decor.fills {
        let area = [base_x + x0, base_y + y0, base_x + x1, base_y + y1];
        paint_shade(filled(area, units), *shade, units, cmds);
    }
    for e in decor.edges.iter().chain(&decor.bars) {
        e.pieces([base_x, base_y], units, &mut |p| push_border_piece(p, cmds));
    }
}

fn paint_table(
    t: &TableBox,
    base_x: f32,
    base_y: f32,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    let tx = base_x + t.origin.x;
    let ty = base_y + t.origin.y;
    /* Per RFC §3.1: paint cell shading + content first, then borders
    on top so border strokes are not hidden behind shading. Skip every
    `VMergeRole::Continue` cell — the matching `Restart` cell visually
    owns the merged region. */
    for (r, row) in t.rows.iter().enumerate() {
        let row_x = tx + row.origin.x;
        let row_y = ty + row.origin.y;
        for cell in &row.cells {
            if matches!(cell.v_merge, engine::VMergeRole::Continue) {
                continue;
            }
            let (at, size) = cell.frame();
            let (x0, y0) = (row_x + at.x, row_y + at.y);
            let rect = filled([x0, y0, x0 + size.width, y0 + size.height], units);
            /* Shading first — behind content. */
            if let Some(shade) = cell.shade() {
                paint_shade(rect, shade, units, cmds);
            }
            /* Recurse — paragraphs + nested tables, where the cell says its
            content lies (issue #1061: turned text in a space of its own). */
            let mut host = Host {
                limit: None,
                decor_clip: cell.decor_clip(),
                seen: Some(layout::seen_in_cell(t, r, cell, ty, units)),
            };
            let inside = cell.content_transform();
            let inner = units_under(inside, units);
            let content = |host: Host, cmds: &mut Vec<DisplayCmd>| {
                under_transform(inside, row_x, row_y, cmds, |dx, dy, cmds| {
                    paint_blocks(&cell.content, dx, dy, host, inner, cmds);
                });
            };
            if row.clips(cell) {
                /* Issue #169 — `<w:trHeight w:hRule="exact">`: the row
                does not grow, so overflowing content is clipped to the
                cell rect (Word's rendering). Lines starting at or past
                the cell bottom are dropped outright; the Canvas2D
                backend crops the straddling line's glyph blits to the
                clip, Vello / PDF clip exactly. */
                host.limit = Some(cell.content_limit());
                cmds.push(DisplayCmd::PushClip { rect });
                content(host, cmds);
                cmds.push(DisplayCmd::PopClip);
            } else {
                content(host, cmds);
            }
            for line in cell.diagonals([row_x, row_y]) {
                paint_diagonal(&line, units, cmds);
            }
        }
    }
    /* The lines go over the content; `layout::table_border` knows how they
    cross. */
    layout::table_border_pieces(t, [tx, ty], units, &mut |p| push_border_piece(p, cmds));
}

/// A `<w:shd>` over `rect`: its colour, and the lines of its pattern
/// (issue #1060).
fn paint_shade(rect: Rect, shade: engine::Shade, units: BorderUnits, cmds: &mut Vec<DisplayCmd>) {
    let fill = layout::shade_fill([rect.x0, rect.y0, rect.x1, rect.y1], shade, units);
    let [r, g, b, a] = fill.rgba;
    cmds.push(DisplayCmd::FillRect {
        rect,
        paint: Paint::solid(Color::from_rgba8(r, g, b, a)),
    });
    if let Some(lines) = fill.lines {
        cmds.push(DisplayCmd::DrawPath {
            item: Arc::new(lines),
            at: Point::ZERO,
        });
    }
}

/// Issue #988 — a line across a cell, cut at the cell's frame.
fn paint_diagonal(line: &layout::CellDiagonal<'_>, units: BorderUnits, cmds: &mut Vec<DisplayCmd>) {
    let [c, s] = line.axis.map(f64::from);
    let [x, y] = line.origin.map(f64::from);
    cmds.push(DisplayCmd::PushClip {
        rect: filled(line.clip, units),
    });
    cmds.push(DisplayCmd::PushTransform(Affine::new([c, s, -s, c, x, y])));
    line.pieces(units, &mut |p| push_border_piece(p, cmds));
    cmds.push(DisplayCmd::PopTransform);
    cmds.push(DisplayCmd::PopClip);
}

/// Issue #487 — one piece of a border (`layout::border_paint`, shared with
/// the PDF exporter: a solid line, a line of a compound border, a dash, a
/// sample of a wave) as a filled rect.
fn push_border_piece(piece: layout::BorderPiece, cmds: &mut Vec<DisplayCmd>) {
    let (x0, y0, x1, y1) = piece.rect();
    let [r, g, b, a] = piece.color;
    cmds.push(DisplayCmd::FillRect {
        rect: Rect::new(x0 as f64, y0 as f64, x1 as f64, y1 as f64),
        paint: Paint::solid(Color::from_rgba8(r, g, b, a)),
    });
}

/// Issue #328 — the `<w:pgBorders>` box.
fn paint_page_borders(
    b: &layout::PageBorderBox,
    top: f32,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    b.pieces(top, units, &mut |p| push_border_piece(p, cmds));
}

/// One line of letters, wherever it stands: a paragraph's, the number of a
/// list item or of a line ([`layout::MarkerBox`]). Its origin is relative to
/// `base`.
///
/// Issue #1213 — on a screen its letters stand on a pixel row, and everything
/// that belongs to them ([`letter_paint`], the highlight) covers whole pixels, as
/// far from that row as in every other line. `ink` is what shows of a colour.
fn paint_line(
    line: &layout::LineBox,
    (base_x, base_y): (f32, f32),
    ink: Ink,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    let line_x = base_x + line.origin.x;
    let baseline = (base_y + line.origin.y + line.baseline) as f64;
    let line_top = (base_y + line.origin.y) as f64;
    let line_bottom = line_top + line.height as f64;
    /* One pen across the whole line; runs lie left-to-right in
    visual order, each glyph placed at the cumulative advance. */
    let mut pen = 0.0_f32;
    /* Where the line's next highlight goes: under all of the line. */
    let mut behind = cmds.len();
    /* The dots of hidden text that end at the pen: their end and their
    beginning. */
    let mut hidden: Option<(f64, f64)> = None;
    for run in &line.runs {
        let [r, g, b, a] = ink(run.attrs.color);
        let text_color = Color::from_rgba8(r, g, b, a);
        let lines = TextLines {
            units,
            foot: units.row(baseline),
            color: text_color,
        };
        let run_x0 = (line_x as f64) + (pen as f64);
        /* Audit gap A.M1 — `<w:vertAlign>` baseline shift. The
        run's glyphs draw at `baseline - shift`: positive shift
        lifts the glyph (superscript), negative drops it
        (subscript). Applied per-run, not per-line, because a
        line typically mixes baseline + shifted runs. */
        let run_baseline = baseline - (run.attrs.baseline_shift_px as f64);
        let foot = units.row(run_baseline);
        let mut glyphs: Vec<RunGlyph> = Vec::with_capacity(run.glyphs.len());
        /* Phase 7 — in-line pictures and drawings are emitted in
        line with the run loop so the pen stays in sync, ahead of
        the run's own glyphs (collected apart below). */
        /* Issue #80 — note markers are real glyphs now (shaped by
        `layout::paragraph::shape_note_marker` into a run of
        their own), so they paint through the ordinary glyph
        path below. */
        for glyph in &run.glyphs {
            /* Issue #69 — a FLOATING object's sentinel reserves no
            width and paints nothing in the line: the object itself
            is painted from `PageBox::floats` by `paint_layer`.
            Skip the glyph so a font that has a real glyph for
            U+FFFC never leaves a zero-advance tofu on the line. */
            if glyph.float.is_some() {
                pen += glyph.x_advance;
                continue;
            }
            if let Some(picture) = &glyph.inline_picture {
                /* Where in the room the line keeps for it: the glyph's
                offsets (`PositionedGlyph::picture_frame_at`). */
                let size = glyph.picture_size();
                let x0 = (line_x as f64) + (pen as f64) + (glyph.x_offset as f64);
                let y1 = baseline - (glyph.y_offset as f64);
                let y0 = y1 - (size.height as f64);
                let rect = Rect::new(x0, y0, x0 + (size.width as f64), y1);
                match picture {
                    InlinePicture::Media(key) => {
                        push_picture(cmds, rect, key.clone(), &Default::default());
                    }
                    InlinePicture::Framed(p) => {
                        let framing = &p.frame.framing;
                        match p.drawn.as_deref() {
                            Some(d) => paint_framed_drawing(d, rect, framing, units, cmds),
                            None => push_picture(cmds, rect, p.media_key.clone(), framing),
                        }
                    }
                    InlinePicture::Drawing(d) => {
                        paint_drawing(d, x0 as f32, y0 as f32, units, cmds);
                    }
                }
                pen += glyph.x_advance;
                continue;
            }
            /* Issue #81 — a leadered tab fills its advance with
            the leader pattern (TOC dot leaders); the tab glyph
            itself draws nothing. */
            if let Some(fill) = glyph.leader {
                let x0 = (line_x as f64) + (pen as f64);
                let x1 = x0 + glyph.x_advance as f64;
                lines.leader(cmds, fill, (x0, x1), run.attrs.px_size as f64);
                pen += glyph.x_advance;
                continue;
            }
            /* glyph id 0 is .notdef — advance the pen, draw nothing. */
            if glyph.id != 0 {
                glyphs.push(RunGlyph {
                    glyph_id: glyph.id,
                    x: (line_x as f64) + (pen as f64) + (glyph.x_offset as f64),
                    /* From the letters' own row: a sign is as far from its
                    letter in every line (#900). */
                    y: units.row(foot - (glyph.y_offset as f64)),
                });
            }
            pen += glyph.x_advance;
        }
        let run_x1 = (line_x as f64) + (pen as f64);
        /* Background highlight — under everything the line paints (a
        letter of the run before may reach into it, #900), spanning the
        run's advance and the line's full height so adjacent highlights
        tile seamlessly (Backlog #1). */
        if let Some([br, bgc, bb, ba]) = run.attrs.bg_color
            && run_x1 > run_x0
        {
            let (x0, x1) = units.span(run_x0, run_x1);
            let (y0, y1) = units.span(line_top, line_bottom);
            cmds.insert(
                behind,
                DisplayCmd::FillRect {
                    rect: Rect::new(x0, y0, x1, y1),
                    paint: Paint::solid(Color::from_rgba8(br, bgc, bb, ba)),
                },
            );
            behind += 1;
        }
        if let Some(math) = &run.math {
            push_formula(cmds, math, run_x0, foot, units);
        }
        /* Issues #862 / #275 — a check box no face draws. */
        if let Some(shape) = run.check_box_at(run_x0 as f32, foot as f32) {
            push_check_box(cmds, shape, text_color, units);
        }
        if !glyphs.is_empty() {
            let look = letter_paint::letters(&run.attrs, units);
            let [r, g, b, a] = ink(look.color);
            let own = GlyphRun {
                font: run.font.clone(),
                px_size: run.attrs.px_size,
                paint: Paint::solid(Color::from_rgba8(r, g, b, a)),
                glyphs,
                faux_bold: run.attrs.faux_bold,
                faux_italic: run.attrs.faux_italic,
                x_scale: run.attrs.fx.x_scale,
                overlaps: false,
                contour: look.contour,
            };
            for ([dx, dy], color) in look.copies {
                let [r, g, b, a] = ink(color);
                let mut copy = own.clone();
                copy.paint = Paint::solid(Color::from_rgba8(r, g, b, a));
                copy.contour = None;
                for glyph in &mut copy.glyphs {
                    (glyph.x, glyph.y) = (glyph.x + dx, glyph.y + dy);
                }
                cmds.push(DisplayCmd::DrawGlyphRun(copy));
            }
            cmds.push(DisplayCmd::DrawGlyphRun(own));
        }
        /* Issue #910 — hidden text that this screen shows. */
        if run.attrs.fx.hidden_shown && run_x1 > run_x0 {
            let from = match hidden {
                Some((end, from)) if end == run_x0 => from,
                _ => run_x0,
            };
            hidden = Some((run_x1, from));
            let under = run.attrs.underline.is_visible();
            let px = f64::from(run.attrs.px_size);
            lines.under_hidden(cmds, (run_x0, run_x1), from, under, px);
        }
    }
    letter_paint::at_letters(line, (f64::from(line_x), baseline), units, &mut |drawn| {
        push_letter_ink(drawn, ink, cmds);
    });
}

/// Issues #1342 / #1208 / #912 — what is drawn at the letters of a line
/// (`layout::letter_paint`, shared with the PDF exporter), in what shows of its
/// colours.
fn push_letter_ink(drawn: LetterInk, ink: Ink, cmds: &mut Vec<DisplayCmd>) {
    match drawn {
        LetterInk::Rect([x0, y0, x1, y1], color) => {
            let [r, g, b, a] = ink(color);
            cmds.push(DisplayCmd::FillRect {
                rect: Rect::new(x0, y0, x1, y1),
                paint: Paint::solid(Color::from_rgba8(r, g, b, a)),
            });
        }
        LetterInk::Border(mut piece) => {
            piece.color = ink(piece.color);
            push_border_piece(piece, cmds);
        }
        LetterInk::Path(mut item) => {
            let line = item.stroke.iter_mut().map(|s| &mut s.paint);
            for paint in item.fill.iter_mut().chain(line) {
                if let VectorPaint::Solid(color) = paint {
                    *color = ink(*color);
                }
            }
            cmds.push(DisplayCmd::DrawPath {
                item: Arc::new(item),
                at: Point::ORIGIN,
            });
        }
    }
}

/// What shows of a letter's colour.
type Ink = fn([u8; 4]) -> [u8; 4];

fn as_it_is(color: [u8; 4]) -> [u8; 4] {
    color
}

/// Issue #1226 — the text of a ticked item, at seven tenths of its strength as
/// in Word for the web: on the way to white, and pale letters, which stand on
/// a dark ground, to black.
fn paler([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    let light = [(r, 0.30), (g, 0.59), (b, 0.11)];
    let light: f32 = light.iter().map(|(c, share)| f32::from(*c) * share).sum();
    let ground = if light > 160.0 { 0.0 } else { 255.0 };
    let mix = |c: u8| (f32::from(c) * 0.7 + ground * 0.3).round() as u8;
    [mix(r), mix(g), mix(b), a]
}

/// One paragraph's number, lines and review mark (its shading and borders are
/// [`paint_paragraph_decor`]'s).
fn paint_paragraph(
    para: &ParagraphBox,
    base_x: f32,
    base_y: f32,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    let para_x = base_x + para.origin.x;
    let para_y = base_y + para.origin.y;
    let ink = if para.flow.ticked { paler } else { as_it_is };
    for (line, from) in para.painted_lines() {
        paint_line(line, (para_x + from.x, para_y + from.y), ink, units, cmds);
    }
    /* Issue #262 — a tracked change on the paragraph mark. */
    if let Some((bars, [r, g, b, a])) =
        layout::review_pilcrow::pilcrow_bars(para, (para_x, para_y), units)
    {
        let paint = Paint::solid(Color::from_rgba8(r, g, b, a));
        cmds.extend(bars.map(|[x0, y0, x1, y1]| DisplayCmd::FillRect {
            rect: Rect::new(x0, y0, x1, y1),
            paint: paint.clone(),
        }));
    }
    /* Issue #1261 — the formatting marks, over the letters. */
    if let Some(marks) = units.marks {
        marks.paint(para, (base_x, base_y), &mut |mark| match mark {
            Mark::Path(item) => cmds.push(DisplayCmd::DrawPath {
                item: Arc::new(item),
                at: Point::ORIGIN,
            }),
            Mark::Name(line, at) => paint_line(&line, at, as_it_is, units, cmds),
        });
    }
}

/// Issue #858 — a formula: its glyph runs and its rules, around the baseline.
fn push_formula(
    cmds: &mut Vec<DisplayCmd>,
    math: &layout::math::MathBox,
    x: f64,
    baseline: f64,
    units: BorderUnits,
) {
    let solid = |[r, g, b, a]: [u8; 4]| Paint::solid(Color::from_rgba8(r, g, b, a));
    for run in &math.runs {
        cmds.push(DisplayCmd::DrawGlyphRun(GlyphRun {
            font: run.font.clone(),
            px_size: run.px_size,
            paint: solid(run.color),
            glyphs: run
                .glyphs
                .iter()
                .filter(|g| g.id != 0)
                .map(|g| RunGlyph {
                    glyph_id: g.id,
                    x: x + f64::from(g.x),
                    y: baseline + f64::from(g.y),
                })
                .collect(),
            faux_bold: run.faux_bold,
            faux_italic: run.faux_italic,
            x_scale: 1.0,
            overlaps: true,
            contour: None,
        }));
    }
    for rule in &math.rules {
        let [rx, ry, w, h] = [rule.x, rule.y, rule.width, rule.height].map(f64::from);
        let [x0, y0, x1, y1] = units.line([x + rx, baseline + ry, w, h]);
        cmds.push(DisplayCmd::FillRect {
            rect: Rect::new(x0, y0, x1, y1),
            paint: solid(rule.color),
        });
    }
}
