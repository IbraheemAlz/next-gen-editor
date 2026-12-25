//! Issue #1227 — Left and Right along a line that is read both ways.
//!
//! Where Arabic text meets a number or a Latin word, two stretches of the
//! line stand edge to edge. The ONE place on the page between them is two
//! places of the text (where the word ends and where the number ends), and
//! each of those stands at two places on the page. A step to "the nearest
//! place on that side" therefore passes over some letters for ever and comes
//! back to others. So such a line is walked by its [`stops`]: every place on
//! the page once and, with it, every place of the text once.
//!
//! What a place between two stretches stands for: as long as only one of the
//! two is free, that one (another place has the other). Where both are, the
//! end of the stretch that is read the way of the paragraph: beside `25` in an
//! Arabic line the caret is in front of the number on its right side and
//! behind it on its left side, the Arabic letter typed there stands at the
//! caret, and Shift takes the number as a whole.
//!
//! A line read the way of its paragraph has one place for each place of its
//! text; `Engine::visual_step_arrow` goes along it slot by slot.
//!
//! What has no width (a direction mark, a soft hyphen) leaves two places of the
//! text at one place on the page. The caret there is behind it, whichever side
//! it comes from ([`last_there`]). A letter always has a width, the alef of لا
//! too (`grapheme_slots::share_widths`).

use super::{
    BridgeLogicalPos, CaretAffinity, CaretSlot, LineGeom, LineHint, RunGeom, line_holding,
    nearest_slot_by_x, slot_x_for_byte_with_affinity,
};

/// Places of the caret nearer to each other than this are one (device px).
const ONE_PLACE: f32 = 0.5;

/// A place on a line where the caret stops.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stop {
    pub(super) x: f32,
    pub(super) byte: u32,
    /// The text of the line ends there.
    closes: bool,
}

/// Where a press leads.
#[derive(Debug, PartialEq)]
pub(super) enum Step {
    /// To a place of this paragraph. `None`: its byte stands at one place of
    /// the line only.
    To(BridgeLogicalPos, Option<CaretAffinity>, LineHint),
    /// Out of the paragraph: a step in the text goes on from here, its end or
    /// its start.
    Leaves(BridgeLogicalPos),
}

/// Runs side by side that are read the same way, one going on where the other
/// stops.
struct Stretch {
    rtl: bool,
    /// Its places from left to right.
    slots: Vec<CaretSlot>,
    left: Edge,
    right: Edge,
}

/// One side of a stretch: the seam of the line's text it is (the first is
/// where the line starts), and its byte there, `None` where the caret cannot
/// stand.
#[derive(Clone, Copy)]
struct Edge {
    seam: usize,
    byte: Option<u32>,
}

/// Whether all of `line` is read the way of its paragraph.
fn reads_on(line: &LineGeom) -> bool {
    line.runs.iter().all(|r| r.rtl == line.rtl)
        && line.runs.windows(2).all(|w| match line.rtl {
            false => w[0].src_end <= w[1].src_start,
            true => w[1].src_end <= w[0].src_start,
        })
}

/// The places of one run from left to right, each byte once: at the side of
/// its character the text comes from.
fn left_to_right(run: &RunGeom) -> Vec<CaretSlot> {
    let mut slots = run.slots.clone();
    if run.rtl {
        slots.reverse();
    }
    engine::sort::by_key(&mut slots, |s| s.byte);
    slots.dedup_by_key(|s| s.byte);
    if run.rtl {
        slots.reverse();
    }
    slots
}

fn stretches(runs: &[RunGeom]) -> Vec<Stretch> {
    let mut in_text: Vec<usize> = (0..runs.len()).collect();
    /* The code of a field, shown in several runs, is one thing to the caret:
    the first of them holds all of its text, the others stand at its end, and
    only the last one has a place there. */
    let holds_text = |r: &RunGeom| r.src_start < r.src_end;
    engine::sort::by_key(&mut in_text, |&i| {
        let r = &runs[i];
        (r.src_start, holds_text(r), !r.slots.is_empty())
    });
    let mut place = vec![0; runs.len()];
    for (at, &i) in in_text.iter().enumerate() {
        place[i] = at;
    }
    let mut all: Vec<Stretch> = Vec::new();
    for (run, at) in runs.iter().zip(place) {
        let start = Edge {
            seam: at,
            byte: holds_text(run).then_some(run.src_start),
        };
        let end = Edge {
            seam: at + 1,
            byte: Some(run.src_end),
        };
        let (left, right) = if run.rtl { (end, start) } else { (start, end) };
        let slots = left_to_right(run);
        match all.last_mut() {
            Some(last) if last.rtl == run.rtl && last.right.seam == left.seam => {
                let seen = last.slots.last().map(|s| s.byte);
                let new = slots.into_iter().skip_while(|s| Some(s.byte) == seen);
                last.slots.extend(new);
                last.right = right;
            }
            _ => all.push(Stretch {
                rtl: run.rtl,
                slots,
                left,
                right,
            }),
        }
    }
    all
}

