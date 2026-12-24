//! Issue #1073 — the tab stops of a paragraph: how the levels that name them
//! add up, and what a command stores.
//!
//! `<w:tabs>` is the paragraph property that ADDS through the style hierarchy
//! (ECMA-376 §17.3.1.38, §17.7.2): a paragraph has the stops of the document
//! defaults, of every style of its chain and its own. At one position the last
//! level that names it decides, and `w:val="clear"` (§17.3.1.37) takes the
//! stop below it away. Word's "Header" and "Footer" keep their centre and
//! right stops in the style, many a "TOC 1" its dotted right one.
//!
//! What is stored where:
//!
//! - a LEVEL (a style's `para`, a paragraph's `direct_overrides`) holds what it
//!   says itself, its [`TabKind::Clear`] entries included;
//! - the cascade's answer (a paragraph's `props`) is [`over`] of them all. It
//!   keeps the `Clear` entries: the stops of a list level come in under the
//!   paragraph's ([`Paragraph::tab_stops_with`]), and a position the paragraph
//!   cleared stays clear. Whoever shows the stops leaves them out ([`shown`]).

use crate::{
    DocumentTree, LogicalPos, MAX_TAB_STOPS, ParaProperties, Paragraph, ParagraphStyle,
    StyleCascade, TabKind, TabLeader, TabStop, TabStopPatch,
};

/// Where a stop is, in twips, which is what a file holds.
fn twips(position_pt: f32) -> i32 {
    (position_pt * 20.0).round() as i32
}

/// Two stops at one position: only one of them can stand.
pub(crate) fn same_position(a: &TabStop, b: &TabStop) -> bool {
    twips(a.position_pt) == twips(b.position_pt)
}

/// The same stop, to the twip.
fn same_stop(a: &TabStop, b: &TabStop) -> bool {
    same_position(a, b) && (a.kind, a.leader) == (b.kind, b.leader)
}

fn is_stop(stop: &&TabStop) -> bool {
    stop.kind != TabKind::Clear
}

fn sort(stops: &mut [TabStop]) {
    crate::sort::by_key(stops, |s| twips(s.position_pt));
}

/// The stops of a level that says `own` over what the levels `below` it give.
/// The most a paragraph can have is [`MAX_TAB_STOPS`]; past it the inherited
/// ones give way.
pub fn over(below: Vec<TabStop>, own: Vec<TabStop>) -> Vec<TabStop> {
    if own.is_empty() {
        return below;
    }
    if below.is_empty() {
        return own;
    }
    let named = own.len();
    let mut out = own;
    let kept = below
        .into_iter()
        .filter(|b| !out[..named].iter().any(|o| same_position(o, b)));
    let kept: Vec<TabStop> = kept.collect();
    out.extend(kept);
    out.truncate(MAX_TAB_STOPS);
    sort(&mut out);
    out
}

/// The stops of a resolved list a reader sees: without the cleared positions.
pub fn shown(stops: &[TabStop]) -> impl Iterator<Item = &TabStop> {
    stops.iter().filter(is_stop)
}

/// What a level has to say itself to show exactly `wanted` where the levels
/// under it give `inherited`: the stops they do not give, and a `Clear` for
/// each of theirs that is not wanted. What it says already (`had`) stands
/// wherever it still holds, a stop that repeats an inherited one and a `Clear`
/// no style needs (it may be a list level's) too, so asking for what is shown
/// changes nothing.
pub fn own_for(wanted: &[TabStop], inherited: &[TabStop], had: &[TabStop]) -> Vec<TabStop> {
    let is_wanted = |s: &TabStop| wanted.iter().filter(is_stop).any(|w| same_position(w, s));
    let mut own: Vec<TabStop> = had
        .iter()
        .filter(|h| match h.kind {
            TabKind::Clear => !is_wanted(h),
            _ => wanted.iter().any(|w| same_stop(w, h)),
        })
        .copied()
        .collect();
    let before = own.len();
    for w in wanted {
        let said = |by: &[TabStop]| by.iter().any(|s| same_stop(s, w));
        if !said(&own) && !said(inherited) {
            own.push(*w);
        }
    }
    for i in shown(inherited) {
        if !is_wanted(i) && !own.iter().any(|o| same_position(o, i)) {
            own.push(TabStop {
                kind: TabKind::Clear,
                leader: TabLeader::None,
                ..*i
            });
        }
    }
    if own.len() > before {
        own.truncate(MAX_TAB_STOPS);
        sort(&mut own);
    }
    own
}

