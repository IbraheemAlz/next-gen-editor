//! Issue #861 — no character of ordinary text leaves an empty gap.
//!
//! `paragraph::shape_stretch` shapes a text piece in the ONE face its
//! script, family and style resolve to. A character that face does not map
//! comes back as glyph 0 (`.notdef`), which no painter draws: the text was
//! stored and saved, and looked lost. [`fill_gaps`] runs over every shaped
//! piece that holds such a glyph and gives the characters something to be
//! seen by. It runs INSIDE `shape_stretch`, so the line builder and the
//! width probe (which share it, issue #701) cannot disagree about it.
//!
//! The unit is the GRAPHEME CLUSTER, never a single character: an emoji
//! sequence or a letter with its marks is one thing to the reader, one
//! caret stop and one Backspace, so it is one glyph here too. A cluster
//! whose base the face does draw keeps it, and only the marks it lacks are
//! filled in after it.
//!
//! A cluster no loaded face draws paints the visible stand-in
//! ([`UNKNOWN_SYMBOL`], `□` — the rule symbols (#357), symbol-font codes
//! and list markers (#730) already follow), one per cluster, at the run's
//! size. What stays exactly as it was:
//!
//! * the TEXT: the glyph keeps the cluster's source bytes, so carets,
//!   Backspace, the clipboard, the a11y tree, the saved file and PDF text
//!   extraction (`format_pdf::text_map` sees a glyph that does not spell
//!   its cluster and writes the `/ActualText`) all have the real character;
//! * the LINE PITCH and the caret: [`Resolved::metrics_id`] names the face
//!   the text was resolved to, so a stand-in from another face never makes
//!   a line taller;
//! * a character that is not meant to be seen
//!   ([`text_pipeline::needs_glyph`]): it keeps its glyph 0;
//! * a piece with no gap, glyph for glyph — the nominal path never enters
//!   this module.

use engine::run_content::UNKNOWN_SYMBOL;
use std::ops::Range;
use text_pipeline::{
    FontStack, LoadedFont, Resolved, ShapedGlyph, ShapingDirection, Synthesis, grapheme_boundaries,
    needs_glyph, shape_text,
};

/// A share of a shaped text piece that ONE face draws.
pub(crate) struct ShapedText<'f> {
    pub(crate) resolved: Resolved<'f>,
    /// Paragraph-absolute bytes.
    pub(crate) range: Range<u32>,
    /// Visual order; `cluster` is relative to `range.start`.
    pub(crate) glyphs: Vec<ShapedGlyph>,
}

/// The piece a [`ShapedText`] was shaped from.
pub(crate) struct GapContext<'f, 's> {
    pub(crate) fonts: &'f FontStack,
    /// The shaped stretch, and the paragraph byte it starts at.
    pub(crate) stretch: &'s str,
    pub(crate) abs: u32,
    pub(crate) px_size: f32,
    pub(crate) direction: ShapingDirection,
    /// `<w:caps/>`: the glyphs are those of the upper-cased text.
    pub(crate) caps: bool,
}

/// Whether [`fill_gaps`] has anything to look at: some glyph is `.notdef`.
pub(crate) fn has_gap(glyphs: &[ShapedGlyph]) -> bool {
    glyphs.iter().any(|g| g.glyph_id == 0)
}

/// Cut `text` where its face draws nothing for a character that is meant to
/// be seen and give those clusters a glyph (module docs). Logical order;
/// the ranges partition `text.range`. `text` itself comes back when nothing
/// visible is missing, or when no loaded face even has the stand-in.
pub(crate) fn fill_gaps<'f>(ctx: &GapContext<'f, '_>, text: ShapedText<'f>) -> Vec<ShapedText<'f>> {
    let source =
        &ctx.stretch[(text.range.start - ctx.abs) as usize..(text.range.end - ctx.abs) as usize];
    let cut = Cut::of(source, &text.glyphs, |c| {
        draws(text.resolved.face, c, ctx.caps)
    });
    if cut.missing.is_empty() {
        return vec![text];
    }
    let Some(stand_in) = StandIn::of(ctx.fonts, &text.resolved, ctx.px_size) else {
        return vec![text];
    };

    /* Each part's own glyphs, still in visual order. A missing cluster's
    `.notdef` goes: something is drawn in its place. */
    let mut own: Vec<Vec<ShapedGlyph>> = cut.parts.iter().map(|_| Vec::new()).collect();
    for g in &text.glyphs {
        let at = g.cluster as usize;
        let k = cut
            .parts
            .partition_point(|p| p.range.end <= at)
            .min(cut.parts.len() - 1);
        if cut.parts[k].gap || (g.glyph_id == 0 && cut.is_missing(at)) {
            continue;
        }
        own[k].push(g.clone());
    }

    let mut out: Vec<ShapedText<'f>> = Vec::new();
    let mut push = |range: Range<usize>, resolved: Resolved<'f>, mut glyphs: Vec<ShapedGlyph>| {
        let abs = |at: usize| text.range.start + at as u32;
        if glyphs.is_empty()
            && let Some(prev) = out.last_mut()
        {
            /* Bytes whose glyph a neighbour's cluster took. */
            prev.range.end = abs(range.end);
            return;
        }
        for g in &mut glyphs {
            g.cluster -= range.start as u32;
        }
        out.push(ShapedText {
            resolved,
            range: abs(range.start)..abs(range.end),
            glyphs,
        });
    };
    let mut i = 0;
    while i < cut.parts.len() {
        if !cut.parts[i].gap {
            let glyphs = std::mem::take(&mut own[i]);
            push(cut.parts[i].range.clone(), text.resolved, glyphs);
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < cut.parts.len() && cut.parts[j].gap {
            j += 1;
        }
        let gaps = &cut.parts[i..j];
        let mut glyphs: Vec<ShapedGlyph> = gaps
            .iter()
            .map(|p| stand_in.glyph_at(p.range.start as u32))
            .collect();
        if matches!(ctx.direction, ShapingDirection::Rtl) {
            glyphs.reverse();
        }
        push(
            gaps[0].range.start..gaps[gaps.len() - 1].range.end,
            stand_in.resolved,
            glyphs,
        );
        i = j;
    }
    out
}

