//! Issue #273 — where the ends of a content control stand among the wrappers
//! (links, tracked changes, fields) that begin or end at the same place.
//!
//! A control and a link over the same words may lie either way round in a
//! file. The reader counts how many starts stood in front of the control's own
//! and how many ends behind it (`engine::SourceMarker::opens_before` /
//! `closes_after`); an edit can leave other wrappers there. [`Nesting::settle`]
//! keeps the place a control had where the XML still nests with it, else it
//! takes the first one that does.

use std::collections::{BTreeMap, BTreeSet};

use super::{PlacedKind, PlacedMarker};
use engine::{Field, FieldSpan, Hyperlink, Paragraph, Revision};

/// The wrappers around runs in the order they open at one place: links, then
/// tracked changes, then fields, of each the longer one first. Two changes over
/// the same text open in source order (issue #247: the reader records one when
/// it CLOSES, so the outer one stands later in the list).
pub(super) struct InOrder<'a> {
    pub(super) links: Vec<&'a Hyperlink>,
    pub(super) revisions: Vec<&'a Revision>,
    pub(super) fields: Vec<&'a Field>,
}

impl<'a> InOrder<'a> {
    /// `revisions` are `wrapping_revisions(para)`; `written` leaves out a link
    /// that would dangle.
    pub(super) fn of(
        para: &'a Paragraph,
        revisions: &'a [Revision],
        written: impl Fn(&Hyperlink) -> bool,
    ) -> Self {
        let mut links: Vec<_> = para.hyperlinks.iter().filter(|h| written(h)).collect();
        engine::sort::by(&mut links, |a, b| {
            a.start.cmp(&b.start).then(b.end.cmp(&a.end))
        });
        let mut revisions: Vec<_> = revisions.iter().rev().collect();
        engine::sort::by(&mut revisions, |a, b| {
            a.start.cmp(&b.start).then(b.end.cmp(&a.end))
        });
        let mut fields: Vec<_> = para.fields.iter().filter(|f| f.is_local()).collect();
        engine::sort::by(&mut fields, |a, b| {
            a.start.cmp(&b.start).then(b.end.cmp(&a.end))
        });
        Self {
            links,
            revisions,
            fields,
        }
    }

    /// Their byte ranges in a text of `len` bytes, the empty ones left out.
    pub(super) fn ranges(&self, len: usize) -> [Vec<(usize, usize)>; 3] {
        let range = |a: u32, b: u32| ((a as usize).min(len), (b as usize).min(len));
        [
            Vec::from_iter(self.links.iter().map(|h| range(h.start, h.end))),
            Vec::from_iter(self.revisions.iter().map(|r| range(r.start, r.end))),
            Vec::from_iter(self.fields.iter().map(|f| range(f.start, f.end))),
        ]
        .map(|mut kind| {
            kind.retain(|(s, e)| s < e);
            kind
        })
    }
}

/// One of them, with its turn among the starts and the ends at one place.
struct Wrapper {
    start: usize,
    end: usize,
    start_turn: usize,
    end_turn: usize,
}

/// What is written at one place, in this order: the ends of wrappers, the ends
/// of fields over several paragraphs, the starts of such fields, the starts of
/// wrappers.
#[derive(Default, Clone, Copy)]
struct Due {
    ends: usize,
    tails: usize,
    heads: usize,
    starts: usize,
}

impl Due {
    fn closes(self) -> usize {
        self.ends + self.tails
    }
    fn opens(self) -> usize {
        self.heads + self.starts
    }
}

/// A content control (or another wrapper of the source) on its way out.
#[derive(Clone, Copy)]
pub(super) struct Pair {
    pub(super) id: u32,
    pub(super) start: usize,
    pub(super) end: usize,
    /// The pair it lies in.
    pub(super) parent: Option<usize>,
}

/// The wrappers of one paragraph as the writer nests them.
pub(super) struct Nesting {
    /// By start, then turn.
    wrappers: Vec<Wrapper>,
    /// Indexes into them by end, then turn.
    by_end: Vec<usize>,
    due: BTreeMap<usize, Due>,
}

