//! Issue #860 — what Word's own page decorations paint: a text watermark
//! and a horizontal line, each lowered to a [`DrawingBox`] of one path. The
//! box tree places them like any drawing: the watermark floats behind the
//! text of every page its header stands on, the line is as wide as its text
//! line.

use engine::horizontal_line::HorizontalLine;
use engine::watermark::Watermark;
use layout::{
    DrawingBox, DrawingItem, ParagraphConfig, PathItem, Size, StyleSpan, Transform, VectorPath,
};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, OutlineCmd, ShapingDirection};

/// The size the letters are laid out at before they are stretched. Any
/// would do: outlines scale.
const LAYOUT_PX: f32 = 100.0;

/// The slant of an italic the family has no face for (the painters').
const FAUX_SLANT: f32 = 0.22;

/// The extra stem of a bold the family has no face for, in em.
const FAUX_BOLD_EM: f32 = 0.04;

fn px(emu: i64, scale: f32) -> f32 {
    engine::emu_to_pt(emu) * scale
}

/// The unrotated frame of `w`.
pub(crate) fn watermark_size(w: &Watermark, scale: f32) -> Size {
    Size {
        width: px(w.width_emu, scale),
        height: px(w.height_emu, scale),
    }
}

/// The letters of `w`, stretched to its frame and turned about the frame's
/// centre. Measured in Word's page rendering: the text's advance width fills
/// the frame's width and the face's ascent + descent its height, so a
/// capital stands `descent` above the frame's bottom edge.
pub(crate) fn watermark_drawing(w: &Watermark, fonts: &FontStack, scale: f32) -> DrawingBox {
    let size = watermark_size(w, scale);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    w.hash(&mut h);
    scale.to_bits().hash(&mut h);
    let mut items = Vec::new();
    if let Some((path, natural)) = letters(w, fonts, &mut h)
        && natural.width > 0.0
        && natural.height > 0.0
        && size.width > 0.0
        && size.height > 0.0
    {
        let turn = (w.rotation as f64 / 60_000.0).to_radians() as f32;
        let (cx, cy) = (size.width / 2.0, size.height / 2.0);
        let place = Transform::scale(size.width / natural.width, size.height / natural.height)
            .then(Transform::translate(-cx, -cy))
            .then(Transform::rotate(turn))
            .then(Transform::translate(cx, cy));
        items.push(DrawingItem::Path(Arc::new(
            PathItem::filled(path, w.color).with_transform(place),
        )));
    }
    DrawingBox {
        size,
        items,
        key: h.finish(),
    }
}

/// The outlines of the text on one line, from the top left corner of its
/// `(advance width, ascent + descent)` box. One path, so overlapping
/// letters of a see-through watermark do not darken.
fn letters(w: &Watermark, fonts: &FontStack, key: &mut impl Hasher) -> Option<(VectorPath, Size)> {
    let family = Some(w.font.trim()).filter(|f| !f.is_empty());
    let spans = [StyleSpan {
        start: 0,
        end: w.text.len() as u32,
        px_size: LAYOUT_PX,
        color: w.color,
        bold: w.bold,
        italic: w.italic,
        underline: Default::default(),
        strike: false,
        bg_color: None,
        font_family: family.map(str::to_string),
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
    }];
    let base_direction = match text_pipeline::first_strong_direction(&w.text) {
        Some(ShapingDirection::Rtl) => ShapingDirection::Rtl,
        _ => ShapingDirection::Ltr,
    };
    let para = layout::layout_paragraph(ParagraphConfig {
        text: &w.text,
        fonts,
        inline_objects: &[],
        spans: &spans,
        base_direction,
        max_width: 1.0e6,
        line_height: LAYOUT_PX,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: LAYOUT_PX,
        tab_stops_px: &[],
        font_line: None,
        hyphenation: None,
    });
    let line = para.lines.first()?;
    let faces: Vec<_> = line
        .runs
        .iter()
        .filter_map(|r| fonts.face(&r.font))
        .collect();
    let (mut ascent, mut descent) = (0.0f32, 0.0f32);
    for f in &faces {
        let (a, d) = f.em_extents();
        ascent = ascent.max(a * LAYOUT_PX);
        descent = descent.max(d * LAYOUT_PX);
    }
    let mut path = VectorPath::new();
    let mut pen = 0.0f32;
    for run in &line.runs {
        run.font.hash(key);
        let face = fonts.face(&run.font);
        for g in &run.glyphs {
            let (x, y) = (pen + g.x_offset, ascent - g.y_offset);
            pen += g.x_advance;
            let Some(outline) = face
                .filter(|_| g.id != 0)
                .and_then(|f| f.glyph_outline(g.id, LAYOUT_PX).ok())
            else {
                continue;
            };
            let slant = if run.attrs.faux_italic {
                FAUX_SLANT
            } else {
                0.0
            };
            append(&mut path, &outline, x, y, slant);
            if run.attrs.faux_bold {
                append(&mut path, &outline, x + FAUX_BOLD_EM * LAYOUT_PX, y, slant);
            }
        }
    }
    let natural = Size {
        width: pen,
        height: ascent + descent,
    };
    (!path.is_empty()).then_some((path, natural))
}

fn append(path: &mut VectorPath, outline: &[OutlineCmd], x: f32, y: f32, slant: f32) {
    /* A glyph's outline counts up from the baseline. */
    let at = |[gx, gy]: [f32; 2]| (x + gx + slant * gy, y - gy);
    for c in outline {
        match *c {
            OutlineCmd::MoveTo(p) => {
                let p = at(p);
                path.move_to(p.0, p.1);
            }
            OutlineCmd::LineTo(p) => {
                let p = at(p);
                path.line_to(p.0, p.1);
            }
            OutlineCmd::QuadTo(c, p) => {
                let (c, p) = (at(c), at(p));
                path.quad_to(c.0, c.1, p.0, p.1);
            }
            OutlineCmd::CurveTo(c1, c2, p) => {
                let (c1, c2, p) = (at(c1), at(c2), at(p));
                path.cubic_to(c1.0, c1.1, c2.0, c2.1, p.0, p.1);
            }
            OutlineCmd::Close => {
                path.close();
            }
        }
    }
}

/// The bar of `l` in a text line `line` px wide.
pub(crate) fn line_drawing(l: &HorizontalLine, line: f32, scale: f32) -> DrawingBox {
    let size = Size {
        width: line.max(0.0),
        height: px(l.height_emu, scale),
    };
    let (x, width) = l.bar(size.width, scale);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    l.hash(&mut h);
    scale.to_bits().hash(&mut h);
    let [r, g, b] = l.color;
    DrawingBox {
        size,
        items: vec![DrawingItem::Path(Arc::new(PathItem::filled(
            VectorPath::rect(x, 0.0, width, size.height),
            [r, g, b, 255],
        )))],
        key: h.finish(),
    }
}