/// What the edge of a stretch says about the place it stands at.
#[derive(Clone, Copy)]
struct Claim {
    seam: usize,
    rtl: bool,
    slot: CaretSlot,
}

impl Stretch {
    fn claims(&self) -> [Option<Claim>; 2] {
        let claim = |edge: Edge, slot: Option<&CaretSlot>| {
            /* A seam inside one character is no place of the caret. */
            let slot = slot.copied().filter(|s| Some(s.byte) == edge.byte)?;
            Some(Claim {
                seam: edge.seam,
                rtl: self.rtl,
                slot,
            })
        };
        [
            claim(self.left, self.slots.first()),
            claim(self.right, self.slots.last()),
        ]
    }
}

/// The places of `line` from left to right (see the head of this module).
pub(super) fn stops(line: &LineGeom) -> Vec<Stop> {
    let all = stretches(&line.runs);
    /* The places between the stretches, and in front of and behind them. */
    let claims: Vec<[Option<Claim>; 2]> = all.iter().map(Stretch::claims).collect();
    let places: Vec<[Option<Claim>; 2]> = (0..=all.len())
        .map(|p| {
            [
                p.checked_sub(1).and_then(|left| claims[left][1]),
                claims.get(p).and_then(|right| right[0]),
            ]
        })
        .collect();
    let chosen = choose(&places, line.runs.len() + 1, line.rtl);
    let stop = |slot: CaretSlot, closes: bool| Stop {
        x: slot.x,
        byte: slot.byte,
        closes,
    };
    let at_place = |p: usize| chosen[p].map(|c| stop(c.slot, c.seam == line.runs.len()));
    let mut out: Vec<Stop> = Vec::new();
    for (i, stretch) in all.iter().enumerate() {
        out.extend(at_place(i));
        /* What stands at the very place of an edge (one side of a character
        without a width) is no place of its own. */
        let edges = claims[i].iter().flatten().map(|c| c.slot.x);
        let edges: Vec<f32> = edges.collect();
        let inner = stretch.slots.iter();
        let inner = inner.filter(|s| edges.iter().all(|x| (s.x - x).abs() > ONE_PLACE));
        let mut places: Vec<Stop> = Vec::new();
        for &slot in inner {
            match places.last_mut() {
                Some(last) if slot.x - last.x <= ONE_PLACE => {
                    if slot.byte > last.byte {
                        *last = stop(slot, false);
                    }
                }
                _ => places.push(stop(slot, false)),
            }
        }
        out.extend(places);
    }
    if !all.is_empty() {
        out.extend(at_place(all.len()));
    }
    /* A stretch without a width (a floating object between two numbers) leaves
    two of them at one place: the later one of the text ([`last_there`]). */
    out.dedup_by(|next, kept| {
        let same = (next.x - kept.x).abs() <= ONE_PLACE;
        if same && next.byte > kept.byte {
            *kept = *next;
        }
        same
    });
    out
}

/// One claim for each place, and no seam at two of them.
struct Choice<'a> {
    places: &'a [[Option<Claim>; 2]],
    /// The places each seam stands at: two at most.
    stands: Vec<[Option<usize>; 2]>,
    taken: Vec<bool>,
    chosen: Vec<Option<Claim>>,
}

impl Choice<'_> {
    fn free(&self, place: usize) -> Option<Claim> {
        let claims = self.places[place].iter().flatten();
        claims.copied().find(|c| !self.taken[c.seam])
    }

    /// `place` is `claim`'s. The other place of that seam is left with its
    /// other claim, and so on.
    fn settle(&mut self, place: usize, claim: Claim) {
        let mut next = Some((place, claim));
        while let Some((p, claim)) = next.take() {
            self.chosen[p] = Some(claim);
            self.taken[claim.seam] = true;
            let other = self.stands[claim.seam].into_iter().flatten();
            next = other
                .filter(|&q| q != p && self.chosen[q].is_none())
                .find_map(|q| Some((q, self.free(q)?)));
        }
    }
}