/// How many starts stand in front of a control's own, how many ends behind it.
type Slot = (usize, usize);

impl Nesting {
    pub(super) fn of(para: &Paragraph, order: &InOrder<'_>) -> Self {
        let len = para.text.len();
        let kinds = order.ranges(len);
        let mut due: BTreeMap<usize, Due> = BTreeMap::new();
        let at = |offset: u32| (offset as usize).min(len);
        for f in &para.fields {
            match f.span {
                Some(FieldSpan::Head) => due.entry(at(f.start)).or_default().heads += 1,
                Some(FieldSpan::Tail) => due.entry(at(f.end)).or_default().tails += 1,
                None => {}
            }
        }
        /* The starts count among the ends where both are due. */
        for d in due.values_mut().filter(|d| d.tails > 0) {
            d.tails += std::mem::take(&mut d.heads);
        }
        let ends = kinds.iter().flatten().flat_map(|&(s, e)| [s, e]);
        let places: BTreeSet<usize> = ends.collect();
        let mut wrappers: Vec<Wrapper> = Vec::new();
        let mut open: [Vec<usize>; 3] = Default::default();
        let mut next = [0usize; 3];
        for at in places {
            let d = due.entry(at).or_default();
            for stack in open.iter_mut().rev() {
                while let Some(&i) = stack.last()
                    && wrappers[i].end <= at
                {
                    (wrappers[i].end, wrappers[i].end_turn) = (at, d.ends);
                    d.ends += 1;
                    stack.pop();
                }
            }
            for ((kind, next), stack) in kinds.iter().zip(&mut next).zip(&mut open) {
                while let Some(&(start, end)) = kind.get(*next)
                    && start == at
                {
                    *next += 1;
                    stack.push(wrappers.len());
                    wrappers.push(Wrapper {
                        start,
                        end,
                        start_turn: d.opens(),
                        end_turn: 0,
                    });
                    d.starts += 1;
                }
            }
        }
        let mut by_end = Vec::from_iter(0..wrappers.len());
        engine::sort::by_key(&mut by_end, |&i| (wrappers[i].end, wrappers[i].end_turn));
        Self {
            wrappers,
            by_end,
            due,
        }
    }

    fn due(&self, at: usize) -> Due {
        self.due.get(&at).copied().unwrap_or_default()
    }

    /// The place of the control over `[s, e)`: the one it `asked` for or the
    /// first other one, nothing in front of `at_least` (its parent's, where
    /// they begin or end together). `None`: wherever it stood, a wrapper would
    /// begin on one side of an end of it and end on the other.
    fn slot(&self, (s, e): (usize, usize), asked: Slot, at_least: Slot) -> Option<Slot> {
        let from = self.wrappers.partition_point(|w| w.start < s);
        let starting = self.wrappers[from..].iter().take_while(|w| w.start < e);
        let from = self.by_end.partition_point(|&i| self.wrappers[i].end <= s);
        let ending = self.by_end[from..].iter().map(|&i| &self.wrappers[i]);
        let ending = ending.take_while(|w| w.end <= e);

        let (here, there) = (self.due(s), self.due(e));
        /* As many starts as must be in front of it, and as may be. */
        let (mut least, mut most) = (at_least.0, here.opens());
        /* The last turn of each start at `s` whose end is at `e`, by turn. */
        let mut both: Vec<(usize, usize)> = Vec::new();
        for w in starting {
            match (w.start == s, w.end.cmp(&e)) {
                (true, std::cmp::Ordering::Greater) => least = least.max(w.start_turn + 1),
                (true, std::cmp::Ordering::Less) => most = most.min(w.start_turn),
                (true, std::cmp::Ordering::Equal) => both.push((w.start_turn, w.end_turn)),
                (false, std::cmp::Ordering::Greater) => return None,
                (false, _) => {}
            }
        }
        /* Of the ends at `e`: how many belong around it, the first of them. */
        let (mut around, mut first) = (0, there.ends);
        for w in ending.filter(|w| w.start < s) {
            if w.end < e {
                return None;
            }
            (around, first) = (around + 1, first.min(w.end_turn));
        }
        let mut both = both.into_iter().peekable();
        let mut found = None;
        for starts in 0..=most {
            while let Some((_, end_turn)) = both.next_if(|(turn, _)| *turn < starts) {
                (around, first) = (around + 1, first.min(end_turn));
            }
            /* Those around it are the last ones. */
            if starts < least || first + around != there.ends {
                continue;
            }
            let ends = match around {
                0 => asked.1.min(there.tails).max(at_least.1),
                n => there.tails + n,
            };
            if starts == asked.0 {
                return Some((starts, ends));
            }
            found = found.or(Some((starts, ends)));
        }
        found
    }

