//! Issue #861 — colour emoji in a PDF.
//!
//! A glyph of a colour-bitmap face (Noto Color Emoji) is a PNG: no embedded
//! PDF font can hold it, and the face itself is megabytes. Each glyph shown is
//! one image XObject, painted where the canvas paints it ([`paint`]).
//!
//! `Do` is not allowed inside a text object, so the emoji's TEXT is a layer of
//! its own ([`show_text`]): an invisible space in the run's own face, as wide as
//! the picture, inside a `/Span << /ActualText (…) >>` sequence. A reader finds,
//! selects and copies the emoji there. In a tagged export that span is the
//! paragraph's content and the picture is an artifact. Issue #1014 — a check box
//! drawn as lines ([`crate::check_boxes`]) has the same layer.

use crate::text_map::{self, RunSource, UnicodeMap};
use crate::{Res, for_each_paragraph, run_advance};
use layout::math::{MathGlyph, MathGlyphRun};
use layout::{PageBox, ParagraphBox, PositionedGlyph, VisualRun};
use pdf_writer::types::TextRenderingMode;
use pdf_writer::{Content, Name, Str, TextStr};
use std::collections::HashMap;
use text_pipeline::{FontStack, LoadedFont};

/// A colour face's id and one of its glyphs.
pub(crate) type ColorKey = (String, u16);

/// Every glyph run `page` paints: markers, line numbers and the small texts
/// over words (issue #1189) included.
pub(crate) fn for_each_run(page: &PageBox, f: &mut impl FnMut(&VisualRun)) {
    let mut collect = |para: &ParagraphBox| {
        for run in para.painted_lines().flat_map(|(line, _)| &line.runs) {
            f(run);
        }
    };
    for_each_paragraph(&page.blocks, &mut collect);
    for hf in [&page.header, &page.footer].into_iter().flatten() {
        for_each_paragraph(&hf.blocks, &mut collect);
    }
    page.footnotes.for_each_paragraph(&mut collect);
    page.endnotes.for_each_paragraph(&mut collect);
    for tb in page.floats.iter().filter_map(|f| f.text_box.as_deref()) {
        tb.for_each_story_blocks(&mut |blocks| for_each_paragraph(blocks, &mut collect));
    }
    /* Issue #856 — the text of drawings. */
    crate::for_each_drawing(page, &mut |d| {
        for t in d.texts() {
            for_each_paragraph(&t.blocks, &mut collect);
        }
    });
    for n in &page.decor.line_numbers {
        n.line.runs.iter().for_each(&mut *f);
    }
}

fn color_face<'s>(run: &VisualRun, fonts: &'s FontStack) -> Option<&'s LoadedFont> {
    fonts.face(&run.font).filter(|f| f.is_color())
}

/// Whether what `run` shows is painted beside its text: the pictures of a
/// colour face, the lines of a check box.
pub(crate) fn beside_text(run: &VisualRun, fonts: &FontStack) -> bool {
    color_face(run, fonts).is_some() || run.check_box_at(0.0, 0.0).is_some()
}

/// The font a run's text layer is in, the one to embed: its own; for a run
/// painted beside its text one that has a space, for a colour face the text
/// face its line metrics come from (else any), `None` when no text face is
/// loaded.
pub(crate) fn text_font<'a>(run: &'a VisualRun, fonts: &'a FontStack) -> Option<&'a str> {
    let own = fonts.face(&run.font).filter(|f| !f.is_color());
    if !beside_text(run, fonts) || own.is_some_and(|f| f.glyph_id(' ').is_some()) {
        return Some(&run.font);
    }
    let any = || {
        fonts
            .resolve_covering(' ')
            .filter(|(_, face)| !face.is_color())
            .map(|(id, _)| id)
    };
    run.metrics_font
        .as_ref()
        .filter(|id| fonts.face(id).is_some_and(|f| !f.is_color()))
        .or_else(any)
        .map(String::as_str)
}

/// The glyphs of `run`'s formula that are pictures (an emoji in its words).
fn of_formula<'r>(
    run: &'r VisualRun,
    fonts: &'r FontStack,
) -> impl Iterator<Item = (&'r MathGlyphRun, &'r MathGlyph)> {
    let picture = |r: &&MathGlyphRun| fonts.face(&r.font).is_some_and(LoadedFont::is_color);
    run.math
        .iter()
        .flat_map(|m| &m.runs)
        .filter(picture)
        .flat_map(|r| r.glyphs.iter().map(move |g| (r, g)))
}

