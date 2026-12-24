//! Issue #858 — characters and words become glyphs; brackets, roots and
//! braces grow (MathML Core §5.3: a larger glyph, else one put together from
//! parts, else — in a face with neither — the glyph scaled).

use super::atoms::drawn;
use super::setter::Piece;
use super::{MathBase, MathGlyph, MathGlyphRun};
use engine::math::MathAlphabet;
use engine::math_letters::{is_symbol_letter, styled_letter};
use std::cell::Cell;
use text_pipeline::{
    FontId, FontStack, LoadedFont, MathConstants, Script, ShapingDirection, Stretch, analyze_bidi,
    first_strong_direction, segment_by_script_class, shape_text,
};

/// The most pieces one grown glyph is put together from.
const MAX_PARTS: usize = 512;

/// The most pieces of all the grown glyphs and slanted lines of one formula.
/// Past it a bracket is the largest glyph the face has: a file must not make
/// thousands of glyphs out of every few bytes.
const MAX_FORMULA_PARTS: usize = 16 * 1024;

/// The visible stand-in for a character no face draws.
const STAND_IN: char = '□';

/// How a run's letters look.
#[derive(Debug, Clone, Copy)]
pub(super) struct Look {
    pub px: f32,
    pub color: [u8; 4],
    pub alphabet: MathAlphabet,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Clone, Copy)]
struct Face<'a> {
    id: &'a FontId,
    font: &'a LoadedFont,
}

/// A glyph of a face, at a size.
#[derive(Clone, Copy)]
struct Chosen<'a> {
    face: Face<'a>,
    glyph: u16,
    faux_bold: bool,
    faux_italic: bool,
    ch: char,
}

pub(super) struct Faces<'a> {
    fonts: &'a FontStack,
    /// The face the formula is set in: one made for formulas, else the
    /// face of Latin text.
    math: Option<Face<'a>>,
    pub constants: MathConstants,
    family: Option<&'a str>,
    family_cs: Option<&'a str>,
    /// What is left of [`MAX_FORMULA_PARTS`].
    parts_left: Cell<usize>,
}

impl<'a> Faces<'a> {
    pub(super) fn new(fonts: &'a FontStack, base: &MathBase<'a>) -> Self {
        let math = fonts
            .math_face()
            .or_else(|| {
                let r = fonts.resolve_detailed(Script::Latin, base.family, false, false)?;
                Some((r.id, r.face))
            })
            .map(|(id, font)| Face { id, font });
        Self {
            fonts,
            math,
            constants: math.map_or_else(MathConstants::default, |f| f.font.math_constants()),
            family: base.family,
            family_cs: base.family_cs,
            parts_left: Cell::new(MAX_FORMULA_PARTS),
        }
    }

    /// Take `parts` out of the formula's budget; `false` when it is spent.
    pub(super) fn spend(&self, parts: usize) -> bool {
        let left = self.parts_left.get().checked_sub(parts);
        self.parts_left.set(left.unwrap_or(0));
        left.is_some()
    }

