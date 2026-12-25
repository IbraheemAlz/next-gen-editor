//! Issue #1504 — a space that has less room on the line than its font gives it
//! stands in one text object with a letter: the one in front of it, or the one
//! behind it where a run begins with it.
//!
//! PDFium (Chrome, Edge) passes over an object without ink, so over a space that
//! is an object of its own, and makes a space where the gap to the next letter is
//! wide enough: a sixth to a half of the wider one of the two. In condensed text
//! it is not, and `على أهل` was copied as `علىأهل`. In an object that has ink a
//! space is read as it is written.

use crate::FontObj;
use crate::letter_slots::FaceSlots;
use crate::text_map::Cluster;
use layout::{PositionedGlyph, VisualRun};
use pdf_writer::{Content, Str};
use rustybuzz::ttf_parser::GlyphId;
use text_pipeline::LoadedFont;

/// A text object whose place on the page is written and whose codes are not yet.
pub(crate) struct Object {
    /// Its codes, each with how far back from the end of the one before it it
    /// stands, in thousandths of an em. Never empty.
    codes: Vec<(f32, u16)>,
    /// The glyph of its own face the last of them shows, and where it stands.
    id: u16,
    at: f32,
    up: f32,
    /// How wide an em is there (points).
    em: f32,
    /// Nothing but narrow spaces so far.
    blank: bool,
}

/// `true` where `glyph` is a space with less room than `face` gives it.
pub(crate) fn is_one(
    run: &VisualRun,
    cluster: &Cluster<'_>,
    glyph: &PositionedGlyph,
    face: &LoadedFont,
) -> bool {
    if !matches!(cluster.source_text(), Some(" " | "\u{a0}")) {
        return false;
    }
    let own = face.face_rustybuzz().glyph_hor_advance(GlyphId(glyph.id));
    let em = run.attrs.px_size * run.attrs.fx.x_scale;
    let own = f32::from(own.unwrap_or(0)) / f32::from(face.units_per_em()) * em;
    glyph.x_advance < own * 0.999
}

impl Object {
    /// The object that begins with `code`, glyph `id`, at the place `at`; `blank`
    /// for a narrow space.
    pub(crate) fn new((code, id): (u16, u16), [at, up]: [f32; 2], em: f32, blank: bool) -> Self {
        Self {
            codes: vec![(0.0, code)],
            id,
            at,
            up,
            em,
            blank,
        }
    }

    /// Takes `code`, glyph `id` of `face`, that stands at the place `at`: a narrow
    /// space (`blank`), or the letter behind one that has no letter yet. `false`
    /// for any other, and for one too far away: a reader makes a space of such a
    /// gap itself.
    pub(crate) fn take(
        &mut self,
        (code, id): (u16, u16),
        [at, up]: [f32; 2],
        blank: bool,
        (fo, face, slots): (&FontObj, &LoadedFont, Option<&FaceSlots>),
    ) -> bool {
        let first_letter = self.blank && up == self.up;
        if !(blank || first_letter) {
            return false;
        }
        let end = self.at + fo.moved.borrow().room(self.id, face, slots) * self.em;
        let back = (end - at) / self.em * 1000.0;
        let near = back.is_finite() && back > -50.0;
        if near {
            self.codes.push((back, code));
            (self.id, self.at) = (id, at);
            self.blank &= blank;
        }
        near
    }

    pub(crate) fn show(self, content: &mut Content) {
        if let [(_, code)] = self.codes[..] {
            content.show(Str(&code.to_be_bytes()));
            return;
        }
        let mut shown = content.show_positioned();
        let mut items = shown.items();
        for (at, (back, code)) in self.codes.into_iter().enumerate() {
            if at > 0 {
                items.adjust(back);
            }
            items.show(Str(&code.to_be_bytes()));
        }
    }
}
