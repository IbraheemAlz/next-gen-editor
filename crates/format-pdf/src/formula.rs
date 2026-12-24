//! Issue #858 — a formula on a PDF page.
//!
//! Its glyphs are shown where layout set them, from the embedded fonts, in
//! one `/Span << /ActualText >>` sequence: a reader extracts, searches and
//! speaks what the formula reads as in one line, not its glyphs in the order
//! they were painted. In a tagged export the sequence is a `Formula` element
//! (ISO 32000-1 §14.8.4.5) whose `/Alt` is that text. The rules — fraction
//! bars, the lines of a root or a box — are filled rectangles, which no text
//! object may hold: they follow the paragraph's text, as an artifact.

use crate::text_map::UnicodeMap;
use crate::{
    ArtifactKind, FAUX_ITALIC_SHEAR, Res, artifact_begin, artifact_end, emit_underline_pattern,
    fill_decoration_rect,
};
use layout::math::{MathBox, MathGlyphRun};
use layout::{ParagraphBox, TextAttrs, VisualRun};
use pdf_writer::types::TextRenderingMode;
use pdf_writer::{Content, Name, Str, TextStr};
use std::collections::HashMap;
use text_pipeline::FontStack;

/// The text faces `run`'s formula is set in, the ones to embed. The glyphs of
/// a colour face are pictures ([`crate::color_glyphs`]).
pub(crate) fn fonts<'r>(
    run: &'r VisualRun,
    stack: &'r FontStack,
) -> impl Iterator<Item = &'r String> {
    let runs = run.math.iter().flat_map(|m| &m.runs);
    runs.map(|r| &r.font)
        .filter(|id| !is_picture_face(stack, id))
}

fn is_picture_face(stack: &FontStack, id: &str) -> bool {
    stack.face(id).is_some_and(|f| f.is_color())
}

/// What each glyph of `run`'s formula stands for: its own character, or —
/// for a part of a grown bracket — the character in front of it.
pub(crate) fn add_mappings(run: &VisualRun, maps: &mut HashMap<String, UnicodeMap>) {
    for r in run.math.iter().flat_map(|m| &m.runs) {
        let map = maps.entry(r.font.clone()).or_default();
        let mut last = ' ';
        for g in &r.glyphs {
            last = g.ch.unwrap_or(last);
            map.entry(g.id).or_insert_with(|| vec![last]);
        }
    }
}

/// Show `math`'s glyphs, inside the paragraph's open text object, with its
/// left edge on `x` and its baseline on `baseline` (layout space). `para` is
/// the paragraph it stands in, at source byte `at`.
pub(crate) fn show(
    content: &mut Content,
    page_h: f32,
    math: &MathBox,
    para: u32,
    at: u32,
    [x, baseline]: [f32; 2],
    res: &Res<'_>,
) {
    let tagged = res
        .sem
        .is_some_and(|s| s.formula_begin(content, para, at, &math.text));
    content
        .begin_marked_content_with_properties(Name(b"Span"))
        .properties()
        .actual_text(TextStr(&math.text));
    for run in &math.runs {
        show_run(content, page_h, run, [x, baseline], res);
    }
    content.end_marked_content();
    if tagged && let Some(sem) = res.sem {
        sem.formula_end(content);
    }
}

fn show_run(
    content: &mut Content,
    page_h: f32,
    run: &MathGlyphRun,
    [x, baseline]: [f32; 2],
    res: &Res<'_>,
) {
    if is_picture_face(res.stack, &run.font) {
        for g in &run.glyphs {
            if !res.color.contains_key(&(run.font.clone(), g.id)) {
                let ch = g.ch.map(String::from);
                res.notes.borrow_mut().not_drawn(ch.as_deref());
            }
        }
        return;
    }
    let Some((_, font)) = res.fonts.iter().find(|(id, _)| id == &run.font) else {
        *res.notes
            .borrow_mut()
            .font_missing
            .entry(run.font.clone())
            .or_default() += run.glyphs.len();
        return;
    };
    if !run.px_size.is_finite() {
        res.notes.borrow_mut().non_finite += run.glyphs.len();
        return;
    }
    let [r, g, b, _] = run.color.map(|c| f32::from(c) / 255.0);
    content.set_font(Name(font.resource.as_bytes()), run.px_size);
    content.set_fill_rgb(r, g, b);
    if run.faux_bold {
        content.set_stroke_rgb(r, g, b);
        content.set_line_width((run.px_size / 22.0).max(0.25));
        content.set_text_rendering_mode(TextRenderingMode::FillStroke);
    }
    let shear = if run.faux_italic {
        FAUX_ITALIC_SHEAR
    } else {
        0.0
    };
    for g in run.glyphs.iter().filter(|g| g.id != 0) {
        let (gx, gy) = (x + g.x, page_h - (baseline + g.y));
        if !(gx.is_finite() && gy.is_finite()) {
            res.notes.borrow_mut().non_finite += 1;
            continue;
        }
        content.set_text_matrix([1.0, 0.0, shear, 1.0, gx, gy]);
        content.show(Str(&font.show_code(g.id).to_be_bytes()));
    }
    if run.faux_bold {
        content.set_text_rendering_mode(TextRenderingMode::Fill);
    }
}

/// Fill the strokes of `attrs` under and through `math`, which stands at
/// `(x, baseline)`, in the colour set before.
pub(crate) fn decorate(
    content: &mut Content,
    page_h: f32,
    math: &MathBox,
    [x, baseline]: [f32; 2],
    attrs: &TextAttrs,
) {
    let thickness = |px: f32| (px * 0.06).max(1.0);
    for s in math.underlines() {
        let (style, top) = (attrs.underline, baseline + s.y);
        let t = thickness(s.px_size);
        emit_underline_pattern(content, page_h, style, x + s.x0, x + s.x1, top, t);
    }
    for s in math.strikes().filter(|_| attrs.strike) {
        let t = thickness(s.px_size);
        let top = baseline + s.y - t / 2.0;
        fill_decoration_rect(content, page_h, x + s.x0, x + s.x1, top, t);
    }
}

/// Fill the rules of every formula of `para`, whose own origin is at
/// `(para_x, para_y)`.
pub(crate) fn rules(
    content: &mut Content,
    page_h: f32,
    para: &ParagraphBox,
    para_x: f32,
    para_y: f32,
    res: &Res<'_>,
) {
    let has_rules = |r: &VisualRun| r.math.as_ref().is_some_and(|m| !m.rules.is_empty());
    if !para.lines.iter().flat_map(|l| &l.runs).any(has_rules) {
        return;
    }
    artifact_begin(content, res, ArtifactKind::Decoration);
    for line in &para.lines {
        let baseline = para_y + line.origin.y + line.baseline;
        let mut x = para_x + line.origin.x;
        for run in &line.runs {
            for rule in run.math.iter().flat_map(|m| &m.rules) {
                let [r, g, b, _] = rule.color.map(|c| f32::from(c) / 255.0);
                content.set_fill_rgb(r, g, b);
                let (x0, top) = (x + rule.x, baseline + rule.y - run.attrs.baseline_shift_px);
                fill_decoration_rect(content, page_h, x0, x0 + rule.width, top, rule.height);
            }
            x += crate::run_advance(run);
        }
    }
    artifact_end(content, res);
}
