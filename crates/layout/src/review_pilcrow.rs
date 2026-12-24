//! Issues #262 / #307 — the end of a paragraph that was put in or taken out: a
//! `¶` of four bars, no font needed, just past where the last line ends. The
//! page and the PDF draw these same bars.

use crate::boxes::ParagraphBox;
use text_pipeline::ShapingDirection;

/// The bars `[left, top, right, bottom]` of the tracked mark of `para`, which
/// stands at `(x, y)`, and their colour. `None`: its mark is not tracked.
pub fn pilcrow_bars(para: &ParagraphBox, (x, y): (f32, f32)) -> Option<([[f64; 4]; 4], [u8; 4])> {
    let (color, line) = (para.pilcrow()?, para.lines.last()?);
    let glyphs = line.runs.iter().flat_map(|r| r.glyphs.iter());
    let width: f32 = glyphs.map(|g| g.x_advance).sum();
    let line_x = f64::from(x + line.origin.x);
    let baseline = f64::from(y + line.origin.y + line.baseline);
    let h = (f64::from(line.height) * 0.7).max(4.0);
    let w = h * 0.6;
    let gap = h * 0.2;
    let x0 = match para.direction {
        ShapingDirection::Rtl => line_x - gap - w,
        ShapingDirection::Ltr => line_x + f64::from(width) + gap,
    };
    let top = baseline - h * 0.85;
    let t = (h * 0.1).max(1.0);
    /* The bar on top, the bowl that hangs off it, two stems. */
    let bars = [
        [x0, top, x0 + w, top + t],
        [x0, top, x0 + w * 0.55, top + h * 0.45],
        [x0 + w * 0.45, top, x0 + w * 0.45 + t, baseline],
        [x0 + w - t, top, x0 + w, baseline],
    ];
    Some((bars, color))
}
