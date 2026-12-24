//! Which side of a link, a tracked change or a field a source wrapper stands
//! on (issues #272 / #458).
//!
//! The paragraph keeps a content control, a smart tag, a custom XML element
//! or a paragraph-level `mc:AlternateContent` as two marks around its text;
//! links, tracked changes and fields are ranges, and the writer makes their
//! elements anew. Where the two begin or end at one place of the text, the
//! ranges say which is around the other. Only two that cover the same text
//! can stand either way: there the source decides
//! ([`engine::SourceMarker::opens_before`] of the start), so
//! `<w:hyperlink><w:sdt>…` does not come back as `<w:sdt>…<w:hyperlink>`.

use super::{Boundaries, OutMarker, PairEnd, Piece};
use std::collections::HashMap;

/// Per source wrapper whose start was written: how many of the elements over
/// exactly its text are around it.
pub(super) type Sides = HashMap<usize, usize>;

/// Where each of `markers` goes among the pieces of `bounds` at one text
/// offset: in front of the piece of that number, counted over the ends and
/// then the starts.
pub(super) fn places(
    bounds: &Boundaries,
    markers: &[OutMarker<'_>],
    sides: &mut Sides,
) -> Vec<usize> {
    let ends = bounds.closes.len();
    let total = ends + bounds.opens.len();
    let mut out: Vec<usize> = markers
        .iter()
        .map(|m| {
            if m.opens_before > 0 {
                ends + (m.opens_before as usize).min(bounds.opens.len())
            } else {
                ends - (m.closes_after as usize).min(ends)
            }
        })
        .collect();
    if markers.iter().all(|m| m.pair.is_none()) {
        return out;
    }
    /* The wrappers around text first, in their order: an inner one never
    goes past the outer. */
    let mut last = 0;
    for (at, m) in out.iter_mut().zip(markers) {
        let Some(p) = m.pair.filter(|p| p.start < p.end) else {
            continue;
        };
        let own = if p.opens {
            ends + start_place(&bounds.opens, &p, *at - (*at).min(ends))
        } else {
            let around = sides.get(&p.pair).copied().unwrap_or(0);
            end_place(&bounds.closes, &p, around, *at)
        };
        *at = own.max(last);
        last = *at;
        if p.opens {
            let same = |w: &&Piece| w.covers == Some((p.start, p.end));
            let around = bounds.opens[..*at - ends].iter().filter(same).count();
            sides.insert(p.pair, around);
        }
    }
    /* An empty one is a mark like any other, but its two ends stay together
    and do not leave the wrapper they stand in. */
    let holds_text = |m: &OutMarker<'_>| m.pair.is_some_and(|p| p.start < p.end);
    let mut from = 0;
    let mut opened: HashMap<usize, usize> = HashMap::new();
    for i in 0..markers.len() {
        if holds_text(&markers[i]) {
            from = out[i];
            continue;
        }
        let Some(p) = markers[i].pair else {
            continue;
        };
        let to = (i + 1..markers.len())
            .find(|&k| holds_text(&markers[k]))
            .map_or(total, |k| out[k]);
        out[i] = match opened.get(&p.pair) {
            Some(&at) => at,
            None => out[i].clamp(from, to.max(from)),
        };
        opened.insert(p.pair, out[i]);
    }
    out
}

/// How many of `opens` stand in front of the start of `p`: all that reach
/// further, none that ends earlier, and of the others as many as the source
/// had there (`said`).
fn start_place(opens: &[Piece], p: &PairEnd, said: usize) -> usize {
    let reaches_further = |w: &Piece| w.covers.is_some_and(|(_, e)| e > p.end);
    let ends_earlier = |w: &Piece| w.covers.is_some_and(|(_, e)| e < p.end);
    let from = opens.iter().rposition(reaches_further).map_or(0, |i| i + 1);
    let to = opens.iter().position(ends_earlier).unwrap_or(opens.len());
    said.max(from).min(to)
}

/// How many of `closes` stand in front of the end of `p`: all that began in
/// it, none that is around it. The last `around` of those over the same text
/// are ([`Sides`]).
fn end_place(closes: &[Piece], p: &PairEnd, around: usize, said: usize) -> usize {
    let same: Vec<usize> = (0..closes.len())
        .filter(|&i| closes[i].covers == Some((p.start, p.end)))
        .collect();
    let outer = &same[same.len().saturating_sub(around)..];
    let is_around =
        |i: usize| outer.contains(&i) || closes[i].covers.is_some_and(|(s, _)| s < p.start);
    let is_inside = |i: usize| closes[i].covers.is_some() && !is_around(i);
    let from = (0..closes.len())
        .rfind(|&i| is_inside(i))
        .map_or(0, |i| i + 1);
    let to = (0..closes.len())
        .find(|&i| is_around(i))
        .unwrap_or(closes.len());
    said.min(to).max(from)
}

#[cfg(test)]
#[path = "writer_wrapper_sides_tests.rs"]
mod tests;
