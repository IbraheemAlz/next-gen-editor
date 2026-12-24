//! Tab stops over the levels of formatting (issues #1073 / #217).
//!
//! `<w:tabs>` ADDS to what the levels below it set (ECMA-376 §17.3.1.38): a
//! stop stands beside the inherited ones, takes the place of the one at its
//! position, and a `clear` stop takes that one away. So a paragraph says only
//! what differs from its style, and a stop the style gets later reaches it.

use crate::{
    MAX_TAB_STOPS, ParaProperties, Paragraph, StyleCascade, TabKind, TabStop, TabStopPatch,
};

/// Two stops within a twentieth of a point of each other: the positions come
/// from whole twips.
pub(crate) fn same_position(a: &TabStop, b: &TabStop) -> bool {
    (a.position_pt - b.position_pt).abs() < 0.05
}

fn at<'a>(stops: &'a [TabStop], place: &TabStop) -> Option<&'a TabStop> {
    stops.iter().find(|s| same_position(s, place))
}

fn same_stop(a: &TabStop, b: &TabStop) -> bool {
    same_position(a, b) && a.kind == b.kind && a.leader == b.leader
}

fn is_set(stop: &TabStop) -> bool {
    stop.kind != TabKind::Clear
}

/// The stops of a level that says `patch` over the ones `under` it, from left
/// to right. A cleared position stays in the list as cleared: it holds off the
/// stop of a list level too ([`Paragraph::tab_stops_with`]).
pub(crate) fn over(under: Vec<TabStop>, patch: Vec<TabStop>) -> Vec<TabStop> {
    if patch.is_empty() {
        return under;
    }
    if under.is_empty() {
        return patch;
    }
    let mut out = under;
    out.retain(|s| at(&patch, s).is_none());
    out.truncate(MAX_TAB_STOPS.saturating_sub(patch.len()));
    out.extend(patch);
    in_order(out)
}

/// What a level must say itself to show exactly the stops `shown` over the
/// `inherited` ones; `said` is what it says now. A stop it already said stays
/// said, also one that only repeats an inherited one.
pub fn own_tab_stops(inherited: &[TabStop], said: &[TabStop], shown: &[TabStop]) -> Vec<TabStop> {
    if over(inherited.to_vec(), said.to_vec()) == shown {
        return said.to_vec();
    }
    let sets = |place: &TabStop| at(shown, place).is_some_and(is_set);
    let gives = |s: &TabStop| at(inherited, s).is_some_and(|i| same_stop(i, s));
    let says = |s: &TabStop| at(said, s).is_some_and(|o| same_stop(o, s));
    let mut out: Vec<TabStop> = shown
        .iter()
        .filter(|s| is_set(s) && (says(s) || !gives(s)))
        .copied()
        .collect();
    /* Taken away: an inherited stop nothing shows any more, and what was
    cleared before and still is. */
    let taken = inherited.iter().filter(|s| is_set(s));
    let cleared = said.iter().chain(shown).filter(|s| !is_set(s));
    for stop in taken.chain(cleared) {
        if !sets(stop) && at(&out, stop).is_none() {
            out.push(TabStop {
                position_pt: stop.position_pt,
                kind: TabKind::Clear,
                leader: Default::default(),
            });
        }
    }
    out.truncate(MAX_TAB_STOPS);
    in_order(out)
}

fn in_order(mut stops: Vec<TabStop>) -> Vec<TabStop> {
    stops.sort_by(|a, b| a.position_pt.total_cmp(&b.position_pt));
    stops
}

impl TabStopPatch {
    /// The stop this entry, the `i`-th of `count`, makes of the stops shown
    /// `now`. An entry without a leader keeps that of the stop at its place;
    /// in a list as long as before a stop was moved, and it is the `i`-th.
    pub(crate) fn over(&self, now: &[TabStop], i: usize, count: usize) -> TabStop {
        let stop = TabStop {
            position_pt: self.position_pt,
            kind: self.kind,
            leader: self.leader.unwrap_or_default(),
        };
        let moved = || now.get(i).filter(|_| now.len() == count);
        match self.leader {
            Some(_) => stop,
            None => TabStop {
                leader: at(now, &stop)
                    .or_else(moved)
                    .map_or(stop.leader, |s| s.leader),
                ..stop
            },
        }
    }
}

impl Paragraph {
    /// The stops the paragraph's text has and the ruler shows, a list level's
    /// apart: what its style and it set and nothing cleared.
    pub fn set_stops(&self) -> impl Iterator<Item = &TabStop> {
        self.props.tab_stops.iter().filter(|s| is_set(s))
    }
}

impl StyleCascade<'_> {
    /// Make `para` show exactly the stops `shown`, saying itself only what
    /// its style does not.
    pub fn set_direct_tab_stops(
        &self,
        para: &mut Paragraph,
        style_defaults: &ParaProperties,
        shown: &[TabStop],
    ) {
        let inherited = self
            .para(style_defaults, para.style_id.as_deref())
            .tab_stops;
        let own = own_tab_stops(&inherited, &para.direct_overrides.tab_stops, shown);
        para.direct_overrides.tab_stops.clone_from(&own);
        para.props.tab_stops = over(inherited, own);
    }
}

#[cfg(test)]
#[path = "tab_stops_tests.rs"]
mod tests;
