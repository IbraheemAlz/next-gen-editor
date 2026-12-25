//! Issues #1342 / #1208 / #912: what is drawn at letters, in the PDF. The
//! geometry is the page's (`layout::letter_paint`).

use crate::{FAUX_ITALIC_SHEAR, Res, fill_decoration_rect, run_advance, stroke_borders, text_map};
use layout::letter_paint::{self, LetterInk};
use layout::{BorderUnits, ParagraphBox};
use pdf_writer::types::TextRenderingMode;
use pdf_writer::{Content, Name, Str, TextStr};

/// The lines under and through the letters of `para`, the boxes around them
/// and the marks on them. Outside any text object.
pub(crate) fn ink(
    content: &mut Content,
    page_h: f32,
    para: &ParagraphBox,
    [para_x, para_y]: [f32; 2],
    res: &Res<'_>,
) {
    for (line, from) in para.painted_lines() {
        let x = para_x + from.x + line.origin.x;
        let baseline = para_y + from.y + line.origin.y + line.baseline;
        let at = (f64::from(x), f64::from(baseline));
        let mut borders = Vec::new();
        letter_paint::at_letters(line, at, res.units, &mut |ink| match ink {
            LetterInk::Rect(rect, color) => {
                let [x0, y0, x1, y1] = rect.map(|v| v as f32);
                set_fill(content, color);
                fill_decoration_rect(content, page_h, x0, x1, y0, y1 - y0);
            }
            LetterInk::Border(piece) => borders.push(piece),
            LetterInk::Path(item) => crate::drawing::emit_line_art(content, page_h, &item),
        });
        if !borders.is_empty() {
            stroke_borders(content, page_h, |emit| borders.into_iter().for_each(emit));
        }
    }
}

fn set_fill(content: &mut Content, color: [u8; 4]) {
    let [r, g, b, _] = color.map(|c| f32::from(c) / 255.0);
    content.set_fill_rgb(r, g, b);
}

/// The shadow and the relief behind the letters of `para`: the glyphs once
/// more, which say nothing to a reader. Outside any text object.
pub(crate) fn copies(
    content: &mut Content,
    page_h: f32,
    para: &ParagraphBox,
    [para_x, para_y]: [f32; 2],
    res: &Res<'_>,
) {
    for (line, from) in para.painted_lines() {
        let baseline = para_y + from.y + line.origin.y + line.baseline;
        let mut x = para_x + from.x + line.origin.x;
        for run in &line.runs {
            let from = x;
            x += run_advance(run);
            let look = letter_paint::letters(&run.attrs, BorderUnits::PDF);
            let font = res.fonts.iter().find(|(id, _)| id == &run.font);
            let Some((_, fo)) = font.filter(|_| !look.copies.is_empty()) else {
                continue;
            };
            let a = &run.attrs;
            if !(from.is_finite() && baseline.is_finite() && a.px_size.is_finite()) {
                continue;
            }
            content.begin_text();
            content
                .begin_marked_content_with_properties(Name(b"Span"))
                .properties()
                .actual_text(TextStr(""));
            content.set_font(Name(fo.resource.as_bytes()), a.px_size);
            let shear = if a.faux_italic {
                FAUX_ITALIC_SHEAR
            } else {
                0.0
            };
            let wide = a.fx.x_scale;
            for ([dx, dy], color) in look.copies {
                set_fill(content, color);
                if a.faux_bold {
                    let [r, g, b, _] = color.map(|c| f32::from(c) / 255.0);
                    content.set_stroke_rgb(r, g, b);
                    content.set_line_width((a.px_size / 22.0).max(0.25));
                    content.set_text_rendering_mode(TextRenderingMode::FillStroke);
                }
                let mut pen = from + dx as f32;
                let foot = page_h - (baseline - a.baseline_shift_px + dy as f32);
                for glyph in &run.glyphs {
                    let at = [pen + glyph.x_offset, foot + glyph.y_offset];
                    pen += glyph.x_advance;
                    if text_map::shows(glyph) && at.iter().all(|v| v.is_finite()) {
                        content.set_text_matrix([wide, 0.0, shear * wide, 1.0, at[0], at[1]]);
                        content.show(Str(&fo.show_code(glyph.id).to_be_bytes()));
                    }
                }
            }
            if a.faux_bold {
                content.set_text_rendering_mode(TextRenderingMode::Fill);
            }
            content.end_marked_content();
            content.end_text();
        }
    }
}

#[cfg(test)]
#[path = "letters_tests.rs"]
mod tests;
