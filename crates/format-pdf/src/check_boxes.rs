//! Issues #862 / #275 / #1014 — the lines of drawn check boxes, the PDF twin
//! of `render/src/scene.rs` `push_check_box`. What the box says (`☐`, `☒`) is
//! in the text layer beside it ([`crate::color_glyphs::show_text`]).

use crate::run_advance;
use layout::{CheckBoxShape, ParagraphBox};
use pdf_writer::Content;

/// Paint the boxes of `para`, a list's bullet among them, `para_x` / `para_y`
/// its absolute origin in layout space. Outside any text object.
pub(crate) fn paint(
    content: &mut Content,
    page_h: f32,
    para: &ParagraphBox,
    [para_x, para_y]: [f32; 2],
) {
    for (line, from) in para.painted_lines() {
        let baseline = para_y + from.y + line.origin.y + line.baseline;
        let mut x = para_x + from.x + line.origin.x;
        for run in &line.runs {
            if let Some(shape) = run.check_box_at(x, baseline - run.attrs.baseline_shift_px) {
                stroke(content, page_h, &shape, run.attrs.color);
            }
            x += run_advance(run);
        }
    }
}

fn stroke(content: &mut Content, page_h: f32, shape: &CheckBoxShape, [r, g, b, _]: [u8; 4]) {
    let strokes = shape.strokes();
    if !strokes
        .iter()
        .flatten()
        .all(|p| p.x.is_finite() && p.y.is_finite())
    {
        return;
    }
    content.save_state();
    content.set_stroke_rgb(
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    );
    content.set_line_width(shape.stroke);
    for [a, b] in strokes {
        content.move_to(a.x, page_h - a.y);
        content.line_to(b.x, page_h - b.y);
    }
    content.stroke();
    content.restore_state();
}