/// Which of its two claims a place gets, if this rule says so.
type Rule<'a> = &'a dyn Fn(&[Option<Claim>; 2]) -> Option<Claim>;

fn choose(places: &[[Option<Claim>; 2]], seams: usize, rtl: bool) -> Vec<Option<Claim>> {
    let mut stands = vec![[None; 2]; seams];
    for (p, claims) in places.iter().enumerate() {
        for claim in claims.iter().flatten() {
            let at = &mut stands[claim.seam];
            at[usize::from(at[0].is_some())] = Some(p);
        }
    }
    let mut choice = Choice {
        places,
        stands,
        taken: vec![false; seams],
        chosen: vec![None; places.len()],
    };
    let only = |claims: &[Option<Claim>; 2]| match claims {
        [Some(one), None] | [None, Some(one)] => Some(*one),
        _ => None,
    };
    let as_the_paragraph = |claims: &[Option<Claim>; 2]| match claims {
        [Some(a), Some(b)] if a.rtl != b.rtl => Some(if a.rtl == rtl { *a } else { *b }),
        _ => None,
    };
    let any = |claims: &[Option<Claim>; 2]| claims.iter().flatten().next().copied();
    let rules: [Rule<'_>; 3] = [&only, &as_the_paragraph, &any];
    for rule in rules {
        for (p, claims) in places.iter().enumerate() {
            if choice.chosen[p].is_some() {
                continue;
            }
            let Some(claim) = rule(claims) else { continue };
            let free = match choice.taken[claim.seam] {
                true => choice.free(p),
                false => Some(claim),
            };
            /* `25` marked as Arabic beside an unmarked `abc`: the page has
            more places than the text, one of these stands twice. */
            choice.settle(p, free.unwrap_or(claim));
        }
    }
    choice.chosen
}

/// The stops of the `i`-th of a paragraph's lines. Where the next one goes on
/// with the very same place of the text (no break somebody typed stands
/// between them), that place belongs to the next one.
fn stops_of(lines: &[&LineGeom], i: usize) -> Vec<Stop> {
    let line = lines[i];
    let mut all = stops(line);
    let goes_on = |s: &Stop| s.closes && lines.get(i + 1).is_some_and(|n| n.start_byte == s.byte);
    if all.len() > 1 {
        let last = if line.rtl { 0 } else { all.len() - 1 };
        if goes_on(&all[last]) {
            all.remove(last);
        }
    }
    all
}

/// The first of `stops` a step meets, coming from `x`.
fn beyond(stops: &[Stop], x: f32, going_right: bool) -> Option<Stop> {
    let past = |s: &&Stop| match going_right {
        true => s.x > x + ONE_PLACE,
        false => s.x < x - ONE_PLACE,
    };
    match going_right {
        true => stops.iter().find(past),
        false => stops.iter().rev().find(past),
    }
    .copied()
}

/// Where the caret goes for a pointer at `x` over `line`, and for a step up or
/// down to it: the nearest of its [`stops`], and the side it is drawn at.
/// Where two stretches meet, one place on the page is two of the text, and the
/// nearest SLOT may be the one whose caret stands at the far end of the number:
/// a click right of `25` in an Arabic line showed the caret left of it, and a
/// drag over the number began and ended at one place. `None`: an empty line.
pub(super) fn nearest(line: &LineGeom, x: f32) -> Option<(u32, CaretAffinity)> {
    if reads_on(line) {
        let slot = nearest_slot_by_x(&line.slots, x)?;
        return Some((last_there(line, *slot), CaretAffinity::default()));
    }
    let off = |s: &Stop| (s.x - x).abs();
    let stop = stops(line)
        .into_iter()
        .min_by(|a, b| off(a).total_cmp(&off(b)))?;
    let side = affinity_at(line, stop.byte, stop.x);
    Some((stop.byte, side.unwrap_or_default()))
}

/// The last place of the text that stands where `slot` does, in its run.
pub(super) fn last_there(line: &LineGeom, slot: CaretSlot) -> u32 {
    let there = |s: &&CaretSlot| (s.x - slot.x).abs() <= ONE_PLACE;
    let holds = |r: &&RunGeom| r.slots.iter().filter(there).any(|s| s.byte == slot.byte);
    let run = line.runs.iter().find(holds).filter(|r| !r.object);
    let bytes = run.and_then(|r| r.slots.iter().filter(there).map(|s| s.byte).max());
    bytes.unwrap_or(slot.byte)
}

/// Which of its two places on `line` a byte is drawn at `x` with; `None` when
/// it has one.
pub(super) fn affinity_at(line: &LineGeom, byte: u32, x: f32) -> Option<CaretAffinity> {
    let left = slot_x_for_byte_with_affinity(line, byte, CaretAffinity::LeadingX);
    let right = slot_x_for_byte_with_affinity(line, byte, CaretAffinity::TrailingX);
    (right - left > ONE_PLACE).then_some(match x - left <= right - x {
        true => CaretAffinity::LeadingX,
        false => CaretAffinity::TrailingX,
    })
}

/// Which of its places `at` is drawn at where the caret is drawn for `stop`
/// (with the affinity and on the line it says); `None`: at none.
pub(super) fn drawn_there(
    geom: &[LineGeom],
    (stop, affinity, hint): (&BridgeLogicalPos, CaretAffinity, LineHint),
    at: &BridgeLogicalPos,
) -> Option<Option<CaretAffinity>> {
    let line = line_holding(geom, stop, hint)?;
    if !std::ptr::eq(line, line_holding(geom, at, hint)?) {
        return None;
    }
    let x = slot_x_for_byte_with_affinity(line, stop.offset, affinity);
    let its = affinity_at(line, at.offset, x);
    let there = slot_x_for_byte_with_affinity(line, at.offset, its.unwrap_or_default());
    ((there - x).abs() <= ONE_PLACE).then_some(its)
}

/// The step to `stop` of `lines[i]`.
fn to(lines: &[&LineGeom], i: usize, stop: Stop) -> Step {
    let line = lines[i];
    /* The end of the text of a line inside of it: the caret stays on it. */
    let hint = match stop.closes && i + 1 < lines.len() {
        true => LineHint::for_line(line, stop.byte),
        false => LineHint::Following,
    };
    Step::To(
        BridgeLogicalPos {
            path: line.path.clone(),
            offset: stop.byte,
        },
        affinity_at(line, stop.byte, stop.x),
        hint,
    )
}

/// The lines of the paragraph `caret` is in, and which one it is drawn on.
fn paragraph<'g>(
    geom: &'g [LineGeom],
    caret: &BridgeLogicalPos,
    hint: LineHint,
) -> Option<(Vec<&'g LineGeom>, usize)> {
    let here = line_holding(geom, caret, hint)?;
    let lines: Vec<&LineGeom> = geom.iter().filter(|l| l.path == caret.path).collect();
    let i = lines.iter().position(|l| std::ptr::eq(*l, here))?;
    Some((lines, i))
}

