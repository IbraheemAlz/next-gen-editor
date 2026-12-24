//! Backend-agnostic display list + page scene builder
//! (PHASE_3_RENDER_RTL.md §9.1).
//!
//! Layout produces the hierarchical box tree ([`layout::PageBox`]);
//! [`build_page_scene`] walks `PageBox` → `ParagraphBox` → `LineBox` →
//! `VisualRun`, accumulating parent-relative origins into absolute positions,
//! and lowers it to a linear [`DisplayList`] any backend interprets. `kurbo`
//! is the geometry vocabulary, `peniko` the paint vocabulary.

use crate::ground::Ground;
use kurbo::{Affine, Point, Rect};
use layout::{
    BorderUnits, DrawingBox, DrawingItem, InlinePicture, LayoutBlock, NoteBand, PageBox,
    ParagraphBox, PathItem, PatternBudget, TableBox,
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
/// backend adds the rasterized glyph's bearing.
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
    /// The colour painted behind the run: its highlight, else the shading of
    /// its paragraph or cell, else the fill of its text box. The glyph blit
    /// composites over it, since `put_image_data` would otherwise punch
    /// holes through a background rect (Backlog #1).
    pub bg_color: Option<[u8; 4]>,
    /// Issue #936 — the run stands on no single colour the scene can name
    /// (`crate::ground`): text over another box, a word that leaves its
    /// cell. The Canvas2D back end draws it with the canvas's own blending.
    pub composite: bool,
    /// Issue #858 — the glyphs stand inside each other's boxes, as in a
    /// formula (a root's degree, a limit, an accent): the outlines are
    /// filled. `put_image_data` replaces every pixel of a glyph's box, so a
    /// mask would wipe the ink the formula already has there.
    pub overlaps: bool,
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
        /// Issue #934 — `1.0`, or what Word's washout leaves of the picture
        /// ([`engine::WASHOUT_STRENGTH`]; the paper shows
        /// through, so on white paper it is the washout exactly).
        opacity: f32,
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
        let units = BorderUnits::screen(page.scale).within(&patterns);
        let boxes = boxes_behind(&page.floats, 0.0, top);
        let host = Host {
            ground: Ground::paper(&boxes),
            ..Host::default()
        };

        /* Issue #69 — floating objects marked `behindDoc` paint UNDER every
        band and body glyph (right after the page card), lowest z-order
        first. The in-front group closes the page below. */
        paint_floats(page, top, true, units, &mut cmds);
        /* Issue #328 — a `w:zOrder="back"` page border sits under every
        band and body glyph. */
        if let Some(b) = page.decor.borders.as_ref().filter(|b| b.behind) {
            paint_page_borders(b, top, units, &mut cmds);
        }

        /* Phase 6 — header band painted before body so a wide header doesn't
        sit on top of body text. Phase 3 (#39): band placement comes from
        `PageBox::header_band_top()` — the document's real
        `<w:pgMar w:header>` offset, shared with engine-wasm's story
        hit-testing so paint and caret geometry cannot diverge. */
        if let Some(hf) = &page.header {
            let band_top = top + page.header_band_top();
            /* Issue #72 — bands are block lists now; `paint_blocks`
            dispatches tables through the same painter the body uses. */
            paint_blocks(&hf.blocks, content_x, band_top, host, units, &mut cmds);
        }

        paint_blocks(&page.blocks, content_x, content_y, host, units, &mut cmds);
        /* Issue #460 — `<w:cols w:sep>`: a line down the middle of every
        gap between columns, over each column region's height (the
        paginator stamps the regions; PDF paints the same rules). */
        let rule_w = layout::COLUMN_RULE_WIDTH * page.scale;
        for region in &page.decor.columns {
            for (x, y0, y1) in region.separator_rules() {
                let x0 = content_x + x - rule_w / 2.0;
                cmds.push(DisplayCmd::FillRect {
                    rect: Rect::new(
                        x0 as f64,
                        (content_y + y0) as f64,
                        (x0 + rule_w) as f64,
                        (content_y + y1) as f64,
                    ),
                    paint: Paint::solid(Color::from_rgba8(0, 0, 0, 0xff)),
                });
            }
        }
        /* Issue #328 — line numbers (page-relative gutter runs). */
        for n in &page.decor.line_numbers {
            paint_marker(n, 0.0, top, host.ground, &mut cmds);
        }
        /* Issue #47 — the bars beside changed lines. */
        let [r, g, b, a] = page.decor.change_bars.color;
        for &(x, y, w, h) in &page.decor.change_bars.bars {
            let (x, y) = (x as f64, (top + y) as f64);
            cmds.push(DisplayCmd::FillRect {
                rect: Rect::new(x, y, x + w as f64, y + h as f64),
                paint: Paint::solid(Color::from_rgba8(r, g, b, a)),
            });
        }

        /* Issue #80 — note bands. The paginator owns placement
        (`NoteBand::y`, page-relative) and already reserved the heights,
        so entries always fit; the endnote band trails the body, the
        footnote band sits at the page bottom (or beneath the text).
        Each opens with a separator rule: 30 % of the content width for
        a fresh band, full width when the band continues a note cut on
        the previous page (Word's continuation separator). */
        for notes in [&page.endnotes, &page.footnotes] {
            paint_note_band(notes, page, top, content_x, host, units, &mut cmds);
        }

        if let Some(hf) = &page.footer {
            let band_top = top + page.footer_band_top();
            paint_blocks(&hf.blocks, content_x, band_top, host, units, &mut cmds);
        }

        /* Issue #69 — the in-front float group closes the page: every
        `<wp:anchor>` object NOT marked `behindDoc` paints over the bands,
        body and footnotes, lowest `relativeHeight` first so a higher
        z-order lands on top. */
        paint_floats(page, top, false, units, &mut cmds);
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
    host: Host<'_>,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    let Some((x, y, w, h)) = band.separator_rule(page) else {
        return;
    };
    let band_top = page_top + band.y;
    cmds.push(DisplayCmd::FillRect {
        rect: Rect::new(
            x as f64,
            (page_top + y) as f64,
            (x + w) as f64,
            (page_top + y + h) as f64,
        ),
        paint: Paint::solid(Color::from_rgba8(0x55, 0x55, 0x55, 0xff)),
    });
    for entry in &band.entries {
        let entry_top = band_top + entry.origin.y;
        let entry_x = content_x + entry.origin.x;
        paint_blocks(&entry.blocks, entry_x, entry_top, host, units, cmds);
    }
}