/// The colour glyphs `page` shows, in paint order.
pub(crate) fn used(page: &PageBox, fonts: &FontStack) -> Vec<ColorKey> {
    let mut keys: Vec<ColorKey> = Vec::new();
    for_each_run(page, &mut |run| {
        for (r, g) in of_formula(run, fonts) {
            let key = (r.font.clone(), g.id);
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        if color_face(run, fonts).is_some() {
            for g in run.glyphs.iter().filter(|g| text_map::shows(g)) {
                let key = (run.font.clone(), g.id);
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
    });
    keys
}

/// The `/ToUnicode` entry of the space [`show_text`] shows.
pub(crate) fn add_mappings(
    run: &VisualRun,
    fonts: &FontStack,
    maps: &mut HashMap<String, UnicodeMap>,
) {
    if beside_text(run, fonts)
        && let Some(font) = text_font(run, fonts)
        && let Some(space) = fonts.face(font).and_then(|f| f.glyph_id(' '))
    {
        maps.entry(font.to_string())
            .or_default()
            .entry(space)
            .or_insert_with(|| vec![' ']);
    }
}

/// [`crate::show_run`] for a run painted beside its text: the text layer.
/// `None` for any other run; else the run's advance.
pub(crate) fn show_text(
    content: &mut Content,
    page_h: f32,
    run: &VisualRun,
    src: &RunSource<'_>,
    [run_x, baseline]: [f32; 2],
    res: &Res<'_>,
) -> Option<f32> {
    if !beside_text(run, res.stack) {
        return None;
    }
    let pictures = color_face(run, res.stack).is_some();
    let layer = text_font(run, res.stack).and_then(|font| {
        let face = res.stack.face(font)?;
        let space = face.glyph_id(' ')?;
        let width = face.glyph_metrics(' ', run.attrs.px_size).ok()?;
        let width = width.advance_width;
        let (_, fo) = res.fonts.iter().find(|(id, _)| id == font)?;
        (width > 0.0).then_some((fo, space, width))
    });
    if let Some((fo, _, _)) = layer {
        content.set_font(Name(fo.resource.as_bytes()), run.attrs.px_size);
        content.set_text_rendering_mode(TextRenderingMode::Invisible);
    }
    let y = page_h - (baseline - run.attrs.baseline_shift_px);
    let mut pen = 0.0_f32;
    for cluster in text_map::run_clusters(run, src) {
        let glyphs = &run.glyphs[cluster.glyphs.clone()];
        let x = run_x + pen;
        let advance: f32 = glyphs.iter().map(|g| g.x_advance).sum();
        pen += advance;
        let shows = |g: &&PositionedGlyph| !pictures || text_map::shows(g);
        let mut shown = glyphs.iter().filter(shows).peekable();
        let Some(first) = shown.peek().copied() else {
            continue;
        };
        if pictures && !shown.any(|g| res.color.contains_key(&(run.font.clone(), g.id))) {
            res.notes.borrow_mut().not_drawn(cluster.source_text());
        }
        let (Some((fo, space, width)), Some(text)) = (layer, cluster.source_text()) else {
            continue;
        };
        if !(x.is_finite() && y.is_finite() && advance.is_finite()) {
            res.notes.borrow_mut().non_finite += 1;
            continue;
        }
        if let Some(sem) = res.sem {
            sem.glyph(content, run.source_range.start + first.cluster);
        }
        content
            .begin_marked_content_with_properties(Name(b"Span"))
            .properties()
            .actual_text(TextStr(text));
        content.set_text_matrix([advance / width, 0.0, 0.0, 1.0, x, y]);
        content.show(Str(&fo.show_code(space).to_be_bytes()));
        content.end_marked_content();
        if let Some(sem) = res.sem {
            sem.cluster_done(run, &cluster, 1);
        }
    }
    if layer.is_some() {
        content.set_text_rendering_mode(TextRenderingMode::Fill);
    }
    Some(pen)
}

/// Paint the pictures of `para`'s colour runs, `para_x` / `para_y` its
/// absolute origin in layout space.
pub(crate) fn paint(
    content: &mut Content,
    page_h: f32,
    para: &ParagraphBox,
    [para_x, para_y]: [f32; 2],
    res: &Res<'_>,
) {
    if res.color.is_empty() {
        return;
    }
    let mut paint_glyph = |font: &String, id: u16, [x, y]: [f32; 2], [px, x_scale]: [f32; 2]| {
        let glyph = res.stack.face(font).and_then(|f| f.color_glyph(id));
        let (Some(name), Some(glyph)) = (res.color.get(&(font.clone(), id)), glyph) else {
            return;
        };
        let [x, top, w, h] = glyph.rect_at(x, y, px, x_scale);
        if !(w > 0.0 && h > 0.0 && [x, top, w, h].iter().all(|v| v.is_finite())) {
            return;
        }
        content.save_state();
        content.transform([w, 0.0, 0.0, h, x, page_h - (top + h)]);
        content.x_object(Name(name.as_bytes()));
        content.restore_state();
    };
    let mut paint_run = |run: &VisualRun, x: f32, baseline: f32| {
        let baseline = baseline - run.attrs.baseline_shift_px;
        for (r, g) in of_formula(run, res.stack) {
            paint_glyph(&r.font, g.id, [x + g.x, baseline + g.y], [r.px_size, 1.0]);
        }
        if color_face(run, res.stack).is_none() {
            return;
        }
        let mut pen = x;
        for g in &run.glyphs {
            let at = pen + g.x_offset;
            pen += g.x_advance;
            if text_map::shows(g) {
                let y = baseline - g.y_offset;
                let size = [run.attrs.px_size, run.attrs.fx.x_scale];
                paint_glyph(&run.font, g.id, [at, y], size);
            }
        }
    };
    for (line, from) in para.painted_lines() {
        let baseline = para_y + from.y + line.origin.y + line.baseline;
        let mut x = para_x + from.x + line.origin.x;
        for run in &line.runs {
            paint_run(run, x, baseline);
            x += run_advance(run);
        }
    }
}
