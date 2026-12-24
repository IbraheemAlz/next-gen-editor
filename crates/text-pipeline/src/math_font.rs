//! Issue #858 — what a font says about setting formulas: the OpenType `MATH`
//! table (<https://learn.microsoft.com/en-us/typography/opentype/spec/math>).
//! Every length is in em. A face without the table answers from its ordinary
//! metrics, with the fallbacks of MathML Core
//! (<https://w3c.github.io/mathml-core/#layout-constants-mathconstants>), so a
//! formula can be set in any face.

use crate::fonts::LoadedFont;
use rustybuzz::ttf_parser::{self, GlyphId};

/// The table's constants. A pair holds the value for text style, then the
/// one for display style.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MathConstants {
    pub script_scale: f32,
    pub script_script_scale: f32,
    /// Content lower than this keeps brackets of the ordinary size.
    pub delimited_min_height: f32,
    pub display_operator_min_height: f32,
    /// White space above a formula that is taller than the text.
    pub leading: f32,
    pub axis_height: f32,
    pub accent_base_height: f32,
    pub sub_shift_down: f32,
    pub sub_top_max: f32,
    pub sub_drop_min: f32,
    pub sup_shift_up: f32,
    pub sup_shift_up_cramped: f32,
    pub sup_bottom_min: f32,
    pub sup_drop_max: f32,
    pub sub_sup_gap_min: f32,
    pub sup_bottom_max_with_sub: f32,
    pub space_after_script: f32,
    pub upper_limit_gap_min: f32,
    pub upper_limit_rise_min: f32,
    pub lower_limit_gap_min: f32,
    pub lower_limit_drop_min: f32,
    pub stack_top_shift: [f32; 2],
    pub stack_bottom_shift: [f32; 2],
    pub stack_gap_min: [f32; 2],
    pub num_shift: [f32; 2],
    pub num_gap_min: [f32; 2],
    pub den_shift: [f32; 2],
    pub den_gap_min: [f32; 2],
    pub fraction_rule: f32,
    pub skewed_horizontal_gap: f32,
    pub skewed_vertical_gap: f32,
    pub bar_gap: f32,
    pub bar_rule: f32,
    pub bar_extra: f32,
    pub radical_gap: [f32; 2],
    pub radical_rule: f32,
    pub radical_extra_ascender: f32,
    pub radical_kern_before_degree: f32,
    pub radical_kern_after_degree: f32,
    /// A fraction of the radical's height.
    pub radical_degree_raise: f32,
}

/// A glyph's advance and the box of its ink, in em; `descent` grows down.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GlyphExtents {
    pub advance: f32,
    pub left: f32,
    pub right: f32,
    pub ascent: f32,
    pub descent: f32,
}

/// One piece of a glyph assembled from parts (a very tall bracket).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StretchPart {
    pub glyph: u16,
    /// How far the neighbours may overlap it, before and behind.
    pub start_connector: f32,
    pub end_connector: f32,
    pub advance: f32,
    /// It may be left out or repeated.
    pub extender: bool,
}

/// How a glyph grows in one direction: larger glyphs, smallest first, then
/// the parts to build any size from (bottom to top, or left to right).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stretch {
    pub variants: Vec<(u16, f32)>,
    pub parts: Vec<StretchPart>,
    pub min_overlap: f32,
}

/// A corner of a glyph a script stands in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernCorner {
    TopRight,
    BottomRight,
    TopLeft,
    BottomLeft,
}

