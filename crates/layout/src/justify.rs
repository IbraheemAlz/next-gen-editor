//! A justified line goes from margin to margin (`w:jc`): the room it has left,
//! or lacks (issue #1241), goes to its spaces, under `distribute` to its
//! letters as well ([`spread`]), and under the three Kashida values to the
//! strokes that draw Arabic letters out ([`crate::kashida`]).
//!
//! Which lines are stretched is one rule for both composers of
//! [`crate::paragraph`]: a line that wrapped is, and (issue #603) one a soft
//! break ends unless the document says otherwise
//! ([`crate::break_rules::BreakRules`]). `distribute` stretches every line, the
//! paragraph's last one too.
//!
//! Issue #808 — only the text behind the line's last tab moves, as in Word:
//! what stands in front of a tab keeps its place, and a tab is never a gap to
//! widen. An ALIGNED last tab whose text wrapped gives its room back to that
//! text; the text of one that did not wrap stays at its stop.

use crate::boxes::{LineBox, VisualRun};
use crate::break_rules::{SpaceShares, ends_at_soft_break, is_justify_space};
use crate::kashida;
use crate::line_fill::ComposedLine;
use crate::paragraph::{ParagraphConfig, line_advance, trailing_white_space};
use std::ops::Range;
use text_pipeline::justify_kashida::{JoinRole, join_role};
use text_pipeline::{Alignment, FontStack, ParagraphBidi, RunOrder};

/// What a space takes before letters take as much as it does, in its widths.
pub(crate) const SPACE: f32 = 0.5;

/// Give the text of `composed` the room its line has left, or lacks. `true`:
/// some of it stays white ([`crate::DegradeReason::KashidaCapped`]).
pub(crate) fn justify(
    composed: &mut ComposedLine,
    cfg: &ParagraphConfig<'_>,
    bidi: &ParagraphBidi,
) -> bool {
    let line = &mut composed.line;
    let (alignment, squeezed) = (cfg.alignment, composed.squeezed);
    let aligned_tab = composed.last_tab.filter(|tab| tab.is_aligned());
    let stretches = alignment.is_justified()
        && (composed.broke
            || aligned_tab.is_none()
                && match ends_at_soft_break(line, cfg.text) {
                    true => cfg.breaks.expand_soft_break,
                    false => alignment == Alignment::Distribute,
                });
    if !squeezed && !stretches {
        return false;
    }
    /* What it ends with hangs past the margin (issue #702). */
    let (ink_end, hang) = trailing_white_space(line, cfg.text);
    let text = composed.last_tab.map_or(0, |tab| tab.end)..ink_end;
    let spaces = spaces_of(line, cfg.text, &text);
    if let Some(tab) = aligned_tab.filter(|_| !spaces.is_empty()) {
        crate::tabs::collapse(line, &tab);
    }
    let room = composed.width - composed.lead - (line.width - hang);
    if squeezed && room < 0.0 {
        distribute_to_spaces(line, &spaces, room, cfg.fonts);
    } else if squeezed || room <= 0.0 {
        return false;
    } else if alignment == Alignment::Distribute {
        if spread(line, &text, &spaces, room, cfg) == Spread::Nothing && composed.last_tab.is_none()
        {
            line.alignment = Alignment::Center;
        }
    } else if alignment.draws_out() {
        let capped = kashida::draw_out(line, &text, &spaces, room, cfg, bidi);
        line.width = line_advance(&line.runs);
        return capped;
    } else {
        distribute_to_spaces(line, &spaces, room, cfg.fonts);
    }
    line.width = line_advance(&line.runs);
    false
}

/// A glyph of a line: its run, and its place in that.
pub(crate) type GlyphAt = (usize, usize);

/// The spaces of the text `[text]` of `line`, from left to right.
fn spaces_of(line: &LineBox, source_text: &str, text: &Range<usize>) -> Vec<GlyphAt> {
    let mut spaces = Vec::new();
    for (ri, run) in line.runs.iter().enumerate() {
        for (gi, g) in run.glyphs.iter().enumerate() {
            let at = (run.source_range.start + g.cluster) as usize;
            if text.contains(&at) && source_text[at..].starts_with(is_justify_space) {
                spaces.push((ri, gi));
            }
        }
    }
    spaces
}

/// How wide each of `spaces` is by itself.
pub(crate) fn widths_of(line: &LineBox, spaces: &[GlyphAt], fonts: &FontStack) -> Vec<f32> {
    let mut widths: Vec<f32> = Vec::with_capacity(spaces.len());
    for (i, &(run, _)) in spaces.iter().enumerate() {
        widths.push(match i.checked_sub(1) {
            Some(last) if spaces[last].0 == run => widths[last],
            _ => space_width(&line.runs[run], fonts),
        });
    }
    widths
}

