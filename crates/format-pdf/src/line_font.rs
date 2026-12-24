//! Issue #1361 — a right-to-left line is written with one font.
//!
//! Firefox's viewer (pdf.js) begins a new piece of text wherever the font or its
//! size changes. It turns every piece round by itself and leaves them in the order
//! they are written in, from left to right. So a line whose number, Latin word or
//! bold word has a face of its own was copied as `من العقد 1 المادة`, and a phrase
//! that goes over the number was not found. Writing the pieces in the order they
//! are read in does not help: Firefox loses the spaces between them then, and MuPDF
//! and poppler take each for a line.
//!
//! So a stretch of a line whose runs stand in another order than in the text has
//! one font and one size: those of its right-to-left letters. What another face
//! draws is taken into that font, outline and advance ([`crate::moved_glyphs`]);
//! another size is in the text matrix. Every other stretch stays as it is, and so
//! does a run whose face cannot give its glyphs: one with CFF outlines, one that
//! must be embedded whole, an emoji, a formula.

use crate::moved_glyphs::Lender;
use crate::{FontObj, Res, color_glyphs, text_map};
use layout::{LineBox, VisualRun};
use text_pipeline::{LoadedFont, ShapingDirection};

/// The font a stretch of a line is written with.
#[derive(Clone, Copy)]
pub(crate) struct LineFont<'a> {
    pub(crate) fo: &'a FontObj,
    pub(crate) size: f32,
    id: &'a str,
    face: &'a LoadedFont,
}

impl<'a> LineFont<'a> {
    /// The font `run` is drawn with, if a stretch can have it or take from it.
    fn of_run(run: &VisualRun, res: &Res<'a>) -> Option<Self> {
        let size = run.attrs.px_size;
        let shows = size.is_finite() && size > 0.0 && run.glyphs.iter().any(text_map::shows);
        if !shows || run.math.is_some() || color_glyphs::beside_text(run, res.stack) {
            return None;
        }
        let (id, fo) = res.fonts.iter().find(|(id, _)| id == &run.font)?;
        let face = res.stack.face(id)?;
        let id = id.as_str();
        let font = Self { fo, size, id, face };
        fo.moved.borrow().can_change().then_some(font)
    }

    /// The code that shows what glyph `id` of `from` does; `None` where this font
    /// cannot have it.
    pub(crate) fn code(&self, from: &Lender<'_>, id: u16) -> Option<u16> {
        let own = match from.font == self.id {
            true => id,
            false => self.fo.moved.borrow_mut().take(self.face, from, id)?,
        };
        Some(self.fo.show_code(own))
    }
}

/// The font each run of `line` is written with where that is not simply its own;
/// empty for a line that needs none.
pub(crate) fn of<'a>(line: &LineBox, res: &Res<'a>) -> Vec<Option<LineFont<'a>>> {
    let runs = &line.runs;
    let rtl = |run: &VisualRun| run.direction == ShapingDirection::Rtl;
    if runs.len() < 2 || !runs.iter().any(rtl) {
        return Vec::new();
    }
    /* The first place in the text of what stands from each run on. */
    let mut rest: Vec<u32> = runs.iter().map(|r| r.source_range.start).collect();
    for i in (1..rest.len()).rev() {
        rest[i - 1] = rest[i - 1].min(rest[i]);
    }
    let mut out = Vec::with_capacity(runs.len());
    let mut last = 0;
    for (i, run) in runs.iter().enumerate() {
        last = last.max(run.source_range.start);
        /* Pieces on the two sides of a place with all of the text before it on
        the left are in order. */
        if rest.get(i + 1).is_some_and(|&next| next < last) {
            continue;
        }
        let stretch = &runs[out.len()..=i];
        let fonts = stretch.iter().map(|run| LineFont::of_run(run, res));
        let fonts: Vec<Option<LineFont<'a>>> = fonts.collect();
        let line_font = common(stretch.iter().zip(&fonts).filter(|(run, _)| rtl(run)));
        let same = |f: &LineFont<'_>| line_font.is_some_and(|l| l.id == f.id && l.size == f.size);
        let one = fonts.iter().flatten().all(same);
        out.extend(fonts.iter().map(|f| f.and(line_font).filter(|_| !one)));
    }
    out
}

/// The font most glyphs of `runs` are drawn with, in the size of the first of them.
fn common<'r, 'a: 'r>(
    runs: impl Iterator<Item = (&'r VisualRun, &'r Option<LineFont<'a>>)>,
) -> Option<LineFont<'a>> {
    let mut all: Vec<(LineFont<'a>, usize)> = Vec::new();
    for (run, font) in runs {
        let Some(font) = font else { continue };
        match all.iter_mut().find(|(known, _)| known.id == font.id) {
            Some((_, count)) => *count += run.glyphs.len(),
            None => all.push((*font, run.glyphs.len())),
        }
    }
    let most = all.iter().map(|(_, count)| *count).max()?;
    all.into_iter()
        .find(|(_, n)| *n == most)
        .map(|(font, _)| font)
}
