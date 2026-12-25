//! Issue #855 — character spacing and scale (`<w:spacing>`, `<w:w>`), put
//! into the advances of text that is already shaped.
//!
//! Both change where glyphs stand, never which glyphs they are (but for a
//! Latin ligature, [`stands_apart`]): Arabic letters keep their joined
//! shapes and are pulled apart with real gaps, as Word prints them. The line
//! builder and the width probe take their glyphs
//! from the same place (`shape_stretch`), so a line breaks, justifies and
//! places its caret by the same advances.

use crate::boxes::SpanFx;
use text_pipeline::{LanguageForms, ShapedGlyph, ShapingDirection, continues_cluster};

/// Scale the advances of `glyphs` (visual order) and add the spacing after
/// every character: behind each cluster in reading order, so to the right of
/// it left-to-right and to the left of it right-to-left. A cluster without
/// width (a joiner, a direction mark) is no character to space, and none is
/// condensed past its own width (\[MS-DOC\] sprmCDxaSpace: "ignored").
pub(crate) fn space_and_scale(
    glyphs: &mut [ShapedGlyph],
    fx: &SpanFx,
    direction: ShapingDirection,
) {
    if fx.x_scale != 1.0 {
        for g in glyphs.iter_mut() {
            g.x_advance *= fx.x_scale;
            g.x_offset *= fx.x_scale;
        }
    }
    if fx.spacing_px == 0.0 {
        return;
    }
    for cluster in glyphs.chunk_by_mut(|a, b| a.cluster == b.cluster) {
        let width = cluster.iter().map(|g| g.x_advance).sum::<f32>();
        if width <= 0.0 {
            continue;
        }
        let spacing = fx.spacing_px.max(-width);
        if direction == ShapingDirection::Rtl {
            if let Some(first) = cluster.first_mut() {
                first.x_advance += spacing;
                first.x_offset += spacing;
            }
        } else if let Some(last) = cluster.last_mut() {
            last.x_advance += spacing;
        }
    }
}

/// Whether the letters of text with the effects `fx` stand apart: the document
/// does not ask for ligatures (issue #912), or it spaces the letters, and a
/// ligature would keep some of them together and take their spacing. The
/// optional ones are off then (`text_pipeline::ShapeContext::no_ligatures`).
/// Not in the complex scripts: there `liga` holds what the script needs
/// (shadda with kasra, the word Allah), and the letters keep their joined
/// shapes.
pub(crate) fn stands_apart(fx: &SpanFx, complex: bool) -> bool {
    (fx.spacing_px != 0.0 || fx.unjoined) && !complex
}

/// Whether the pairs of letters of text with the effects `fx` keep their own
/// widths (issue #912). A complex script keeps its kerning: some faces place
/// joined letters and marks by it.
pub(crate) fn unkerned(fx: &SpanFx, complex: bool) -> bool {
    fx.unkerned && !complex
}

/// The language text with the effects `fx` is in (issue #1454), where fonts
/// have letters for it.
pub(crate) fn language(fx: &SpanFx, complex: bool) -> Option<LanguageForms> {
    if complex { fx.language_cs } else { fx.language }
}

/// How much of `text`, which begins at the byte `border`, is the rest of the
/// word in front of it.
pub(crate) fn rest_of_word(text: &str, border: usize) -> usize {
    let of_word = |c: char| c.is_alphabetic() || continues_cluster(c);
    let rest = &text[border..];
    match text[..border].chars().next_back() {
        Some(before) if of_word(before) => rest.find(|c| !of_word(c)).unwrap_or(rest.len()),
        _ => 0,
    }
}

/// How much a line grows above and below for the runs `<w:position>` moves
/// off its baseline: what they reach past the others, on top of the line
/// spacing. `runs`: `(ascent, descent, raise)` of each run, `line`: the
/// line's own ascent and descent.
pub(crate) fn growth(runs: &[(f32, f32, f32)], line: (f32, f32)) -> (f32, f32) {
    let past = |reach: fn(&(f32, f32, f32)) -> f32, own: f32| {
        let moved = runs.iter().filter(|r| r.2 != 0.0).map(reach);
        moved.fold(0.0_f32, |max, r| max.max(r - own))
    };
    (
        past(|&(a, _, raise)| a + raise, line.0),
        past(|&(_, d, raise)| d - raise, line.1),
    )
}

#[cfg(test)]
#[path = "char_fx_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "language_tests.rs"]
mod language_tests;
