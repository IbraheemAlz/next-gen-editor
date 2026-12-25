//! `text-pipeline` — Unicode BiDi + shaping + line-break + Kashida justify.
//!
//! Phase 1 weeks 5–6:  `fonts` (load + metrics + raster via swash).
//! Phase 1 weeks 7–9:  `shape` (rustybuzz integration).
//! Phase 1 weeks 10–13:`bidi` + `line_break` + `justify`.
//! Phase 3: `justify_kashida` (which letters are drawn out) + `script` (Unicode
//! script detection + per-script font resolution, §13.A).
//! Issue #329: `substitution` (metric-compatible font substitution table).
//! Issue #730: `symbol_fonts` (Symbol / Wingdings code pages -> Unicode).
//! Issue #861: `coverage` (which characters a missing glyph would lose),
//! `emoji` (which clusters are colour emoji) + `color_glyph` (their pictures).
//! Issue #845: `normalize` (Unicode decomposition for comparing text).
//! Issues #1306 / #1307: `named_face` (the fonts of a document and of the
//! user, which serve only the text that names them).
//! Issue #1479: `named_weight` (the weights of a variable font a document names).
//! Issue #1454: `language` (the letters a font has for one language).

pub mod bidi;
pub mod color_glyph;
mod composite;
pub mod coverage;
pub mod emoji;
pub mod fonts;
#[cfg(test)]
mod glyph_limit_tests;
#[cfg(test)]
mod glyph_place_tests;
pub mod hyphenate;
mod instance;
pub mod justify;
pub mod justify_kashida;
mod language;
pub mod line_break;
pub mod math_font;
pub mod named_face;
mod named_weight;
pub mod normalize;
mod owned_face;
pub mod script;
pub mod shape;
mod space_kerning;
pub mod stand_in;
mod still_file;
#[cfg(test)]
mod style_file_tests;
pub mod substitution;
pub mod symbol_fonts;
/// Issue #707 — bold / italic variants of the shipped faces, synthesized for
/// tests (see the module docs). Hidden: nothing in the engine calls it.
#[doc(hidden)]
pub mod test_fonts;

pub use bidi::{
    BidiAnalysis, ParagraphBidi, RunOrder, TypedKind, TypedMark, VisualRun, analyze_bidi,
    first_strong_direction, typed_marks,
};
pub use color_glyph::{ColorBitmap, ColorGlyph};
pub use coverage::needs_glyph;
pub use emoji::{emoji_presentation, may_hold_emoji};
pub use fonts::{
    FamilyMatch, FamilyResolution, FontError, FontId, FontMetrics, FontStack, GlyphMetrics,
    LineMetrics, LoadedFont, MAX_OUTLINE_PX, MAX_RASTER_PX, OutlineCmd, RasterizedGlyph, Resolved,
    ScriptOffsets, Synthesis, line_metrics_of,
};
pub use hyphenate::Hyphenator;
pub use instance::style_id;
pub use justify::Alignment;
pub use justify_kashida::joined_across;
pub use language::LanguageForms;
pub use line_break::{break_opportunities, grapheme_boundaries};
pub use math_font::{GlyphExtents, KernCorner, MathConstants, Stretch, StretchPart};
pub use named_face::{FontRights, serves_its_name};
pub use script::{
    Script, complex_script_tag, has_script, is_complex_script, is_paired_sign, script_of,
    segment_by_script, segment_by_script_class, segment_by_script_class_in,
};
pub use shape::{
    ShapeContext, ShapedGlyph, ShapedRun, ShapingDirection, continues_cluster, shape_text,
    shape_text_in_context,
};
pub use stand_in::{FontFacts, FontTable, stand_in};
pub use substitution::{
    SUBSTITUTIONS, ScriptClass, Substitution, family_key, known_spelling, published_family,
    published_line_metrics, same_family, script_scale, substitution_for,
};
pub use symbol_fonts::{SymbolFont, WINGDINGS_BULLETS, map_symbol_text};
