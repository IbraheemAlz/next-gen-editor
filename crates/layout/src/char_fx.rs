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
use text_pipeline::{
    FontStack, LanguageForms, Resolved, ShapedGlyph, ShapingDirection, continues_cluster,
};

/// The small letters of small capitals (`<w:smallCaps>`), of the large ones.
const SMALL_CAPS_SCALE: f32 = 0.8;

/// The size in points of letters raised or lowered (`<w:vertAlign>`) beside
/// text of `size_pt`, in a font that has them `scale` times as large
/// ([`text_pipeline::script_scale`]): Word rounds it to the half point.
pub fn script_size(size_pt: f32, scale: f32) -> f32 {
    half_points(size_pt * scale)
}

/// The size in points of the small ones among small capitals of `size_pt`.
pub fn small_caps_size(size_pt: f32) -> f32 {
    half_points(size_pt * SMALL_CAPS_SCALE)
}

fn half_points(size_pt: f32) -> f32 {
    (size_pt * 2.0).round() / 2.0
}

/// How far above the baseline letters in `font` of the size `size` stand that
/// are raised beside text of the size `beside`, and below it (the answer is
/// negative) those lowered beside text of the size `-beside`.
///
/// They stand as far off as their font asks, but a raised letter reaches no
/// higher than the line of the text beside it, and a lowered one no lower: no
/// line ever grows by them. Read off Word's own PDF (`raised` and
/// `raised-more` of `tools/layout-compare`): twenty fonts, 8 to 48 pt.
pub(crate) fn script_shift(beside: f32, size: f32, fonts: &FontStack, font: &Resolved<'_>) -> f32 {
    if beside == 0.0 {
        return 0.0;
    }
    let own = || fonts.line_metrics(font.id);
    let named = font.metrics_id.and_then(|id| fonts.line_metrics(id));
    let Some(line) = named.or_else(own) else {
        return 0.0;
    };
    let asked = fonts.script_offsets(font);
    let (top, bottom) = line.scaled(beside.abs());
    let (ascent, descent) = line.caret_extents(size);
    if beside > 0.0 {
        (asked.up * beside).min(top - ascent)
    } else {
        (asked.down * beside).max(descent - bottom)
    }
}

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
            /* To the left of the cluster, and in the room of the letter: a vowel
            sign in front of it takes none (issue #1504, a PDF tells the signs
            from the letters by that). */
            let letter = cluster.iter().position(|g| g.x_advance > 0.0);
            let upto = letter.unwrap_or(0);
            for g in &mut cluster[..=upto] {
                g.x_offset += spacing;
            }
            cluster[upto].x_advance += spacing;
        } else if let Some(last) = cluster.last_mut() {
            last.x_advance += spacing;
        }
    }
}

/// Whether the letters of text with the effects `fx` stand apart: the document
/// does not ask for ligatures (issue #912), or it spaces the letters, and a
/// ligature would keep some of them together and take their spacing. The
/// optional ones are off then (`text_pipeline::ShapeContext::no_ligatures`).
/// So they do under emphasis marks: each letter has its own.
/// Not in the complex scripts: there `liga` holds what the script needs
/// (shadda with kasra, the word Allah), and the letters keep their joined
/// shapes.
pub(crate) fn stands_apart(fx: &SpanFx, complex: bool) -> bool {
    let marked = fx.letters.mark != engine::EmphasisMark::None;
    (fx.spacing_px != 0.0 || fx.unjoined || marked) && !complex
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

/// The features the font is asked for in text with the effects `fx` (issue
/// #912).
pub(crate) fn features(
    fx: &SpanFx,
    complex: bool,
) -> impl Iterator<Item = ([u8; 4], bool)> + use<> {
    let asks = if complex {
        engine::Typography::default()
    } else {
        fx.typography
    };
    asks.features(stands_apart(fx, complex))
}

#[cfg(test)]
#[path = "char_fx_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "language_tests.rs"]
mod language_tests;