/// Issue #69 — paint one z-order group of a page's floating objects.
/// `behind` selects the `behindDoc` group (painted right after the page
/// card, under all text) or the in-front group (painted last). Within a
/// group the objects are ordered by `z_order` (`relativeHeight`) — the
/// sort is stable so equal z-orders keep anchor order. `FloatBox.origin`
/// is page-relative (page top-left, not the content area), so only the
/// page's stacked `top` is added. What paints at all is
/// [`layout::FloatBox::paints`]'s call.
fn paint_floats(
    page: &PageBox,
    top: f32,
    behind: bool,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    if page.floats.is_empty() {
        return;
    }
    let mut group: Vec<&layout::FloatBox> = page
        .floats
        .iter()
        .filter(|f| f.behind_doc == behind && f.paints())
        .collect();
    if group.is_empty() {
        return;
    }
    group.sort_by_key(|f| f.z_order);
    for f in group {
        let x0 = f.origin.x as f64;
        let y0 = (top + f.origin.y) as f64;
        if f.text_box.is_some() {
            paint_text_box(f, 0.0, top, units, cmds);
            continue;
        }
        if let Some(d) = f.drawing.as_deref() {
            paint_drawing(d, f.origin.x, top + f.origin.y, units, cmds);
            continue;
        }
        push_picture(
            cmds,
            Rect::new(x0, y0, x0 + f.size.width as f64, y0 + f.size.height as f64),
            f.rel_id.clone(),
            &f.framing,
        );
    }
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
                        opacity: 1.0,
                    });
                });
            }
            DrawingItem::Text(t) => {
                let host = Host {
                    ground: Ground::unknown(),
                    ..Host::default()
                };
                under_transform(t.transform, x, y, cmds, |dx, dy, cmds| {
                    paint_blocks(&t.blocks, dx, dy, host, units, cmds);
                });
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

/// Issue #191 — the ONE lowering of a picture: `rect` is its UNROTATED
/// frame, `framing` what it does inside. An upright picture is a bare
/// [`DisplayCmd::DrawImage`]; a turned or mirrored one is drawn through
/// "mirror, then turn clockwise" about the frame's centre.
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
        opacity: if framing.washout {
            engine::WASHOUT_STRENGTH
        } else {
            1.0
        },
    };
    if framing.is_upright() {
        cmds.push(draw);
        return;
    }
    let [a, b, c, d] = framing.matrix_y_down();
    let centre = rect.center().to_vec2();
    cmds.push(DisplayCmd::PushTransform(
        Affine::translate(centre)
            * Affine::new([a, b, c, d, 0.0, 0.0])
            * Affine::translate(-centre),
    ));
    cmds.push(draw);
    cmds.push(DisplayCmd::PopTransform);
}