/// Give the line's inter-word spaces, the U+0020s ([`is_justify_space`], issue
/// #603), the room `extra`, less than nothing when they are squeezed: each its
/// share by how wide a space of its text is ([`SpaceShares`], issue #1363). A
/// line without one keeps its width.
pub(crate) fn distribute_to_spaces(
    line: &mut LineBox,
    spaces: &[GlyphAt],
    extra: f32,
    fonts: &FontStack,
) {
    let widths = widths_of(line, spaces, fonts);
    let Some(shares) = SpaceShares::of(&widths, extra) else {
        return;
    };
    for (&(run, glyph), width) in spaces.iter().zip(widths) {
        line.runs[run].glyphs[glyph].x_advance += shares.at(width);
    }
}

/// How wide a space of `run` is by itself. The one on the line may be kerned
/// with the letter behind it, which says nothing about its share of the room.
pub(crate) fn space_width(run: &VisualRun, fonts: &FontStack) -> f32 {
    let face = fonts.face(&run.font);
    let space = face.and_then(|face| face.glyph_metrics(' ', run.attrs.px_size).ok());
    let fx = &run.attrs.fx;
    space.map_or(0.0, |space| {
        (space.advance_width * fx.x_scale + fx.spacing_px).max(0.0)
    })
}

/// What the letters of a line become under `distribute`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spread {
    Apart,
    /// Its text is one piece, as one Arabic word is: Word centres it.
    Nothing,
}

/// Issue #1271 — `distribute` moves the letters of a line apart (ECMA-376
/// §17.18.44: "an equal amount of additional character pitch"). Read from
/// Word's own PDF (`tools/layout-compare`, `make_probes.py`,
/// `justify-strokes`): the spaces take [`SPACE`] of their width first, as they
/// do beside strokes, and what is left goes to every two characters that stand
/// side by side alike, a space being one of them. So a line that wrapped looks
/// as under `both`, and one that did not is spread.
///
/// Arabic letters stay together, those that do not join too, and with them the
/// whole text of a right-to-left run (`<w:rtl/>`), its numbers and its Latin
/// words: there the spaces take it all (31 lines of `justify-arabic`).
fn spread(
    line: &mut LineBox,
    text: &Range<usize>,
    spaces: &[GlyphAt],
    room: f32,
    cfg: &ParagraphConfig<'_>,
) -> Spread {
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Space,
        Together,
        Apart,
    }
    /* The clusters from left to right: the last glyph of each, and what it is. */
    let mut clusters: Vec<(GlyphAt, Kind)> = Vec::new();
    for (ri, run) in line.runs.iter().enumerate() {
        let base = run.source_range.start as usize;
        let rtl = run.attrs.fx.order.is_some_and(RunOrder::is_rtl);
        let mut behind = 0;
        for of_cluster in run.glyphs.chunk_by(|a, b| a.cluster == b.cluster) {
            behind += of_cluster.len();
            let at = base + of_cluster[0].cluster as usize;
            let c = cfg.text.get(at..).and_then(|t| t.chars().next());
            let Some(c) = c.filter(|_| text.contains(&at)) else {
                continue;
            };
            let kind = match c {
                c if is_justify_space(c) => Kind::Space,
                c if !rtl && join_role(c) == JoinRole::NonJoining => Kind::Apart,
                _ => Kind::Together,
            };
            clusters.push(((ri, behind - 1), kind));
        }
    }
    let gaps: Vec<GlyphAt> = clusters
        .windows(2)
        .filter_map(|pair| match (pair[0], pair[1]) {
            ((space, Kind::Space), _) | (_, (space, Kind::Space)) => Some(space),
            ((left, Kind::Apart), (_, Kind::Apart)) => Some(left),
            _ => None,
        })
        .collect();
    if gaps.is_empty() {
        return match clusters.is_empty() {
            true => Spread::Apart,
            false => Spread::Nothing,
        };
    }
    if clusters.iter().all(|&(_, kind)| kind != Kind::Apart) {
        distribute_to_spaces(line, spaces, room, cfg.fonts);
        return Spread::Apart;
    }
    let widths = widths_of(line, spaces, cfg.fonts);
    let first = SPACE * widths.iter().sum::<f32>();
    let part = if first > 0.0 {
        (room / first).min(1.0)
    } else {
        0.0
    };
    for (&(run, glyph), width) in spaces.iter().zip(widths) {
        line.runs[run].glyphs[glyph].x_advance += part * SPACE * width;
    }
    let share = (room - part * first).max(0.0) / gaps.len() as f32;
    for (run, glyph) in gaps {
        line.runs[run].glyphs[glyph].x_advance += share;
    }
    Spread::Apart
}

#[cfg(test)]
#[path = "justify_tests.rs"]
mod tests;