    /// Give both ends of every pair their slot. `placed` is in offset order,
    /// `pairs` in the order of their openers. `false`: a pair crosses a wrapper
    /// wherever it stood; nothing has been changed then.
    pub(super) fn settle(&self, placed: &mut [PlacedMarker<'_>], pairs: &[Pair]) -> bool {
        let mut asked = vec![(0, 0); pairs.len()];
        for mk in placed.iter() {
            match mk.kind {
                PlacedKind::Open(i) => asked[i].0 = mk.slot.1,
                PlacedKind::Close(i) => asked[i].1 = mk.slot.0,
                PlacedKind::Plain => {}
            }
        }
        let mut slots: Vec<Slot> = vec![(0, 0); pairs.len()];
        for (i, p) in pairs.iter().enumerate().filter(|(_, p)| p.start < p.end) {
            let at_least = p.parent.map_or((0, 0), |o| {
                let shares = |same: bool, slot: usize| if same { slot } else { 0 };
                (
                    shares(pairs[o].start == p.start, slots[o].0),
                    shares(pairs[o].end == p.end, slots[o].1),
                )
            });
            match self.slot((p.start, p.end), asked[i], at_least) {
                Some(slot) => slots[i] = slot,
                None => return false,
            }
        }
        for group in placed.chunk_by_mut(|a, b| a.at == b.at) {
            self.settle_at(group, pairs, &slots);
        }
        true
    }

    /// The pairs' ends at one place, in source order. An empty pair is one
    /// piece, with everything in it: between what stood in front of it and what
    /// stood behind it.
    fn settle_at(&self, group: &mut [PlacedMarker<'_>], pairs: &[Pair], slots: &[Slot]) {
        let due = self.due(group[0].at);
        let (closes, all) = (due.closes(), due.closes() + due.opens());
        /* Counted through: the ends, then the starts. */
        let fixed = |kind: PlacedKind| match kind {
            PlacedKind::Open(i) if pairs[i].start < pairs[i].end => Some(closes + slots[i].0),
            PlacedKind::Close(i) if pairs[i].start < pairs[i].end => {
                Some(closes.saturating_sub(slots[i].1))
            }
            _ => None,
        };
        let mut next = all;
        let mut behind: Vec<usize> = Vec::with_capacity(group.len());
        for mk in group.iter().rev() {
            behind.push(next);
            next = fixed(mk.kind).unwrap_or(next);
        }
        let mut last = 0;
        let mut inside: Option<(usize, usize)> = None;
        for (mk, behind) in group.iter_mut().zip(behind.into_iter().rev()) {
            let place = match (fixed(mk.kind), inside, mk.kind) {
                (Some(place), ..) => place,
                (None, Some((_, place)), _) => place,
                (None, None, PlacedKind::Plain) => continue,
                (None, None, PlacedKind::Open(i) | PlacedKind::Close(i)) => {
                    let asked = match mk.slot {
                        (_, starts) if starts > 0 => closes + starts,
                        (ends, _) => closes.saturating_sub(ends),
                    };
                    let place = asked.min(behind).max(last);
                    inside = Some((i, place));
                    place
                }
            };
            if let (PlacedKind::Close(i), Some((outer, _))) = (mk.kind, inside)
                && i == outer
            {
                inside = None;
            }
            last = place;
            mk.slot = (closes.saturating_sub(place), place.saturating_sub(closes));
        }
    }
}

#[cfg(test)]
#[path = "writer_nesting_tests.rs"]
mod tests;
