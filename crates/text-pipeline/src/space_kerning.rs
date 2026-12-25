//! Issue #108 — text in a face that kerns across a space is not as wide as its
//! words and its spaces are together: Amiri moves a kaf by a quarter of an em
//! under the teh marbuta or the heh the word in front of it ends with. Word
//! fills its lines by the width it prints (132 lines of `arabic-lines`,
//! `tools/layout-compare`), so who adds up words has to know of such a face.
//!
//! Read from the `GPOS` table: some rule of it names the glyph of U+0020. Of
//! our Arabic faces only Amiri has one.

use rustybuzz::ttf_parser::gpos::{PairAdjustment, PositioningSubtable};
use rustybuzz::ttf_parser::opentype_layout::{ChainedContextLookup, ContextLookup};
use rustybuzz::ttf_parser::{Face, GlyphId, LazyArray16};

/// Whether a rule of `face` that places glyphs beside one another names the
/// space.
pub(crate) fn kerns_spaces(face: &Face<'_>) -> bool {
    let (Some(space), Some(table)) = (face.glyph_index(' '), face.tables().gpos) else {
        return false;
    };
    table.lookups.into_iter().any(|lookup| {
        let mut rules = lookup.subtables.into_iter::<PositioningSubtable<'_>>();
        rules.any(|rule| match rule {
            PositioningSubtable::Pair(rule) => of_pair(&rule, space),
            PositioningSubtable::Context(rule) => of_context(&rule, space),
            PositioningSubtable::ChainContext(rule) => of_chain(&rule, space),
            _ => false,
        })
    })
}

fn of_pair(rule: &PairAdjustment<'_>, space: GlyphId) -> bool {
    match rule {
        PairAdjustment::Format1 { coverage, sets } => {
            let second = |i| sets.get(i).is_some_and(|set| set.get(space).is_some());
            coverage.contains(space) || (0..sets.len()).any(second)
        }
        PairAdjustment::Format2 {
            coverage, classes, ..
        } => coverage.contains(space) || classes.1.get(space) != 0,
    }
}

fn names(glyphs: LazyArray16<'_, u16>, space: GlyphId) -> bool {
    glyphs.into_iter().any(|glyph| glyph == space.0)
}

fn of_context(rule: &ContextLookup<'_>, space: GlyphId) -> bool {
    match rule {
        ContextLookup::Format1 { coverage, sets } => {
            let mut rules = sets.into_iter().flatten();
            coverage.contains(space) || rules.any(|rule| names(rule.input, space))
        }
        ContextLookup::Format2 {
            coverage, classes, ..
        } => coverage.contains(space) || classes.get(space) != 0,
        ContextLookup::Format3 {
            coverage,
            coverages,
            ..
        } => coverage.contains(space) || coverages.into_iter().any(|c| c.contains(space)),
    }
}

fn of_chain(rule: &ChainedContextLookup<'_>, space: GlyphId) -> bool {
    match rule {
        ChainedContextLookup::Format1 { coverage, sets } => {
            let mut rules = sets.into_iter().flatten();
            let named = |glyphs| names(glyphs, space);
            coverage.contains(space)
                || rules.any(|r| named(r.backtrack) || named(r.input) || named(r.lookahead))
        }
        ChainedContextLookup::Format2 {
            coverage,
            backtrack_classes,
            input_classes,
            lookahead_classes,
            ..
        } => {
            let classes = [backtrack_classes, input_classes, lookahead_classes];
            coverage.contains(space) || classes.iter().any(|classes| classes.get(space) != 0)
        }
        ChainedContextLookup::Format3 {
            coverage,
            backtrack_coverages,
            input_coverages,
            lookahead_coverages,
            ..
        } => {
            let lists = [backtrack_coverages, input_coverages, lookahead_coverages];
            let mut glyphs = lists.into_iter().flat_map(|list| list.into_iter());
            coverage.contains(space) || glyphs.any(|c| c.contains(space))
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::LoadedFont;

    #[test]
    fn of_our_arabic_faces_amiri_alone_kerns_across_a_space() {
        let face = |bytes: &[u8]| LoadedFont::parse("face".into(), bytes.to_vec()).expect("font");
        let amiri = face(include_bytes!("../../../ts/fonts/Amiri-Regular.ttf"));
        assert!(amiri.kerns_spaces());
        for bytes in [
            &include_bytes!("../../../ts/public/fonts/NotoNaskhArabic-Regular.ttf")[..],
            &include_bytes!("../../../ts/public/fonts/NotoNaskhArabic-Bold.ttf")[..],
        ] {
            assert!(!face(bytes).kerns_spaces());
        }
    }
}