/// Issues #862 / #275 — the lines of a drawn check box: filled rectangles,
/// the slanted ones turned about their middle.
fn push_check_box(cmds: &mut Vec<DisplayCmd>, shape: &layout::CheckBoxShape, color: Color) {
    let half = f64::from(shape.stroke).max(1.0) / 2.0;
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
        paint_frame_floats(tb, content_x, content_y, true, units, cmds);
        let boxes = boxes_behind(&tb.floats, content_x, content_y);
        let ground = match tb.source.fill {
            Some(rgba) => Ground::filled(rect, rgba),
            None => Ground::unknown(),
        };
        let host = Host {
            limit: Some(limit),
            decor_clip: None,
            ground: ground.with_boxes(&boxes),
        };
        paint_blocks(&tb.blocks, content_x, content_y, host, units, cmds);
        paint_frame_floats(tb, content_x, content_y, false, units, cmds);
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

/// Issue #165 / #197 — one z-order group (`behind` = the `behindDoc`
/// group) of the floats anchored in `tb`'s story — nested boxes and
/// floating pictures — at the parent's content origin, inside the
/// parent's clip.
fn paint_frame_floats(
    tb: &layout::TextBoxFrame,
    content_x: f32,
    content_y: f32,
    behind: bool,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    if tb.floats.is_empty() {
        return;
    }
    let mut group: Vec<&layout::FloatBox> = tb
        .floats
        .iter()
        .filter(|f| f.behind_doc == behind && f.paints())
        .collect();
    group.sort_by_key(|f| f.z_order);
    for f in group {
        if f.text_box.is_some() {
            paint_text_box(f, content_x, content_y, units, cmds);
        } else if let Some(d) = f.drawing.as_deref() {
            paint_drawing(
                d,
                content_x + f.origin.x,
                content_y + f.origin.y,
                units,
                cmds,
            );
        } else {
            let x0 = (content_x + f.origin.x) as f64;
            let y0 = (content_y + f.origin.y) as f64;
            push_picture(
                cmds,
                Rect::new(x0, y0, x0 + f.size.width as f64, y0 + f.size.height as f64),
                f.rel_id.clone(),
                &f.framing,
            );
        }
    }
}

/// Where the text boxes among `floats` that lie behind the text stand, their
/// origins relative to `(base_x, base_y)`. Text over one of them is over its
/// fill, its outline or its own letters.
fn boxes_behind(floats: &[layout::FloatBox], base_x: f32, base_y: f32) -> Vec<Rect> {
    floats
        .iter()
        .filter(|f| f.behind_doc && f.text_box.is_some() && f.paints())
        .map(|f| {
            let (x, y) = (base_x + f.origin.x, base_y + f.origin.y);
            rect_of([x, y, x + f.size.width, y + f.size.height])
        })
        .collect()
}

fn rect_of([x0, y0, x1, y1]: [f32; 4]) -> Rect {
    Rect::new(f64::from(x0), f64::from(y0), f64::from(x1), f64::from(y1))
}

/// The pixels a background in `area` covers (`BorderUnits::fill`: the ones
/// its border lines are drawn on).
fn filled(area: [f32; 4], units: BorderUnits) -> Rect {
    let [x0, y0, x1, y1] = units.fill(area.map(f64::from));
    Rect::new(x0, y0, x1, y1)
}

/// What a container tells the painter of its blocks.
#[derive(Clone, Copy, Default)]
struct Host<'a> {
    /// Lines of a clipped container that start past this y are dropped
    /// ([`LayoutBlock::clip_lines_at`]).
    limit: Option<f32>,
    /// The horizontal extent paragraph borders and shading may paint in (a
    /// table cell's box).
    decor_clip: Option<(f32, f32)>,
    /// What lies under the text (issue #936).
    ground: Ground<'a>,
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
        ground,
    } = host;
    for (i, block) in blocks.iter().enumerate() {
        let clipped = limit.and_then(|y| block.clip_lines_at(y));
        if clipped.is_none() && limit.is_some_and(|y| block.origin().y >= y) {
            continue;
        }
        match clipped.as_ref().unwrap_or(block) {
            LayoutBlock::Paragraph(p) => {
                let decor = layout::paragraph_decor(blocks, i, units, decor_clip);
                paint_paragraph_decor(&decor, base_x, base_y, units, cmds);
                let ground = p.shading.map_or(ground, |f| {
                    /* The text area: `paragraph_decor` fills that at least,
                    cut to the same clip. */
                    let (lo, hi) = decor_clip.unwrap_or((f32::NEG_INFINITY, f32::INFINITY));
                    let x0 = (p.origin.x + f.inset[0]).max(lo);
                    let x1 = (p.origin.x + p.size.width - f.inset[1]).min(hi);
                    let y = base_y + p.origin.y;
                    let area = [base_x + x0, y, base_x + x1, y + p.size.height];
                    Ground::filled(filled(area, units), f.rgba)
                });
                paint_paragraph(p, base_x, base_y, ground, units, cmds);
            }
            LayoutBlock::Table(t) => paint_table(t, base_x, base_y, ground, units, cmds),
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
    for ([x0, y0, x1, y1], [r, g, b, a]) in &decor.fills {
        let area = [base_x + x0, base_y + y0, base_x + x1, base_y + y1];
        cmds.push(DisplayCmd::FillRect {
            rect: filled(area, units),
            paint: Paint::solid(Color::from_rgba8(*r, *g, *b, *a)),
        });
    }
    for e in decor.edges.iter().chain(&decor.bars) {
        e.pieces([base_x, base_y], units, &mut |p| push_border_piece(p, cmds));
    }
}

fn paint_table(
    t: &TableBox,
    base_x: f32,
    base_y: f32,
    ground: Ground<'_>,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    let tx = base_x + t.origin.x;
    let ty = base_y + t.origin.y;
    /* Per RFC §3.1: paint cell shading + content first, then borders
    on top so border strokes are not hidden behind shading. Skip every
    `VMergeRole::Continue` cell — the matching `Restart` cell visually
    owns the merged region. */
    for row in &t.rows {
        let row_x = tx + row.origin.x;
        let row_y = ty + row.origin.y;
        for cell in &row.cells {
            if matches!(cell.v_merge, engine::VMergeRole::Continue) {
                continue;
            }
            let cell_x = row_x + cell.origin.x;
            let cell_y = row_y + cell.origin.y;
            let (at, size) = cell.frame();
            let (x0, y0) = (row_x + at.x, row_y + at.y);
            let rect = filled([x0, y0, x0 + size.width, y0 + size.height], units);
            /* Shading first — behind content. */
            if let Some([r, g, b, a]) = cell.shading {
                cmds.push(DisplayCmd::FillRect {
                    rect,
                    paint: Paint::solid(Color::from_rgba8(r, g, b, a)),
                });
            }
            /* Recurse — paragraphs + nested tables. Phase 2 audit
            (gap B.1/B.2) — content origin is offset by the cell's
            resolved `<w:tcMar>` / `<w:tblCellMar>` padding so text
            doesn't render flush against the border. */
            let content_x = cell_x + cell.padding_left;
            let content_y = cell_y + cell.padding_top;
            let mut host = Host {
                limit: None,
                decor_clip: cell.decor_clip(),
                ground: cell
                    .shading
                    .map_or(ground, |rgba| Ground::filled(rect, rgba)),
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
                paint_blocks(&cell.content, content_x, content_y, host, units, cmds);
                cmds.push(DisplayCmd::PopClip);
            } else {
                paint_blocks(&cell.content, content_x, content_y, host, units, cmds);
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

/// A gutter run ([`layout::MarkerBox`]: a list marker, a line number)
/// whose origin is relative to `(base_x, base_y)`.
fn paint_marker(
    marker: &layout::MarkerBox,
    base_x: f32,
    base_y: f32,
    ground: Ground<'_>,
    cmds: &mut Vec<DisplayCmd>,
) {
    let m_x = base_x + marker.origin.x;
    let m_baseline = (base_y + marker.origin.y + marker.baseline) as f64;
    let mut pen = 0.0_f32;
    let mut glyphs: Vec<RunGlyph> = Vec::with_capacity(marker.run.glyphs.len());
    for glyph in &marker.run.glyphs {
        if glyph.id != 0 {
            glyphs.push(RunGlyph {
                glyph_id: glyph.id,
                x: (m_x as f64) + (pen as f64) + (glyph.x_offset as f64),
                y: m_baseline - (glyph.y_offset as f64),
            });
        }
        pen += glyph.x_advance;
    }
    if !glyphs.is_empty() {
        let [r, g, b, a] = marker.run.attrs.color;
        let x0 = f64::from(m_x);
        let (bg_color, composite) = lands_on(
            ground,
            &marker.run.attrs,
            letters(
                x0,
                x0 + f64::from(pen),
                m_baseline,
                marker.run.attrs.px_size,
            ),
        );
        cmds.push(DisplayCmd::DrawGlyphRun(GlyphRun {
            font: marker.run.font.clone(),
            px_size: marker.run.attrs.px_size,
            paint: Paint::solid(Color::from_rgba8(r, g, b, a)),
            glyphs,
            faux_bold: marker.run.attrs.faux_bold,
            faux_italic: marker.run.attrs.faux_italic,
            x_scale: marker.run.attrs.fx.x_scale,
            bg_color,
            composite,
            overlaps: false,
        }));
    }
}

/// The box letters of `px_size` need between `x0` and `x1` on `baseline`:
/// the height of a capital above it, of a descender below it.
fn letters(x0: f64, x1: f64, baseline: f64, px_size: f32) -> Rect {
    let px = f64::from(px_size);
    Rect::new(x0, baseline - 0.75 * px, x1, baseline + 0.2 * px)
}

/// The background of a run that covers `rect` on `ground`: its own highlight,
/// or what the ground says ([`Ground::under`]).
fn lands_on(ground: Ground<'_>, attrs: &layout::TextAttrs, rect: Rect) -> (Option<[u8; 4]>, bool) {
    match attrs.bg_color {
        Some(highlight) => (Some(highlight), false),
        None => ground.under(rect),
    }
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

/// One paragraph's list marker, lines and review mark (its shading and
/// borders are [`paint_paragraph_decor`]'s).
fn paint_paragraph(
    para: &ParagraphBox,
    base_x: f32,
    base_y: f32,
    ground: Ground<'_>,
    units: BorderUnits,
    cmds: &mut Vec<DisplayCmd>,
) {
    let para_x = base_x + para.origin.x;
    let para_y = base_y + para.origin.y;
    {
        /* Phase 4 — list marker. Lives in the leading-edge gutter, baseline
        aligned with the first line. Paint it before the line runs so it
        sits visually beside the body text — z-order doesn't matter here,
        but rendering first keeps the loop structure simple. */
        if let Some(marker) = &para.marker {
            paint_marker(marker, para_x, para_y, ground, cmds);
        }
        for line in &para.lines {
            let line_x = para_x + line.origin.x;
            let baseline = (para_y + line.origin.y + line.baseline) as f64;
            let line_top = (para_y + line.origin.y) as f64;
            let line_bottom = line_top + line.height as f64;
            /* One pen across the whole line; runs lie left-to-right in
            visual order, each glyph placed at the cumulative advance. */
            let mut pen = 0.0_f32;
            for run in &line.runs {
                let [r, g, b, a] = run.attrs.color;
                let text_color = Color::from_rgba8(r, g, b, a);
                let run_x0 = (line_x as f64) + (pen as f64);
                let run_start = cmds.len();
                /* Audit gap A.M1 — `<w:vertAlign>` baseline shift. The
                run's glyphs draw at `baseline - shift`: positive shift
                lifts the glyph (superscript), negative drops it
                (subscript). Applied per-run, not per-line, because a
                line typically mixes baseline + shifted runs. */
                let run_baseline = baseline - (run.attrs.baseline_shift_px as f64);
                let mut glyphs: Vec<RunGlyph> = Vec::with_capacity(run.glyphs.len());
                /* Phase 7 — in-line pictures and drawings are emitted in
                line with the run loop so the pen stays in sync, ahead of
                the run's own glyphs (collected apart below). */
                /* Issue #80 — note markers are real superscript glyphs
                now (shaped by `layout::paragraph::shape_note_marker`
                into their own run with a raised baseline), so they
                paint through the ordinary glyph path below. */
                for glyph in &run.glyphs {
                    /* Issue #69 — a FLOATING object's sentinel reserves no
                    width and paints nothing in the line: the object itself
                    is painted from `PageBox::floats` by `paint_floats`.
                    Skip the glyph so a font that has a real glyph for
                    U+FFFC never leaves a zero-advance tofu on the line. */
                    if glyph.float.is_some() {
                        pen += glyph.x_advance;
                        continue;
                    }
                    if let Some(picture) = &glyph.inline_picture {
                        /* It stands on the baseline (its bottom edge); its
                        `inline_object_height` extends upward, matching the
                        line's grown ascent. */
                        let x0 = (line_x as f64) + (pen as f64);
                        let y1 = baseline;
                        let y0 = y1 - (glyph.inline_object_height as f64);
                        let x1 = x0 + (glyph.x_advance as f64);
                        let rect = Rect::new(x0, y0, x1, y1);
                        match picture {
                            InlinePicture::Media(key) => {
                                push_picture(cmds, rect, key.clone(), &Default::default());
                            }
                            /* Issue #191 — its own frame, centred in the box
                            the line reserved. */
                            InlinePicture::Framed(p) => {
                                let size = p.frame.size;
                                push_picture(
                                    cmds,
                                    Rect::from_center_size(
                                        rect.center(),
                                        (f64::from(size.width), f64::from(size.height)),
                                    ),
                                    p.media_key.clone(),
                                    &p.frame.framing,
                                );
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
                    if let Some(kind) = glyph.leader {
                        let x0 = (line_x as f64) + (pen as f64);
                        push_tab_leader(
                            cmds,
                            kind,
                            x0,
                            x0 + glyph.x_advance as f64,
                            baseline,
                            run.attrs.px_size as f64,
                            text_color,
                        );
                        pen += glyph.x_advance;
                        continue;
                    }
                    /* glyph id 0 is .notdef — advance the pen, draw nothing. */
                    if glyph.id != 0 {
                        glyphs.push(RunGlyph {
                            glyph_id: glyph.id,
                            x: (line_x as f64) + (pen as f64) + (glyph.x_offset as f64),
                            y: run_baseline - (glyph.y_offset as f64),
                        });
                    }
                    pen += glyph.x_advance;
                }
                let run_x1 = (line_x as f64) + (pen as f64);
                /* Background highlight — under everything the run paints
                (its glyphs, and the pictures and tab leaders emitted above),
                spanning the run's advance and the line's full height so
                adjacent highlights tile seamlessly (Backlog #1). */
                if let Some([br, bgc, bb, ba]) = run.attrs.bg_color
                    && run_x1 > run_x0
                {
                    cmds.insert(
                        run_start,
                        DisplayCmd::FillRect {
                            rect: Rect::new(run_x0, line_top, run_x1, line_bottom),
                            paint: Paint::solid(Color::from_rgba8(br, bgc, bb, ba)),
                        },
                    );
                }
                if let Some(math) = &run.math {
                    push_formula(cmds, math, run_x0, run_baseline);
                }
                /* Issues #862 / #275 — a check box no face draws. */
                if let Some(shape) = run.check_box_at(run_x0 as f32, run_baseline as f32) {
                    push_check_box(cmds, &shape, text_color);
                }
                if !glyphs.is_empty() {
                    let (bg_color, composite) = lands_on(
                        ground,
                        &run.attrs,
                        letters(run_x0, run_x1, run_baseline, run.attrs.px_size),
                    );
                    cmds.push(DisplayCmd::DrawGlyphRun(GlyphRun {
                        font: run.font.clone(),
                        px_size: run.attrs.px_size,
                        paint: Paint::solid(text_color),
                        glyphs,
                        faux_bold: run.attrs.faux_bold,
                        faux_italic: run.attrs.faux_italic,
                        x_scale: run.attrs.fx.x_scale,
                        bg_color,
                        composite,
                        overlaps: false,
                    }));
                }
                /* Decoration strokes — thin `FillRect`s drawn over the glyphs.
                Y positions are px-size-relative approximations (Backlog #1):
                the underline sits just below the baseline, the strikethrough
                is centred ~one quarter em above it (≈ x-height / 2). */
                let underline_visible = run.attrs.underline.is_visible();
                if (underline_visible || run.attrs.strike) && run_x1 > run_x0 {
                    let px = run.attrs.px_size as f64;
                    let thickness = (px * 0.06).max(1.0);
                    if underline_visible {
                        let top = baseline + px * 0.10;
                        push_underline_pattern(
                            cmds,
                            run.attrs.underline,
                            run_x0,
                            run_x1,
                            top,
                            thickness,
                            text_color,
                        );
                    }
                    if run.attrs.strike {
                        let mid = baseline - px * 0.25;
                        cmds.push(DisplayCmd::FillRect {
                            rect: Rect::new(
                                run_x0,
                                mid - thickness / 2.0,
                                run_x1,
                                mid + thickness / 2.0,
                            ),
                            paint: Paint::solid(text_color),
                        });
                    }
                }
            }
        }
        /* Issue #262 — a tracked change on the paragraph mark: a pilcrow
        just past the logical end of the last line. */
        if let (Some(color), Some(line)) = (para.pilcrow(), para.lines.last()) {
            let width: f32 = line
                .runs
                .iter()
                .flat_map(|r| r.glyphs.iter())
                .map(|g| g.x_advance)
                .sum();
            let line_x = (para_x + line.origin.x) as f64;
            let baseline = (para_y + line.origin.y + line.baseline) as f64;
            let rtl = matches!(para.direction, text_pipeline::ShapingDirection::Rtl);
            push_pilcrow(
                cmds,
                line_x,
                width as f64,
                baseline,
                line.height as f64,
                rtl,
                color,
            );
        }
    }
}

/// Issue #858 — a formula: its glyph runs and its rules, around the baseline.
fn push_formula(cmds: &mut Vec<DisplayCmd>, math: &layout::math::MathBox, x: f64, baseline: f64) {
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
            bg_color: None,
            composite: false,
            overlaps: true,
        }));
    }
    for rule in &math.rules {
        let (x, y) = (x + f64::from(rule.x), baseline + f64::from(rule.y));
        cmds.push(DisplayCmd::FillRect {
            rect: Rect::new(x, y, x + f64::from(rule.width), y + f64::from(rule.height)),
            paint: solid(rule.color),
        });
    }
}

/// Issue #262 — a pilcrow (`¶`) drawn from rectangles (no font needed):
/// top bar, a filled bowl hanging off it and two stems, `height`-scaled,
/// placed just past the end of a line whose content starts at `line_x`
/// and is `width` wide (left of `line_x` for an RTL paragraph).
fn push_pilcrow(
    cmds: &mut Vec<DisplayCmd>,
    line_x: f64,
    width: f64,
    baseline: f64,
    line_height: f64,
    rtl: bool,
    [r, g, b, a]: [u8; 4],
) {
    let h = (line_height * 0.7).max(4.0);
    let w = h * 0.6;
    let gap = h * 0.2;
    let x0 = if rtl {
        line_x - gap - w
    } else {
        line_x + width + gap
    };
    let top = baseline - h * 0.85;
    let bottom = baseline;
    let t = (h * 0.1).max(1.0);
    let paint = Paint::solid(Color::from_rgba8(r, g, b, a));
    for (ax, ay, bx, by) in [
        (x0, top, x0 + w, top + t),
        (x0, top, x0 + w * 0.55, top + h * 0.45),
        (x0 + w * 0.45, top, x0 + w * 0.45 + t, bottom),
        (x0 + w - t, top, x0 + w, bottom),
    ] {
        cmds.push(DisplayCmd::FillRect {
            rect: Rect::new(ax, ay, bx, by),
            paint: paint.clone(),
        });
    }
}

/// Issue #81 — fill a leadered tab's advance `x0..x1` with its leader
/// pattern. Dots / hyphens tile on a grid anchored at x = 0 of the page
/// so the leaders of consecutive TOC entries line up (Word does the
/// same); a small pad keeps them off the neighbouring glyphs.
fn push_tab_leader(
    cmds: &mut Vec<DisplayCmd>,
    kind: layout::TabLeaderKind,
    x0: f64,
    x1: f64,
    baseline: f64,
    px: f64,
    color: Color,
) {
    use layout::TabLeaderKind as K;
    let px = px.max(1.0);
    let pad = px * 0.15;
    let (lo, hi) = (x0 + pad, x1 - pad);
    if hi <= lo {
        return;
    }
    let dot = (px * 0.08).max(1.0);
    let rect = |cmds: &mut Vec<DisplayCmd>, a: f64, top: f64, b: f64, bottom: f64| {
        cmds.push(DisplayCmd::FillRect {
            rect: Rect::new(a, top, b, bottom),
            paint: Paint::solid(color),
        });
    };
    match kind {
        K::Dot | K::MiddleDot => {
            let step = px * 0.33;
            let y = if matches!(kind, K::Dot) {
                baseline - dot
            } else {
                baseline - px * 0.3
            };
            let mut x = (lo / step).ceil() * step;
            /* Issue #422 — bounded tiling; an untileable advance (huge or
            non-finite) paints as a rule instead. */
            let Some(bound) = layout::pattern_tile_bound(x, hi, step) else {
                if lo.is_finite() && hi.is_finite() {
                    rect(cmds, lo, y, hi, y + dot);
                }
                return;
            };
            for _ in 0..bound {
                if x + dot > hi {
                    break;
                }
                rect(cmds, x, y, x + dot, y + dot);
                x += step;
            }
        }
        K::Hyphen => {
            let step = px * 0.4;
            let dash = px * 0.25;
            let y = baseline - px * 0.28;
            let mut x = (lo / step).ceil() * step;
            let Some(bound) = layout::pattern_tile_bound(x, hi, step) else {
                if lo.is_finite() && hi.is_finite() {
                    rect(cmds, lo, y, hi, y + dot);
                }
                return;
            };
            for _ in 0..bound {
                if x + dash > hi {
                    break;
                }
                rect(cmds, x, y, x + dash, y + dot);
                x += step;
            }
        }
        K::Underscore | K::Heavy => {
            let t = if matches!(kind, K::Heavy) {
                dot * 2.0
            } else {
                dot
            };
            let y = baseline + px * 0.1;
            rect(cmds, lo, y, hi, y + t);
        }
    }
}

/// Emit the underline rectangles for a single `(x0..x1, top)` span,
/// patterning the strokes to approximate the OOXML variant. Canvas2D
/// has no native dash array on our `FillRect` path, so dotted / dashed
/// / wavy are tiled as small fills.
///
/// Pattern math (all multiples of `thickness` so the visual weight
/// scales with the font px size, matching Word's screen rendering):
/// - `Single`: one rect across the run.
/// - `Double`: two parallel rects, separated by `2 * thickness`.
/// - `Dotted`: square dots `thickness × thickness`, pitch `2 * thickness`.
/// - `Dashed`: dashes `4 * thickness` wide, pitch `8 * thickness`.
/// - `Wavy`: two-pixel sawtooth — small rects alternating between two Y
///   bands `2 * thickness` apart. Cheap visual approximation of the
///   sinusoidal stroke Word draws; round-trips faithfully because the
///   variant is preserved on the model side.
///
/// Issue #422 — the patterned variants tile at most
/// [`layout::MAX_PATTERN_TILES`] fills; a span that needs more (a run
/// stretched by a giant inline image) or has a non-finite edge paints as
/// one solid stroke. A non-finite span paints nothing.
fn push_underline_pattern(
    cmds: &mut Vec<DisplayCmd>,
    style: engine::UnderlineStyle,
    x0: f64,
    x1: f64,
    top: f64,
    thickness: f64,
    paint_color: peniko::Color,
) {
    use engine::UnderlineStyle::*;
    if !(x0.is_finite() && x1.is_finite() && top.is_finite() && thickness.is_finite()) {
        return;
    }
    let solid = |cmds: &mut Vec<DisplayCmd>, lo: f64, hi: f64, t: f64| {
        if hi > lo {
            cmds.push(DisplayCmd::FillRect {
                rect: Rect::new(lo, t, hi, t + thickness),
                paint: Paint::solid(paint_color),
            });
        }
    };
    match style {
        None => {}
        Single => solid(cmds, x0, x1, top),
        Double => {
            solid(cmds, x0, x1, top);
            solid(cmds, x0, x1, top + thickness * 2.0);
        }
        Dotted => {
            let pitch = (thickness * 2.0).max(2.0);
            let Some(bound) = layout::pattern_tile_bound(x0, x1, pitch) else {
                return solid(cmds, x0, x1, top);
            };
            let mut x = x0;
            for _ in 0..bound {
                if x >= x1 {
                    break;
                }
                let end = (x + thickness).min(x1);
                solid(cmds, x, end, top);
                x += pitch;
            }
        }
        Dashed => {
            let dash = (thickness * 4.0).max(3.0);
            let gap = dash;
            let Some(bound) = layout::pattern_tile_bound(x0, x1, dash + gap) else {
                return solid(cmds, x0, x1, top);
            };
            let mut x = x0;
            for _ in 0..bound {
                if x >= x1 {
                    break;
                }
                let end = (x + dash).min(x1);
                solid(cmds, x, end, top);
                x += dash + gap;
            }
        }
        Wavy => {
            /* Sawtooth: tile pairs of short rects on alternating rows.
            Period = `4 * thickness`; each half-period is one short rect. */
            let half = (thickness * 2.0).max(2.0);
            let Some(bound) = layout::pattern_tile_bound(x0, x1, half) else {
                return solid(cmds, x0, x1, top);
            };
            let top_band = top - thickness;
            let bottom_band = top + thickness;
            let mut x = x0;
            let mut up = true;
            for _ in 0..bound {
                if x >= x1 {
                    break;
                }
                let end = (x + half).min(x1);
                let band_top = if up { top_band } else { bottom_band };
                solid(cmds, x, end, band_top);
                up = !up;
                x += half;
            }
        }
    }
}

#[cfg(test)]
mod leader_tests {
    use super::*;

    #[test]
    fn dot_leader_tiles_small_squares_inside_the_tab_advance() {
        let mut cmds = Vec::new();
        let black = Color::from_rgba8(0, 0, 0, 255);
        push_tab_leader(
            &mut cmds,
            layout::TabLeaderKind::Dot,
            10.0,
            110.0,
            50.0,
            12.0,
            black,
        );
        /* step = 3.96 px over ~96 px of padded span → ~24 dots. */
        assert!(cmds.len() >= 20, "got {} dots", cmds.len());
        for c in &cmds {
            let DisplayCmd::FillRect { rect, .. } = c else {
                panic!("leader paints fills only");
            };
            assert!(rect.x0 >= 10.0 && rect.x1 <= 110.0);
            assert!(rect.y1 <= 50.0 + 0.001, "dots sit on the baseline");
        }
        /* A tab narrower than the padding paints nothing. */
        let mut none = Vec::new();
        push_tab_leader(
            &mut none,
            layout::TabLeaderKind::Dot,
            0.0,
            2.0,
            50.0,
            12.0,
            black,
        );
        assert!(none.is_empty());
        let mut line = Vec::new();
        push_tab_leader(
            &mut line,
            layout::TabLeaderKind::Underscore,
            0.0,
            100.0,
            50.0,
            12.0,
            black,
        );
        assert_eq!(line.len(), 1);
    }

    fn fills(cmds: &[DisplayCmd]) -> Vec<Rect> {
        cmds.iter()
            .map(|c| match c {
                DisplayCmd::FillRect { rect, .. } => *rect,
                other => panic!("decorations paint fills only, got {other:?}"),
            })
            .collect()
    }

    /// Issue #422 — the OOM reproducer's shape: a wavy (dotted, dashed)
    /// underline under a run stretched to 640 730 085 px by an inline image
    /// used to tile ~320 million fills. It now paints ONE solid stroke over
    /// the whole span; non-finite spans paint nothing and terminate.
    #[test]
    fn patterned_underline_over_a_giant_span_is_one_stroke() {
        let black = Color::from_rgba8(0, 0, 0, 255);
        for style in [
            engine::UnderlineStyle::Wavy,
            engine::UnderlineStyle::Dotted,
            engine::UnderlineStyle::Dashed,
        ] {
            let mut cmds = Vec::new();
            push_underline_pattern(&mut cmds, style, 10.0, 640_730_085.0, 50.0, 1.0, black);
            let rects = fills(&cmds);
            assert_eq!(rects.len(), 1, "{style:?}");
            assert_eq!((rects[0].x0, rects[0].x1), (10.0, 640_730_085.0));
            for (x0, x1) in [
                (0.0, f64::INFINITY),
                (f64::NEG_INFINITY, 5.0),
                (f64::NAN, 5.0),
                (1e17, 1e17 + 64.0),
            ] {
                let mut cmds = Vec::new();
                push_underline_pattern(&mut cmds, style, x0, x1, 50.0, 1.0, black);
                assert!(cmds.len() <= 64, "{style:?} {x0}..{x1}: {}", cmds.len());
            }
        }
    }

    /// Issue #422 — under the cap the tiling is exactly the pre-bound loop
    /// (same accumulation, same stop), so goldens cannot move.
    #[test]
    fn patterned_underline_under_the_cap_matches_the_unbounded_loop() {
        let black = Color::from_rgba8(0, 0, 0, 255);
        let (x0, x1, t) = (12.3, 912.7, 1.37);
        let mut cmds = Vec::new();
        push_underline_pattern(
            &mut cmds,
            engine::UnderlineStyle::Wavy,
            x0,
            x1,
            40.0,
            t,
            black,
        );
        let mut expect = Vec::new();
        let half = (t * 2.0f64).max(2.0);
        let mut x = x0;
        let mut up = true;
        while x < x1 {
            let y = if up { 40.0 - t } else { 40.0 + t };
            expect.push(Rect::new(x, y, (x + half).min(x1), y + t));
            up = !up;
            x += half;
        }
        assert_eq!(fills(&cmds), expect);
    }

    /// Issue #422 — the same bound on dot / hyphen tab leaders.
    #[test]
    fn tab_leader_over_a_giant_advance_is_one_rule() {
        let black = Color::from_rgba8(0, 0, 0, 255);
        for kind in [layout::TabLeaderKind::Dot, layout::TabLeaderKind::Hyphen] {
            let mut cmds = Vec::new();
            push_tab_leader(&mut cmds, kind, 0.0, 1e12, 50.0, 12.0, black);
            assert_eq!(fills(&cmds).len(), 1, "{kind:?}");
            let mut cmds = Vec::new();
            push_tab_leader(&mut cmds, kind, 0.0, f64::INFINITY, 50.0, 12.0, black);
            assert!(cmds.is_empty(), "{kind:?}");
        }
    }
}