impl LoadedFont {
    fn math(&self) -> Option<ttf_parser::math::Table<'static>> {
        self.face_rustybuzz().tables().math
    }

    fn em(&self, units: impl Into<f32>) -> f32 {
        units.into() / f32::from(self.units_per_em()).max(1.0)
    }

    /// Is this a font made for formulas?
    pub fn has_math_table(&self) -> bool {
        self.math().is_some_and(|m| m.constants.is_some())
    }

    pub fn math_constants(&self) -> MathConstants {
        match self.math().and_then(|m| m.constants) {
            Some(c) => self.table_constants(c),
            None => self.derived_constants(),
        }
    }

    fn table_constants(&self, c: ttf_parser::math::Constants<'_>) -> MathConstants {
        let v = |value: ttf_parser::math::MathValue<'_>| self.em(value.value);
        /* A font may leave a scale at 0. */
        let percent = |p: i16, other: f32| match p {
            1..=100 => f32::from(p) / 100.0,
            _ => other,
        };
        let num = [
            v(c.fraction_numerator_shift_up()),
            v(c.fraction_numerator_display_style_shift_up()),
        ];
        let den = [
            v(c.fraction_denominator_shift_down()),
            v(c.fraction_denominator_display_style_shift_down()),
        ];
        MathConstants {
            script_scale: percent(c.script_percent_scale_down(), 0.71),
            script_script_scale: percent(c.script_script_percent_scale_down(), 0.5041),
            delimited_min_height: self.em(c.delimited_sub_formula_min_height()),
            display_operator_min_height: self.em(c.display_operator_min_height()),
            leading: v(c.math_leading()),
            axis_height: v(c.axis_height()),
            accent_base_height: v(c.accent_base_height()),
            sub_shift_down: v(c.subscript_shift_down()),
            sub_top_max: v(c.subscript_top_max()),
            sub_drop_min: v(c.subscript_baseline_drop_min()),
            sup_shift_up: v(c.superscript_shift_up()),
            sup_shift_up_cramped: v(c.superscript_shift_up_cramped()),
            sup_bottom_min: v(c.superscript_bottom_min()),
            sup_drop_max: v(c.superscript_baseline_drop_max()),
            sub_sup_gap_min: v(c.sub_superscript_gap_min()),
            sup_bottom_max_with_sub: v(c.superscript_bottom_max_with_subscript()),
            space_after_script: v(c.space_after_script()),
            upper_limit_gap_min: v(c.upper_limit_gap_min()),
            upper_limit_rise_min: v(c.upper_limit_baseline_rise_min()),
            lower_limit_gap_min: v(c.lower_limit_gap_min()),
            lower_limit_drop_min: v(c.lower_limit_baseline_drop_min()),
            stack_top_shift: [
                v(c.stack_top_shift_up()),
                v(c.stack_top_display_style_shift_up()),
            ],
            stack_bottom_shift: [
                v(c.stack_bottom_shift_down()),
                v(c.stack_bottom_display_style_shift_down()),
            ],
            stack_gap_min: [v(c.stack_gap_min()), v(c.stack_display_style_gap_min())],
            num_shift: num,
            num_gap_min: [
                v(c.fraction_numerator_gap_min()),
                v(c.fraction_num_display_style_gap_min()),
            ],
            den_shift: den,
            den_gap_min: [
                v(c.fraction_denominator_gap_min()),
                v(c.fraction_denom_display_style_gap_min()),
            ],
            fraction_rule: v(c.fraction_rule_thickness()),
            skewed_horizontal_gap: v(c.skewed_fraction_horizontal_gap()),
            skewed_vertical_gap: v(c.skewed_fraction_vertical_gap()),
            bar_gap: v(c.overbar_vertical_gap()),
            bar_rule: v(c.overbar_rule_thickness()),
            bar_extra: v(c.overbar_extra_ascender()),
            radical_gap: [
                v(c.radical_vertical_gap()),
                v(c.radical_display_style_vertical_gap()),
            ],
            radical_rule: v(c.radical_rule_thickness()),
            radical_extra_ascender: v(c.radical_extra_ascender()),
            radical_kern_before_degree: v(c.radical_kern_before_degree()),
            radical_kern_after_degree: v(c.radical_kern_after_degree()),
            radical_degree_raise: f32::from(c.radical_degree_bottom_raise_percent()) / 100.0,
        }
    }

    /// The constants of a text face: from its x-height and its underline,
    /// the rest from TeX's own font for formulas (Knuth, The TeXbook,
    /// Appendix G: the parameters of `cmsy10`).
    fn derived_constants(&self) -> MathConstants {
        let face = self.face_rustybuzz();
        let x = match self.metrics(1.0).x_height {
            x if x > 0.2 && x < 1.0 => x,
            _ => 0.45,
        };
        let rule = match face.underline_metrics().map(|u| self.em(u.thickness)) {
            Some(t) if t > 0.01 && t < 0.12 => t,
            _ => 0.05,
        };
        MathConstants {
            script_scale: 0.71,
            script_script_scale: 0.5041,
            delimited_min_height: 1.3,
            display_operator_min_height: 1.3,
            leading: 0.1,
            axis_height: x / 2.0,
            accent_base_height: x,
            sub_shift_down: 0.2,
            sub_top_max: 0.8 * x,
            sub_drop_min: 0.05,
            sup_shift_up: 0.38,
            sup_shift_up_cramped: 0.29,
            sup_bottom_min: x / 4.0,
            sup_drop_max: 0.38,
            sub_sup_gap_min: 4.0 * rule,
            sup_bottom_max_with_sub: 0.8 * x,
            space_after_script: 0.05,
            upper_limit_gap_min: 0.11,
            upper_limit_rise_min: 0.2,
            lower_limit_gap_min: 0.17,
            lower_limit_drop_min: 0.6,
            stack_top_shift: [0.44, 0.68],
            stack_bottom_shift: [0.35, 0.69],
            stack_gap_min: [3.0 * rule, 7.0 * rule],
            num_shift: [0.39, 0.68],
            num_gap_min: [rule, 3.0 * rule],
            den_shift: [0.35, 0.69],
            den_gap_min: [rule, 3.0 * rule],
            fraction_rule: rule,
            skewed_horizontal_gap: 0.3,
            skewed_vertical_gap: 0.1,
            bar_gap: 3.0 * rule,
            bar_rule: rule,
            bar_extra: rule,
            radical_gap: [1.25 * rule, rule + x / 4.0],
            radical_rule: rule,
            radical_extra_ascender: rule,
            radical_kern_before_degree: 5.0 / 18.0,
            radical_kern_after_degree: -10.0 / 18.0,
            radical_degree_raise: 0.6,
        }
    }

    pub fn glyph_extents(&self, glyph: u16) -> GlyphExtents {
        let face = self.face_rustybuzz();
        let glyph = GlyphId(glyph);
        let advance = self.em(face.glyph_hor_advance(glyph).unwrap_or(0));
        match face.glyph_bounding_box(glyph) {
            Some(b) => GlyphExtents {
                advance,
                left: self.em(b.x_min),
                right: self.em(b.x_max),
                ascent: self.em(b.y_max),
                descent: -self.em(b.y_min),
            },
            None => GlyphExtents {
                advance,
                ..GlyphExtents::default()
            },
        }
    }

    /// How far the glyph's top leans past its advance.
    pub fn italics_correction(&self, glyph: u16) -> f32 {
        self.math()
            .and_then(|m| m.glyph_info?.italic_corrections?.get(GlyphId(glyph)))
            .map_or(0.0, |v| self.em(v.value))
    }

    /// Where an accent's own axis stands over the glyph (over the accent
    /// itself, for a combining mark).
    pub fn top_accent_attachment(&self, glyph: u16) -> Option<f32> {
        let v = self
            .math()?
            .glyph_info?
            .top_accent_attachments?
            .get(GlyphId(glyph))?;
        Some(self.em(v.value))
    }

    /// The distance a script at `height` (em, from the baseline) moves
    /// towards the glyph's `corner`: usually negative.
    pub fn math_kern(&self, glyph: u16, corner: KernCorner, height: f32) -> f32 {
        let kern = self
            .math()
            .and_then(|m| m.glyph_info?.kern_infos?.get(GlyphId(glyph)))
            .and_then(|k| match corner {
                KernCorner::TopRight => k.top_right,
                KernCorner::BottomRight => k.bottom_right,
                KernCorner::TopLeft => k.top_left,
                KernCorner::BottomLeft => k.bottom_left,
            });
        let Some(kern) = kern else {
            return 0.0;
        };
        let step = (0..kern.count())
            .take_while(|&i| kern.height(i).is_some_and(|h| height > self.em(h.value)))
            .count() as u16;
        kern.kern(step).map_or(0.0, |v| self.em(v.value))
    }

    /// How the glyph grows, up (`vertical`) or along the line.
    pub fn stretch(&self, glyph: u16, vertical: bool) -> Stretch {
        let Some(variants) = self.math().and_then(|m| m.variants) else {
            return Stretch::default();
        };
        let constructions = match vertical {
            true => variants.vertical_constructions,
            false => variants.horizontal_constructions,
        };
        let Some(c) = constructions.get(GlyphId(glyph)) else {
            return Stretch::default();
        };
        Stretch {
            variants: c
                .variants
                .into_iter()
                .map(|v| (v.variant_glyph.0, self.em(v.advance_measurement)))
                .collect(),
            parts: c
                .assembly
                .map(|a| {
                    a.parts
                        .into_iter()
                        .map(|p| StretchPart {
                            glyph: p.glyph_id.0,
                            start_connector: self.em(p.start_connector_length),
                            end_connector: self.em(p.end_connector_length),
                            advance: self.em(p.full_advance),
                            extender: p.part_flags.extender(),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            min_overlap: self.em(variants.min_connector_overlap),
        }
    }
}