/// The stops `patches` ask for over the `current` ones. Issue #145 — a patch
/// that names no leader keeps the stop's: that of the stop at its position,
/// else (the ruler moved it) that of the stop no patch names any more. A stop
/// put in anew has none.
fn with_leaders(patches: &[TabStopPatch], current: &[TabStop]) -> Vec<TabStop> {
    let at = |p: &TabStopPatch, s: &TabStop| twips(p.position_pt) == twips(s.position_pt);
    let mut moved = shown(current).filter(|s| !patches.iter().any(|p| at(p, s)));
    patches
        .iter()
        .map(|p| {
            let kept = || {
                let there = shown(current).find(|s| at(p, s)).or_else(|| moved.next());
                there.map_or(TabLeader::None, |s| s.leader)
            };
            TabStop {
                position_pt: p.position_pt,
                kind: p.kind,
                leader: match p.kind {
                    TabKind::Clear => TabLeader::None,
                    _ => p.leader.unwrap_or_else(kept),
                },
            }
        })
        .collect()
}

impl StyleCascade<'_> {
    /// Issue #1073 — make `para` show exactly `wanted` through its DIRECT
    /// stops: what its style gives stays the style's.
    fn set_tab_stops(
        &self,
        para: &mut Paragraph,
        style_defaults: &ParaProperties,
        wanted: &[TabStop],
    ) {
        let inherited = self
            .para(style_defaults, para.style_id.as_deref())
            .tab_stops;
        let own = own_for(wanted, &inherited, &para.direct_overrides.tab_stops);
        para.props.tab_stops = over(inherited, own.clone());
        para.direct_overrides.tab_stops = own;
    }
}

impl DocumentTree {
    /// Sprint 11 (#13) — give every paragraph the range spans exactly the tab
    /// stops `stops`, in one step (the ruler's drag is one undo entry). What a
    /// paragraph's style gives stays there: the paragraph stores the stops the
    /// style lacks and a `<w:tab w:val="clear">` for each it is to lose
    /// ([`own_for`]). Empty `stops`: the automatic ones only.
    ///
    /// Issue #145 — a patch without a leader keeps the stop's own, read from
    /// each paragraph itself: a range can hold paragraphs with different ones.
    pub fn set_tab_stops(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        stops: Vec<TabStopPatch>,
    ) -> Self {
        self.try_set_tab_stops(start, end, stops)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #783 — [`Self::set_tab_stops`], `None` when every paragraph of
    /// the range shows exactly these stops already.
    pub fn try_set_tab_stops(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        stops: Vec<TabStopPatch>,
    ) -> Option<Self> {
        let cascade = self.style_cascade();
        self.try_format_range_paragraphs(start, end, |para| {
            let wanted = with_leaders(&stops, &para.props.tab_stops);
            cascade.set_tab_stops(para, &self.style_defaults, &wanted);
        })
    }

    /// Issue #1375 — the tab stops a paragraph in the paragraph style
    /// `style_id` shows, those of the styles beneath it included.
    pub fn tab_stops_of_style(&self, style_id: &str) -> Vec<TabStop> {
        let cascade = self.style_cascade();
        let level = cascade.para(&self.style_defaults, Some(style_id));
        shown(&level.tab_stops).copied().collect()
    }

    /// The stops `def` has to say itself for its paragraphs to show exactly
    /// `stops`, by the rule of a paragraph ([`own_for`]).
    pub(crate) fn own_stops_of_style(
        &self,
        def: &ParagraphStyle,
        stops: &[TabStopPatch],
    ) -> Vec<TabStop> {
        let mut beneath = self.clone();
        let bare = ParagraphStyle {
            para: ParaProperties::default(),
            ..def.clone()
        };
        beneath.styles.insert(def.id.clone(), bare);
        let cascade = beneath.style_cascade();
        let inherited = cascade.para(&self.style_defaults, Some(&def.id)).tab_stops;
        let had = &def.para.tab_stops;
        let wanted = with_leaders(stops, &over(inherited.clone(), had.clone()));
        own_for(&wanted, &inherited, had)
    }

    /// Give the document defaults (`None`) and every style that names no tab
    /// stops those `file` has for it: a session recovered from a build that did
    /// not read them. No command of such a build changed a style's stops, so an
    /// empty list there is one that was not read.
    pub fn complete_style_tab_stops(&mut self, file: impl Fn(Option<&str>) -> Vec<TabStop>) {
        let mut completed = false;
        let mut complete = |stops: &mut Vec<TabStop>, id: Option<&str>| {
            if stops.is_empty() {
                *stops = file(id);
                completed |= !stops.is_empty();
            }
        };
        complete(&mut self.style_defaults.tab_stops, None);
        for (id, style) in &mut self.styles {
            complete(&mut style.para.tab_stops, Some(id));
        }
        if completed {
            *self = std::mem::take(self).with_styles_applied();
        }
    }
}

#[cfg(test)]
#[path = "tab_stops_tests.rs"]
mod tests;
