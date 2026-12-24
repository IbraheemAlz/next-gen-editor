//! Issue #1027 — the size and the colour a formula is written in.
//!
//! In a file a formula has no formatting of its own: each of its runs says a
//! size and a colour, and each object does for its own marks (a fraction's
//! bar). In the model the span over the formula's character says what holds
//! for ALL of it, as it does for a word: a reader makes it of what the parts
//! agree on ([`MathFormula::common_look`]), every formatting command sets it
//! without knowing about formulas, and a save writes it into the parts. The
//! parts' own say counts only while the span has none
//! ([`MathFormula::in_look`]): a formula with a red letter in it.

use crate::math::{MathFormat, MathFormula, MathKind};
use crate::tracked_format::Look;
use crate::{InlineKind, Paragraph, SpanStyle, clamp_font_size_pt};
use std::borrow::Cow;
use std::sync::Arc;

impl SpanStyle {
    /// The formatting a formula in this text takes from it, and nothing else:
    /// its letters are in the face made for formulas, whatever the text is in.
    pub fn of_formula(&self) -> SpanStyle {
        SpanStyle {
            font_size: self.font_size,
            font_size_cs: self.font_size_cs,
            color: self.color,
            color_theme: self.color_theme.clone(),
            ..SpanStyle::default()
        }
    }

    /// The size this formatting names, in the half-points of `<w:sz>`.
    pub fn half_points(&self) -> Option<u16> {
        self.font_size
            .map(|pt| (clamp_font_size_pt(pt) * 2.0).round() as u16)
    }
}

impl MathFormat {
    /// The colour the part is painted in; `None` where it says nothing or
    /// "automatic".
    pub fn named_color(&self) -> Option<[u8; 4]> {
        crate::text_ground::painted(self.color)
    }
}

impl MathFormula {
    /// The formats of the parts a reader sees: runs and objects.
    fn looks(&self) -> impl Iterator<Item = &MathFormat> {
        self.nodes()
            .iter()
            .filter(|node| match &node.kind {
                MathKind::Line | MathKind::Arg(_) | MathKind::MatrixRow => false,
                MathKind::Run(run) => !run.text.is_empty(),
                _ => true,
            })
            .map(|node| &node.format)
    }

    /// The size and the colour ALL of the formula says; `None` each where the
    /// parts differ or one says nothing.
    pub fn common_look(&self) -> MathFormat {
        let mut looks = self.looks();
        let mut common = looks.next().copied().unwrap_or_default();
        for look in looks {
            if look.half_points != common.half_points {
                common.half_points = None;
            }
            if look.color != common.color {
                common.color = None;
            }
        }
        MathFormat {
            size_step: 0,
            ..common
        }
    }

    pub fn names_a_size(&self) -> bool {
        self.looks().any(|look| look.half_points.is_some())
    }

    pub fn names_a_color(&self) -> bool {
        self.looks().any(|look| look.color.is_some())
    }

    /// The formula under a span that says `over`: what the span says holds for
    /// every part.
    pub fn in_look(&self, over: &SpanStyle) -> Cow<'_, MathFormula> {
        self.without_look(over.font_size.is_some(), over.says_color())
    }

    fn without_look(&self, size: bool, color: bool) -> Cow<'_, MathFormula> {
        if !(size && self.names_a_size() || color && self.names_a_color()) {
            return Cow::Borrowed(self);
        }
        let mut plain = self.clone();
        for format in plain.formats_mut() {
            if size {
                format.half_points = None;
            }
            if color {
                format.color = None;
            }
        }
        Cow::Owned(plain)
    }
}

impl Paragraph {
    /// Is the character at byte `at` a formula?
    pub fn is_formula(&self, at: u32) -> bool {
        let object = self.inline_objects.binary_search_by_key(&at, |o| o.at);
        object.is_ok_and(|i| matches!(self.inline_objects[i].kind, InlineKind::Math { .. }))
    }

    /// The character whose formatting text put at byte `off` goes on: the one
    /// in front of it, at the start of the paragraph the one behind it. A
    /// formula is passed over: it is a word of its text, which goes on behind
    /// it as in front of it. `None` when there are only formulas, or nothing:
    /// the paragraph mark says how text looks here.
    pub(crate) fn typing_donor(&self, off: u32) -> Option<u32> {
        let (before, behind) = self.text.split_at(off as usize);
        let before = before.char_indices().rev().map(|(i, _)| i as u32);
        let behind = behind.char_indices().map(|(i, _)| off + i as u32);
        before.chain(behind).find(|&at| !self.is_formula(at))
    }

    /// Does the character at byte `at` touch byte `off`?
    pub(crate) fn is_beside(&self, at: u32, off: u32) -> bool {
        let next = self.text[at as usize..].chars().next();
        at == off || next.is_some_and(|c| at + c.len_utf8() as u32 == off)
    }

    /// `patch` set by hand on the text `[lo, hi)`, which looks like `look`
    /// (`direct_format`). A size or a colour that a part of a formula says is
    /// not in the look of the text: over such a formula the patch is said, also
    /// where the text around shows the same.
    pub(crate) fn set_by_hand(
        &self,
        (lo, hi): (u32, u32),
        look: &Look<'_>,
        patch: &SpanStyle,
    ) -> Paragraph {
        let formula = |at: u32| {
            let objects = &self.inline_objects;
            let i = objects.binary_search_by_key(&at, |o| o.at).ok()?;
            match &objects[i].kind {
                InlineKind::Math { formula } => Some(formula),
                _ => None,
            }
        };
        let object = '\u{FFFC}'.len_utf8() as u32;
        let edges: Vec<u32> = (self.inline_objects.iter().map(|o| o.at))
            .filter(|&at| (lo..hi).contains(&at) && self.is_formula(at))
            .flat_map(|at| [at, at + object])
            .collect();
        self.restyle_pieces(lo, hi, &edges, |at, own| {
            let mut out = look.set_by_hand(own, patch);
            let Some(formula) = formula(at) else {
                return out;
            };
            if patch.font_size.is_some() && formula.names_a_size() {
                (out.font_size, out.font_size_cs) = (patch.font_size, patch.font_size_cs);
            }
            if patch.says_color() && formula.names_a_color() {
                (out.color, out.color_theme) = (patch.color, patch.color_theme.clone());
            }
            out
        })
    }

    /// Clearing and repainting reach into the formulas of `[lo, hi)`: a size
    /// or a colour that only a part of one says goes too.
    pub(crate) fn plain_formulas(&mut self, lo: u32, hi: u32) {
        for object in &mut self.inline_objects {
            if let InlineKind::Math { formula } = &mut object.kind
                && (lo..hi).contains(&object.at)
                && let Cow::Owned(plain) = formula.without_look(true, true)
            {
                *formula = Arc::new(plain);
            }
        }
    }

    /// Are the formulas of `self` and `other` written alike?
    pub(crate) fn same_formulas(&self, other: &Paragraph) -> bool {
        fn formulas(p: &Paragraph) -> impl Iterator<Item = &Arc<MathFormula>> {
            p.inline_objects.iter().filter_map(|o| match &o.kind {
                InlineKind::Math { formula } => Some(formula),
                _ => None,
            })
        }
        formulas(self).eq(formulas(other))
    }
}