/// A press of Left or Right from `caret`, drawn where `affinity` and `hint`
/// say. `None`: neither its line nor one beside it is read both ways.
pub(super) fn step(
    geom: &[LineGeom],
    caret: &BridgeLogicalPos,
    affinity: CaretAffinity,
    hint: LineHint,
    going_right: bool,
) -> Option<Step> {
    let (lines, i) = paragraph(geom, caret, hint)?;
    let near = &lines[i.saturating_sub(1)..(i + 2).min(lines.len())];
    if near.iter().all(|l| reads_on(l)) {
        return None;
    }
    let here = lines[i];
    let x = slot_x_for_byte_with_affinity(here, caret.offset, affinity);
    if let Some(stop) = beyond(&stops_of(&lines, i), x, going_right) {
        return Some(to(&lines, i, stop));
    }
    let forward = going_right != here.rtl;
    let next = match forward {
        true => Some(i + 1).filter(|&j| j < lines.len()),
        false => i.checked_sub(1),
    };
    let place = |offset: u32| BridgeLogicalPos {
        path: caret.path.clone(),
        offset,
    };
    let Some(j) = next else {
        return Some(Step::Leaves(place(match forward {
            true => here.end_byte,
            false => here.start_byte,
        })));
    };
    let stops = stops_of(&lines, j);
    let comes_in = entry(&stops, going_right);
    /* A caret kept at the end of its line stands where the next one starts. */
    let stop = match comes_in {
        Some(s) if s.byte == caret.offset => beyond(&stops, s.x, going_right).or(comes_in),
        _ => comes_in,
    };
    Some(match stop {
        Some(stop) => to(&lines, j, stop),
        None => Step::To(place(lines[j].start_byte), None, LineHint::Following),
    })
}

