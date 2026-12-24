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
//!
//! A phonetic guide (issue #450) is such a wrapper too, but one the schema
//! lets hold runs and tracked changes only: a link over its word is always
//! around it, and one over a part of the word leaves no guide.

use super::links::link_elements;
use super::{Boundaries, OutMarker, PairEnd, Piece};
use engine::content_control::is_phonetic_guide;
use engine::{MarkerRole, Paragraph, SourceMarker};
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
    let mut before = vec![total; markers.len()];
    let mut next = total;
    for i in (0..markers.len()).rev() {
        before[i] = next;
        if holds_text(&markers[i]) {
            next = out[i];
        }
    }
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
        out[i] = match opened.get(&p.pair) {
            Some(&at) => at,
            None => out[i].clamp(from, before[i].max(from)),
        };
        opened.insert(p.pair, out[i]);
    }
    out
}

/// How many of `opens` stand in front of the start of `p`: all that reach
/// further and the links of a guide's word, none that ends earlier, and of
/// the others as many as the source had there (`said`).
fn start_place(opens: &[Piece], p: &PairEnd, said: usize) -> usize {
    let reaches_further = |w: &Piece| {
        w.covers.is_some_and(|(_, e)| e > p.end) || (p.guide && w.xml.starts_with("<w:hyperlink"))
    };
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

/// Every wrapper of `para`'s source around text: the id its marks have, its
/// range and its start, in the order they end. Nothing where the marks lost
/// their places.
fn wrappers(para: &Paragraph) -> Vec<(u32, u32, u32, &SourceMarker)> {
    let markup = para.source_markup.as_deref();
    let mut open: Vec<(u32, &SourceMarker)> = Vec::new();
    let mut out = Vec::new();
    for m in markup
        .filter(|m| m.offsets_valid(para.text.len()))
        .map_or(&[][..], |m| &m.markers)
    {
        match m.role {
            MarkerRole::Open { id, .. } => open.push((id, m)),
            MarkerRole::Close { id } => {
                if let Some(i) = open.iter().rposition(|(o, _)| *o == id) {
                    let (_, start) = open[i];
                    open.truncate(i);
                    if start.at < m.at {
                        out.push((id, start.at, m.at, start));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The ids of the phonetic guides a link begins or ends in: the link stays,
/// the word is ordinary text.
pub(super) fn guides_cut_by_links(para: &Paragraph) -> Vec<u32> {
    if link_elements(para).next().is_none() {
        return Vec::new();
    }
    let mut guides = wrappers(para);
    guides.retain(|(_, s, e, start)| {
        let cuts =
            |h: &engine::Hyperlink| h.start < *e && *s < h.end && !(h.start <= *s && *e <= h.end);
        is_phonetic_guide(&start.xml) && link_elements(para).any(cuts)
    });
    guides.into_iter().map(|(id, ..)| id).collect()
}

/// Whether `mark` is one end of a wrapper in `ids`.
pub(super) fn is_end_of(mark: &SourceMarker, ids: &[u32]) -> bool {
    match mark.role {
        MarkerRole::Open { id, .. } | MarkerRole::Close { id } => ids.contains(&id),
        _ => false,
    }
}

/// The source wrappers of a paragraph by where they start and by where they
/// end, to find the ones a range crosses.
pub(super) struct Crossed {
    starts: Vec<(u32, u32)>,
    ends: Vec<(u32, u32)>,
}

impl Crossed {
    pub(super) fn of(para: &Paragraph) -> Self {
        let mut starts: Vec<(u32, u32)> = wrappers(para)
            .into_iter()
            .map(|(_, s, e, _)| (s, e))
            .collect();
        let mut ends: Vec<(u32, u32)> = starts.iter().map(|&(s, e)| (e, s)).collect();
        engine::sort::natural(&mut starts);
        engine::sort::natural(&mut ends);
        Self { starts, ends }
    }

    /// Where `[start, end)` enters a wrapper it ends in, and where it leaves
    /// one it began in.
    pub(super) fn by(&self, start: u32, end: u32, cuts: &mut Vec<u32>) {
        let within = |of: &[(u32, u32)]| {
            let from = of.partition_point(|w| w.0 <= start);
            from..of.partition_point(|w| w.0 < end).max(from)
        };
        let entered = &self.starts[within(&self.starts)];
        cuts.extend(entered.iter().filter(|w| w.1 > end).map(|w| w.0));
        let left = &self.ends[within(&self.ends)];
        cuts.extend(left.iter().filter(|w| w.1 < start).map(|w| w.0));
    }
}

#[cfg(test)]
#[path = "writer_wrapper_sides_tests.rs"]
mod tests;
