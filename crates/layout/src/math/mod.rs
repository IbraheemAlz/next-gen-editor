//! Issue #858 — setting a formula: [`engine::math::MathFormula`] becomes a
//! [`MathBox`], glyphs and rules around a baseline, which stands in a line
//! like one tall letter ([`crate::boxes::VisualRun::math`]).
//!
//! The rules are the published ones: Knuth, *The TeXbook*, chapters 17–18 and
//! Appendix G (styles, spacing, the placement of scripts, fractions and
//! radicals), with the distances of the font's OpenType `MATH` table
//! (<https://learn.microsoft.com/en-us/typography/opentype/spec/math>) and the
//! stretching of MathML Core (<https://w3c.github.io/mathml-core/>, §5.3). As
//! Word does, a fraction in a line of text is set in script size, and an
//! operator's limits stand beside it there whatever the file says.
//!
//! - `atoms`: what a character is (a relation, an opening bracket, …) and the
//!   space between two of them;
//! - `glyphs`: characters and words become glyphs, brackets grow;
//! - `setter`: the objects;
//! - `places`: where a caret stands in it, and what a click means (#898).
//!
//! A formula nests at most `engine::math::MAX_MATH_DEPTH` objects, so the
//! setter may recurse; every glyph, rule and repeated part is bounded by the
//! formula's own bounds.

mod atoms;
#[cfg(test)]
mod break_tests;
mod glyphs;
#[cfg(test)]
mod line_tests;
mod places;
#[cfg(test)]
mod places_tests;
mod setter;
#[cfg(test)]
mod tests;

pub use places::{MathPlace, MathRow, MathStroke};

use engine::math::{MathFormula, MathJustify};
use text_pipeline::{FontId, FontStack};

/// A formula ready to paint. `x` grows to the right from the box's left edge,
/// `y` DOWN from the baseline, both in layout pixels.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MathBox {
    pub width: f32,
    /// Above the baseline, the white space over the ink included.
    pub ascent: f32,
    /// Below it.
    pub descent: f32,
    /// The part of `width` a display formula leaves empty: it takes the whole
    /// line it stands on.
    pub slack: f32,
    /// How much of the empty part of its line a display formula has in front
    /// of it (0 to 1). `None`: a formula in the text.
    pub lead: Option<f32>,
    pub runs: Vec<MathGlyphRun>,
    pub rules: Vec<MathRule>,
    /// Where a caret can stand (#898).
    pub rows: Vec<MathRow>,
    /// What it reads as ([`MathFormula::linear_text`]).
    pub text: String,
}

/// Glyphs of one face, size and colour.
#[derive(Debug, Clone, PartialEq)]
pub struct MathGlyphRun {
    pub font: FontId,
    pub px_size: f32,
    pub color: [u8; 4],
    pub faux_bold: bool,
    pub faux_italic: bool,
    pub glyphs: Vec<MathGlyph>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MathGlyph {
    pub id: u16,
    pub x: f32,
    pub y: f32,
    /// The character it stands for, when it stands for one.
    pub ch: Option<char>,
}

/// A filled rectangle: `x`, `y` its top-left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MathRule {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub color: [u8; 4],
}

/// What a formula takes from the paragraph it stands in.
#[derive(Debug, Clone, Copy)]
pub struct MathBase<'a> {
    pub px_size: f32,
    pub color: [u8; 4],
    /// The families of the paragraph's text, for words inside the formula.
    pub family: Option<&'a str>,
    pub family_cs: Option<&'a str>,
    /// Layout pixels per point.
    pub scale: f32,
    /// The width of the text column: what an equation array that fills its
    /// line is set in.
    pub width: f32,
}

impl MathBox {
    /// The bytes it holds beyond its own struct (the paragraph cache weighs
    /// its entries).
    pub fn heap_bytes(&self) -> usize {
        self.runs.capacity() * std::mem::size_of::<MathGlyphRun>()
            + self
                .runs
                .iter()
                .map(|r| r.font.capacity() + r.glyphs.capacity() * std::mem::size_of::<MathGlyph>())
                .sum::<usize>()
            + self.rules.capacity() * std::mem::size_of::<MathRule>()
            + self.rows.capacity() * std::mem::size_of::<MathRow>()
            + self.rows.iter().map(MathRow::heap_bytes).sum::<usize>()
            + self.text.capacity()
    }

    /// A display formula as it stands on a line with `width` of room: it
    /// takes the whole line ([`crate::line_fill`], which alone knows how much
    /// a float or an indent leaves).
    pub(crate) fn in_line(&self, width: f32) -> MathBox {
        let mut set = self.clone();
        let empty = width - self.width;
        if !(empty > 0.0 && empty.is_finite()) {
            return set;
        }
        let x = empty * self.lead.unwrap_or(0.0);
        for glyph in set.runs.iter_mut().flat_map(|r| &mut r.glyphs) {
            glyph.x += x;
        }
        for rule in &mut set.rules {
            rule.x += x;
        }
        for row in &mut set.rows {
            row.shift(x, 0.0);
        }
        set.width = width;
        set.slack = empty;
        set
    }
}

/// Set `formula`, as wide as its content. It always answers a box: what no
/// face can draw is a visible stand-in.
pub fn layout_formula(formula: &MathFormula, fonts: &FontStack, base: &MathBase<'_>) -> MathBox {
    let mut set = setter::Setter::new(formula, fonts, base);
    let display = formula.is_display();
    let mut lines: Vec<setter::Line> = formula.lines().map(|line| set.line(line)).collect();
    /* The lines of one formula align where they say so. */
    let mark = lines
        .iter()
        .filter_map(|l| l.align_at)
        .fold(None, |m: Option<f32>, x| Some(m.map_or(x, |m| m.max(x))));
    if let Some(mark) = mark {
        for line in &mut lines {
            line.indent = line.align_at.map_or(0.0, |x| mark - x);
        }
    }
    let natural = lines
        .iter()
        .map(|l| l.indent + l.piece.width)
        .fold(0.0, f32::max);
    let lead = match formula.justify() {
        MathJustify::Left => 0.0,
        MathJustify::Center | MathJustify::CenterGroup => 0.5,
        MathJustify::Right => 1.0,
    };
    /* Lines that keep their places to each other move as one. */
    let as_one = !display
        || match formula.justify() {
            MathJustify::Center => mark.is_some(),
            justify => justify == MathJustify::CenterGroup,
        };
    let (gap, leading) = (setter::LINE_GAP * base.px_size, set.leading());
    let mut out = setter::Piece::default();
    let mut previous: Option<(f32, f32)> = None;
    for line in lines {
        let own = line.indent + line.piece.width;
        let x = if as_one { 0.0 } else { (natural - own) * lead };
        let y = previous.map_or(0.0, |(y, descent)| y + descent + gap + line.piece.ascent);
        previous = Some((y, line.piece.descent));
        out.place(line.piece, x + line.indent, y);
    }
    let mut set = out.into_box(natural);
    set.ascent += leading;
    set.lead = display.then_some(lead);
    set.text = formula.linear_text();
    set
}