/// `true` when `face` draws `c` (its capital under `caps`).
fn draws(face: &LoadedFont, c: char, caps: bool) -> bool {
    if caps {
        c.to_uppercase().all(|u| !needs_glyph(u) || face.covers(u))
    } else {
        face.covers(c)
    }
}

/// A piece's source text cut into what its face draws and what it does not.
struct Cut {
    /// Consecutive, covering the whole piece; a `gap` part is ONE grapheme
    /// cluster (or its tail, when the face draws its base).
    parts: Vec<Part>,
    /// The grapheme clusters holding a gap, ascending.
    missing: Vec<Range<usize>>,
}

struct Part {
    range: Range<usize>,
    gap: bool,
}

impl Cut {
    fn of(source: &str, glyphs: &[ShapedGlyph], draws: impl Fn(char) -> bool) -> Self {
        /* The shaped clusters that came back with a `.notdef`, as bytes. */
        let mut starts: Vec<usize> = glyphs.iter().map(|g| g.cluster as usize).collect();
        starts.sort_unstable();
        starts.dedup();
        let mut hits: Vec<Range<usize>> = glyphs
            .iter()
            .filter(|g| g.glyph_id == 0)
            .map(|g| {
                let at = g.cluster as usize;
                let next = starts.partition_point(|&s| s <= at);
                at..starts.get(next).copied().unwrap_or(source.len())
            })
            .collect();
        hits.sort_unstable_by_key(|r| r.start);
        hits.dedup();

        let mut cut = Cut {
            parts: Vec::new(),
            missing: Vec::new(),
        };
        let mut hit = 0;
        let bounds: Vec<usize> = grapheme_boundaries(source).collect();
        for w in bounds.windows(2) {
            let (start, end) = (w[0], w[1]);
            while hits.get(hit).is_some_and(|r| r.end <= start) {
                hit += 1;
            }
            let first_missing = hits
                .get(hit)
                .filter(|r| r.start < end)
                .and_then(|_| {
                    source[start..end]
                        .char_indices()
                        .find(|&(_, c)| needs_glyph(c) && !draws(c))
                })
                .map(|(i, _)| start + i);
            let Some(at) = first_missing else {
                cut.push_drawn(start..end);
                continue;
            };
            cut.missing.push(start..end);
            let gap_start = if source[start..at].chars().any(needs_glyph) {
                /* The face draws the base: it stays, the rest follows it. */
                cut.push_drawn(start..at);
                at
            } else {
                start
            };
            cut.parts.push(Part {
                range: gap_start..end,
                gap: true,
            });
        }
        cut
    }

    fn push_drawn(&mut self, range: Range<usize>) {
        match self.parts.last_mut() {
            Some(prev) if !prev.gap => prev.range.end = range.end,
            _ => self.parts.push(Part { range, gap: false }),
        }
    }

    /// Whether byte `at` lies in a cluster holding a gap.
    fn is_missing(&self, at: usize) -> bool {
        let k = self.missing.partition_point(|r| r.end <= at);
        self.missing.get(k).is_some_and(|r| r.start <= at)
    }
}

/// The visible stand-in for a cluster no loaded face draws.
struct StandIn<'f> {
    resolved: Resolved<'f>,
    glyph: ShapedGlyph,
}

impl<'f> StandIn<'f> {
    /// From the text's own face when it has the glyph, else the first face
    /// of the stack's walk that does; `None` when none does.
    fn of(fonts: &'f FontStack, own: &Resolved<'f>, px_size: f32) -> Option<Self> {
        let resolved = if own.face.covers(UNKNOWN_SYMBOL) {
            *own
        } else {
            let (id, face) = fonts.resolve_covering(UNKNOWN_SYMBOL)?;
            Resolved {
                id,
                face,
                synthesis: Synthesis::default(),
                matched: own.matched,
                metrics_id: Some(own.metrics_id.unwrap_or(own.id)),
            }
        };
        let mut text = [0u8; 4];
        let shaped = shape_text(
            resolved.face,
            UNKNOWN_SYMBOL.encode_utf8(&mut text),
            ShapingDirection::Ltr,
            px_size,
        );
        let glyph = shaped.glyphs.into_iter().find(|g| g.glyph_id != 0)?;
        Some(Self { resolved, glyph })
    }

    fn glyph_at(&self, cluster: u32) -> ShapedGlyph {
        ShapedGlyph {
            cluster,
            ..self.glyph.clone()
        }
    }
}

#[cfg(test)]
#[path = "glyph_fallback_tests.rs"]
mod tests;