/// A press while `start..end`, one thing to the caret (a placeholder, a check
/// box), is selected: the first stop behind it on that side. In a line read
/// against it neither of its ends has to be there, and a step to one of them
/// led straight back into it. `None`: the end the paragraph is read towards is.
pub(super) fn out_of(
    geom: &[LineGeom],
    (start, end): (&BridgeLogicalPos, &BridgeLogicalPos),
    going_right: bool,
) -> Option<Step> {
    let rtl = line_holding(geom, start, LineHint::Following)?.rtl;
    let (lines, i) = match going_right != rtl {
        true => paragraph(geom, end, LineHint::Preceding)?,
        false => paragraph(geom, start, LineHint::Following)?,
    };
    if start.path != end.path || reads_on(lines[i]) {
        return None;
    }
    let its_runs = lines[i]
        .runs
        .iter()
        .filter(|r| r.src_start < end.offset && start.offset < r.src_end);
    let its_places = its_runs
        .flat_map(|r| &r.slots)
        .filter(|s| (start.offset..=end.offset).contains(&s.byte))
        .map(|s| s.x);
    let edge = match going_right {
        true => its_places.reduce(f32::max)?,
        false => its_places.reduce(f32::min)?,
    };
    let there = |s: &Stop| (s.x - edge).abs() <= ONE_PLACE;
    let stop = stops(lines[i]).into_iter().find(there)?;
    let mut led = to(&lines, i, stop);
    /* It goes on in another line. */
    for _ in 0..=lines.len() {
        match &led {
            Step::To(at, affinity, hint) if start.offset < at.offset && at.offset < end.offset => {
                led = step(geom, at, affinity.unwrap_or_default(), *hint, going_right)?;
            }
            _ => return Some(led),
        }
    }
    None
}

/// The stop a step that goes on to the right, or to the left, meets first.
fn entry(stops: &[Stop], going_right: bool) -> Option<Stop> {
    match going_right {
        true => stops.first(),
        false => stops.last(),
    }
    .copied()
}

/// Where a step that came into a paragraph at `pos`, its start or its `end`,
/// puts the caret: at the side of the line the text begins or ends at. `None`:
/// that is where `pos` stands anyway.
pub(super) fn come_in(geom: &[LineGeom], pos: &BridgeLogicalPos, end: bool) -> Option<Step> {
    let hint = if end {
        LineHint::Preceding
    } else {
        LineHint::Following
    };
    let (lines, i) = paragraph(geom, pos, hint)?;
    if reads_on(lines[i]) {
        return None;
    }
    let stop = entry(&stops_of(&lines, i), end == lines[i].rtl)?;
    Some(to(&lines, i, stop))
}

/// The stop at `x` of `line`, where it is read both ways.
pub(super) fn stop_at(
    line: &LineGeom,
    x: f32,
) -> Option<(BridgeLogicalPos, Option<CaretAffinity>)> {
    if reads_on(line) {
        return None;
    }
    let mut stops = stops(line).into_iter();
    let stop = stops.find(|s| (s.x - x).abs() <= ONE_PLACE)?;
    let pos = BridgeLogicalPos {
        path: line.path.clone(),
        offset: stop.byte,
    };
    Some((pos, affinity_at(line, stop.byte, stop.x)))
}

/// The way the objects of a line are read. A picture, a formula or a note
/// mark has no letters of its own: it stands in the text beside it, or, where
/// that does not say, in its paragraph.
pub(super) fn turn_objects(runs: &mut [RunGeom], rtl: bool) {
    for i in 0..runs.len() {
        if !runs[i].object {
            continue;
        }
        let (start, end) = (runs[i].src_start, runs[i].src_end);
        let left = i.checked_sub(1).map(|l| &runs[l]);
        let right = runs.get(i + 1);
        /* The run in front of it in the text ends where it starts, the one
        behind it starts where it ends. */
        let in_front = |run: Option<&RunGeom>, way: bool| {
            run.is_some_and(|r| r.rtl == way && r.src_end == start)
        };
        let behind = |run: Option<&RunGeom>, way: bool| {
            run.is_some_and(|r| r.rtl == way && r.src_start == end)
        };
        let to_the_right = u8::from(in_front(left, false)) + u8::from(behind(right, false));
        let to_the_left = u8::from(in_front(right, true)) + u8::from(behind(left, true));
        let way = match to_the_left == to_the_right {
            true => rtl,
            false => to_the_left > to_the_right,
        };
        let run = &mut runs[i];
        if way != run.rtl
            && let [a, b] = run.slots.as_mut_slice()
        {
            std::mem::swap(&mut a.byte, &mut b.byte);
            run.rtl = way;
        }
    }
}