    fn covering(&self, c: char) -> Option<Face<'a>> {
        let (id, font) = self.fonts.resolve_covering(c)?;
        Some(Face { id, font })
    }

    /// The glyph for a typed character.
    fn choose(&self, c: char, look: &Look) -> Option<Chosen<'a>> {
        let c = drawn(c);
        let styled = styled_letter(look.alphabet, look.bold, look.italic, c);
        let pick = |face: Face<'a>, ch: char, styled: bool| {
            let glyph = face.font.glyph_id(ch)?;
            let slanted = look.italic && is_symbol_letter(c);
            Some(Chosen {
                face,
                glyph,
                faux_bold: !styled && look.bold && !face.font.is_bold(),
                faux_italic: !styled && slanted && !face.font.is_italic(),
                ch,
            })
        };
        let own = styled != c;
        self.math
            .and_then(|m| pick(m, styled, own).or_else(|| pick(m, c, false)))
            .or_else(|| pick(self.covering(styled)?, styled, own))
            .or_else(|| pick(self.covering(c)?, c, false))
            .or_else(|| pick(self.covering(STAND_IN)?, STAND_IN, true))
    }

    /// A box of one glyph.
    fn boxed(&self, g: &Chosen<'a>, px: f32, color: [u8; 4]) -> Piece {
        let e = g.face.font.glyph_extents(g.glyph);
        let mut piece = Piece {
            width: e.advance * px,
            ascent: e.ascent * px,
            descent: e.descent * px,
            italic: g.face.font.italics_correction(g.glyph) * px,
            glyph: Some((g.glyph, px)),
            own_face: self.math.is_some_and(|m| std::ptr::eq(m.id, g.face.id)),
            ..Piece::default()
        };
        piece.runs.push(MathGlyphRun {
            font: g.face.id.clone(),
            px_size: px,
            color,
            faux_bold: g.faux_bold,
            faux_italic: g.faux_italic,
            glyphs: vec![MathGlyph {
                id: g.glyph,
                x: 0.0,
                y: 0.0,
                ch: Some(g.ch),
            }],
        });
        piece
    }

    pub(super) fn char(&self, c: char, look: &Look) -> Piece {
        match self.choose(c, look) {
            Some(g) => self.boxed(&g, look.px, look.color),
            None => Piece {
                width: look.px / 2.0,
                ..Piece::default()
            },
        }
    }

    /// The width of an ordinary space.
    pub(super) fn space(&self, px: f32) -> f32 {
        let space = self.math.and_then(|m| {
            let e = m.font.glyph_extents(m.font.glyph_id(' ')?);
            Some(e.advance)
        });
        px * space.filter(|w| *w > 0.0).unwrap_or(0.25)
    }

    /// Words: shaped like the text of a paragraph, in its reading order.
    /// `family` / `family_cs`: the run's own; `in_math`: a name of the
    /// formula (`sin`), in the formula's face where it can draw it.
    pub(super) fn words(
        &self,
        text: &str,
        look: &Look,
        family: Option<&str>,
        family_cs: Option<&str>,
        in_math: bool,
    ) -> Piece {
        let base = first_strong_direction(text).unwrap_or(ShapingDirection::Ltr);
        let mut out = Piece::default();
        for run in analyze_bidi(text, base).visual_runs {
            let run_text = &text[run.range.clone()];
            let mut segments = segment_by_script_class(run_text);
            if run.direction == ShapingDirection::Rtl {
                segments.reverse();
            }
            for (range, script, complex) in segments {
                let segment = &run_text[range];
                /* A joined script is never slanted: `m:sty` speaks of the
                mathematical letters. */
                let italic = look.italic && !complex;
                let own = self
                    .math
                    .filter(|m| in_math && segment.chars().all(|c| m.font.covers(c)));
                let (face, faux_bold, faux_italic) = match own {
                    Some(m) => (m, look.bold, italic),
                    None => {
                        let family = match complex {
                            true => family_cs.or(self.family_cs),
                            false => family.or(self.family),
                        };
                        let Some(r) = self
                            .fonts
                            .resolve_detailed(script, family, look.bold, italic)
                        else {
                            continue;
                        };
                        let face = Face {
                            id: r.id,
                            font: r.face,
                        };
                        (face, r.synthesis.faux_bold, r.synthesis.faux_italic)
                    }
                };
                /* A letter its script's face lacks comes from one that has it. */
                let face = segment
                    .chars()
                    .find(|&c| !c.is_whitespace() && !face.font.covers(c))
                    .and_then(|c| self.covering(c))
                    .unwrap_or(face);
                let shaped = shape_text(face.font, segment, run.direction, look.px);
                let mut glyphs = Vec::with_capacity(shaped.glyphs.len());
                let mut pen = out.width;
                for g in &shaped.glyphs {
                    let id = g.glyph_id as u16;
                    let e = face.font.glyph_extents(id);
                    let y = -g.y_offset;
                    out.ascent = out.ascent.max(e.ascent * look.px - y);
                    out.descent = out.descent.max(e.descent * look.px + y);
                    glyphs.push(MathGlyph {
                        id,
                        x: pen + g.x_offset,
                        y,
                        ch: segment
                            .get(g.cluster as usize..)
                            .and_then(|s| s.chars().next()),
                    });
                    pen += g.x_advance;
                }
                out.width = pen;
                out.runs.push(MathGlyphRun {
                    font: face.id.clone(),
                    px_size: look.px,
                    color: look.color,
                    faux_bold,
                    faux_italic,
                    glyphs,
                });
            }
        }
        out
    }

    /// `c` at least `target` pixels tall (`vertical`) or wide. The box keeps
    /// the glyph's own place on its baseline.
    pub(super) fn grown(&self, c: char, look: &Look, target: f32, vertical: bool) -> Piece {
        let Some(g) = self.choose(c, look) else {
            return Piece::default();
        };
        let (px, color) = (look.px, look.color);
        let size = |p: &Piece| match vertical {
            true => p.ascent + p.descent,
            false => p.width.max(p.ink_width),
        };
        let plain = self.boxed(&g, px, color);
        if size(&plain) >= target {
            return plain;
        }
        let stretch = g.face.font.stretch(g.glyph, vertical);
        let larger = |glyph: u16| self.boxed(&Chosen { glyph, ..g }, px, color);
        if let Some(&(glyph, _)) = stretch.variants.iter().find(|v| v.1 * px >= target) {
            return larger(glyph);
        }
        if let Some(built) = self.assembled(&g, &stretch, px, color, target, vertical) {
            return built;
        }
        if let Some(&(glyph, _)) = stretch.variants.last() {
            return larger(glyph);
        }
        let factor = (target / size(&plain).max(px / 100.0)).clamp(1.0, 64.0);
        self.boxed(&g, px * factor, color)
    }

    /// The largest form of `c` no wider than `width` (an accent never sticks
    /// out over its base).
    pub(super) fn accent(&self, c: char, look: &Look, width: f32) -> Option<(Piece, f32)> {
        let face = self
            .math
            .filter(|m| m.font.covers(c))
            .or_else(|| self.covering(c))?;
        let mut g = Chosen {
            face,
            glyph: face.font.glyph_id(c)?,
            faux_bold: false,
            faux_italic: false,
            ch: c,
        };
        let stretch = face.font.stretch(g.glyph, false);
        if let Some(&(glyph, _)) = stretch
            .variants
            .iter()
            .take_while(|v| v.1 * look.px <= width)
            .last()
        {
            g.glyph = glyph;
        }
        let e = face.font.glyph_extents(g.glyph);
        /* A combining mark is drawn left of its origin: its axis is where the
        font says, else the middle of its ink. */
        let axis = face
            .font
            .top_accent_attachment(g.glyph)
            .unwrap_or((e.left + e.right) / 2.0);
        Some((self.boxed(&g, look.px, look.color), axis * look.px))
    }

    /// Where an accent's axis stands over a single glyph.
    pub(super) fn accent_axis(&self, base: &Piece) -> f32 {
        let own = base
            .glyph
            .filter(|_| base.own_face)
            .and_then(|(glyph, px)| Some(self.math?.font.top_accent_attachment(glyph)? * px));
        own.unwrap_or((base.width + base.italic) / 2.0)
    }

    pub(super) fn kern(&self, base: &Piece, corner: text_pipeline::KernCorner, height: f32) -> f32 {
        match (base.glyph.filter(|_| base.own_face), self.math) {
            (Some((glyph, px)), Some(m)) if px > 0.0 => {
                m.font.math_kern(glyph, corner, height / px) * px
            }
            _ => 0.0,
        }
    }

    /// MathML Core §5.3.2: the fewest repeats of the extenders that reach
    /// `target`, overlapped as much as the target allows.
    fn assembled(
        &self,
        g: &Chosen<'a>,
        stretch: &Stretch,
        px: f32,
        color: [u8; 4],
        target: f32,
        vertical: bool,
    ) -> Option<Piece> {
        let parts = &stretch.parts;
        let extenders = parts.iter().filter(|p| p.extender).count();
        if parts.is_empty() || extenders == 0 {
            return None;
        }
        let goal = target / px;
        let sum = |extender: bool| -> f32 {
            parts
                .iter()
                .filter(|p| p.extender == extender)
                .map(|p| p.advance)
                .sum()
        };
        let (fixed, grown) = (sum(false), sum(true));
        let once = (parts.len() - extenders) as f32;
        let overlap = stretch.min_overlap;
        let per_repeat = (grown - overlap * extenders as f32).max(0.01);
        let repeats = ((goal - fixed + overlap * (once - 1.0)) / per_repeat)
            .ceil()
            .clamp(1.0, (MAX_PARTS / extenders).max(1) as f32) as usize;
        if !self.spend(parts.len() - extenders + extenders * repeats) {
            return None;
        }
        let row: Vec<_> = parts
            .iter()
            .flat_map(|p| std::iter::repeat_n(p, if p.extender { repeats } else { 1 }))
            .collect();
        let total: f32 = row.iter().map(|p| p.advance).sum();
        let joints = row.len().saturating_sub(1) as f32;
        let room = row
            .windows(2)
            .map(|w| w[0].end_connector.min(w[1].start_connector))
            .fold(f32::INFINITY, f32::min);
        let overlap = if joints > 0.0 {
            ((total - goal) / joints).clamp(overlap.min(room), room)
        } else {
            0.0
        };
        let mut out = Piece::default();
        let mut glyphs = Vec::with_capacity(row.len());
        let mut at = 0.0_f32;
        for (i, part) in row.iter().enumerate() {
            let e = g.face.font.glyph_extents(part.glyph);
            let ch = (i == 0).then_some(g.ch);
            if vertical {
                /* From the bottom up. */
                let y = -(at + e.descent) * px;
                glyphs.push(MathGlyph {
                    id: part.glyph,
                    x: 0.0,
                    y,
                    ch,
                });
                out.width = out.width.max(e.advance * px);
            } else {
                glyphs.push(MathGlyph {
                    id: part.glyph,
                    x: (at - e.left.min(0.0)) * px,
                    y: 0.0,
                    ch,
                });
                out.ascent = out.ascent.max(e.ascent * px);
                out.descent = out.descent.max(e.descent * px);
            }
            at += part.advance - overlap;
        }
        let length = (at + overlap) * px;
        if vertical {
            out.ascent = length;
        } else {
            out.width = length;
        }
        out.runs.push(MathGlyphRun {
            font: g.face.id.clone(),
            px_size: px,
            color,
            faux_bold: false,
            faux_italic: false,
            glyphs,
        });
        Some(out)
    }
}
