//! Issue #273 — a content control of a line whose paragraph becomes two, and
//! what comes of it when the two are one again.
//!
//! In a file a control either lies inside ONE paragraph or stands around whole
//! ones. So Enter inside a control of the line does one of two things:
//!
//! - One that may hold paragraphs and is all that is in its paragraph takes the
//!   new one in: it stands around both from now on ([`ready_for_enter`],
//!   [`Lifted`]), and in the line again as soon as they are one paragraph
//!   ([`Paragraph::back_into_line`]).
//! - Any other is in both paragraphs, as two controls ([`part`]). The second
//!   has an id of its own ([`DocumentTree::name_halves`]); the two are one
//!   again when the paragraphs are ([`rejoin`]).
//!
//! Both ways back give the bytes that were there before the Enter: a rejected
//! change must. A file does not say that a control stood in the line; two
//! halves it knows again by their ids ([`cc::is_half_of`]).

use std::collections::HashSet;

use crate::content_control::{self as cc, Another, ContentControl, pairs};
use crate::{
    BodyFragment, BodyPassthrough, DocumentTree, MarkerRole, Paragraph, SourceMarker, SourceMarkup,
};

/// A control's marker id is the place of its opener in the part it was read
/// from, far below these two.
///
/// This one says that the control around the paragraphs stood in the line.
const LIFTED: u32 = 1 << 31;
/// And this one that an Enter cut the control: all its pieces have one id.
const PIECE: u32 = 1 << 30;

/// What a split does to the controls of the line that it cuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ControlCut {
    /// The two halves come together again, perhaps with something between
    /// them that the control then holds too: it begins in the first and ends
    /// in the second.
    Open,
    /// The halves go their own ways: each has whole controls.
    Closed,
    /// As [`Self::Closed`], and an empty control at the caret goes along with
    /// it into the second one.
    Enter,
    /// The first half is thrown away: what stands at the cut is in the second.
    Rest,
}

fn piece_id(id: u32, open_xml: &[u8]) -> u32 {
    if id & PIECE != 0 {
        return id;
    }
    /* The place alone may be that of a control of another part. */
    PIECE | (cc::hash(open_xml) as u32 ^ id) & (PIECE - 1)
}

/// The markers of a paragraph cut at byte `at`: those of `[0, at)` and those
/// of the rest, its offsets counted from `at`. What stands at `at` stays with
/// the first half, but for the element of a break (its character goes down)
/// and, unless the halves stay open, a control that begins there and
/// everything in it ([`ControlCut::Rest`] keeps all of it but the ends of
/// controls that began above).
pub(crate) fn part(
    markers: &[SourceMarker],
    at: u32,
    cut: ControlCut,
) -> (Vec<SourceMarker>, Vec<SourceMarker>) {
    let controls = match cut {
        ControlCut::Open => Vec::new(),
        _ => pairs(markers),
    };
    let place = |i: usize| markers[i].at;
    let begins_here = controls
        .iter()
        .filter(|&&(o, c)| place(o) == at && (place(c) > at || cut == ControlCut::Enter))
        .map(|&(o, _)| o)
        .min();
    let from_above = controls.iter().filter(|&&(o, _)| place(o) < at);
    let ends_here: HashSet<usize> = from_above
        .filter(|&&(_, c)| place(c) == at)
        .map(|&(_, c)| c)
        .collect();
    let goes_down = |i: usize| {
        let here = || match cut {
            ControlCut::Rest => !ends_here.contains(&i),
            _ => {
                markers[i].role == MarkerRole::Break || begins_here.is_some_and(|first| i >= first)
            }
        };
        place(i) > at || place(i) == at && here()
    };
    let mut in_two: Vec<(usize, usize)> = controls
        .into_iter()
        .filter(|&(o, c)| place(o) < at && at < place(c))
        .collect();
    crate::sort::natural(&mut in_two);
    let piece = |o: usize| match &markers[o].role {
        MarkerRole::Open { id, close_xml } => (piece_id(*id, &markers[o].xml), close_xml),
        _ => unreachable!("a pair begins with an opener"),
    };

    let (mut up, mut down) = (Vec::new(), Vec::new());
    for &(o, c) in &in_two {
        let (id, close_xml) = piece(o);
        down.push(SourceMarker {
            at: 0,
            xml: markers[o].xml.clone(),
            role: MarkerRole::Open {
                id,
                close_xml: close_xml.clone(),
            },
            opens_before: markers[c].closes_after,
            placeholder: markers[o].placeholder.clone(),
            ..SourceMarker::default()
        });
    }
    for (i, mk) in markers.iter().enumerate() {
        let mut mk = mk.clone();
        if let Some(&(o, _)) = in_two.iter().find(|&&(o, c)| i == o || i == c) {
            let new = piece(o).0;
            if let MarkerRole::Open { id, .. } | MarkerRole::Close { id } = &mut mk.role {
                *id = new;
            }
        }
        if goes_down(i) {
            mk.at -= at;
            down.push(mk);
        } else {
            up.push(mk);
        }
    }
    for &(o, _) in in_two.iter().rev() {
        let (id, close_xml) = piece(o);
        up.push(SourceMarker {
            at,
            xml: close_xml.clone(),
            role: MarkerRole::Close { id },
            closes_after: markers[o].opens_before,
            ..SourceMarker::default()
        });
    }
    (up, down)
}

/// `markers` are those of two paragraphs that became one, the second one's
/// from index `second` on: where they meet, byte `at`, the pieces of a control
/// are one again.
pub(crate) fn rejoin(markers: &mut Vec<SourceMarker>, second: usize, at: u32) {
    let mut whole = pairs(markers);
    let here = |i: usize| markers[i].at == at;
    /* The outer ones first: they come in the order of their ends. */
    let above = whole.iter().rev().filter(|p| p.1 < second && here(p.1));
    let above: Vec<_> = above.copied().collect();
    let begins = (second..markers.len()).take_while(|&i| here(i));
    let mut below: Vec<_> = begins
        .filter_map(|i| whole.iter().copied().find(|p| p.0 == i))
        .collect();
    let mut gone: Vec<usize> = Vec::new();
    let mut ends: Vec<(usize, u32)> = Vec::new();
    for a in above {
        let half = below.iter().position(|&b| {
            let (from, to) = (a.0, b.1);
            let crosses = |&&(s, e): &&(usize, usize)| {
                s < from && from < e && e < to || from < s && s < to && to < e
            };
            let mut others = whole.iter().filter(|&&p| p != a && p != b);
            are_pieces(&markers[a.0], &markers[b.0]) && !others.any(|p| crosses(&p))
        });
        let Some(b) = half.map(|i| below.remove(i)) else {
            continue;
        };
        whole.retain(|&p| p != a && p != b);
        whole.push((a.0, b.1));
        gone.extend([a.1, b.0]);
        if let MarkerRole::Open { id, .. } = markers[a.0].role {
            ends.push((b.1, id));
        }
    }
    for (i, id) in ends {
        markers[i].role = MarkerRole::Close { id };
    }
    let mut i = 0;
    markers.retain(|_| {
        i += 1;
        !gone.contains(&(i - 1))
    });
}

/// Whether the openers `first` and `second` are of two pieces of one control:
/// of this session's, or of a file that was saved in between.
fn are_pieces(first: &SourceMarker, second: &SourceMarker) -> bool {
    match (&first.role, &second.role) {
        (MarkerRole::Open { id: a, .. }, MarkerRole::Open { id: b, .. }) => {
            a == b && a & PIECE != 0 || cc::is_half_of(&first.xml, &second.xml)
        }
        _ => false,
    }
}

impl Paragraph {
    /// The control `id`, which begins at byte `at`, begins with an empty piece
    /// there: it takes in what is put in at `at`, and the rest of the control
    /// takes that in ([`Self::join_pieces`]).
    pub(crate) fn begin_with_a_piece(&mut self, id: u32, at: u32) {
        let Some(m) = self.source_markup.as_deref_mut() else {
            return;
        };
        let opens =
            |mk: &SourceMarker| matches!(mk.role, MarkerRole::Open { id: i, .. } if i == id);
        let mut found = pairs(&m.markers).into_iter();
        let Some((o, c)) = found.find(|&(o, _)| opens(&m.markers[o])) else {
            return;
        };
        if m.markers[o].at != at || m.markers[c].at == at {
            return;
        }
        let piece = piece_id(id, &m.markers[o].xml);
        for i in [o, c] {
            if let MarkerRole::Open { id, .. } | MarkerRole::Close { id } = &mut m.markers[i].role {
                *id = piece;
            }
        }
        let opener = m.markers[o].clone();
        let closer = SourceMarker {
            at,
            xml: m.markers[c].xml.clone(),
            role: MarkerRole::Close { id: piece },
            ..SourceMarker::default()
        };
        m.markers.splice(o..o, [opener, closer]);
    }

    /// Two pieces of a control that meet at byte `at` are one again.
    pub(crate) fn join_pieces(&mut self, at: u32) {
        let Some(m) = self.source_markup.as_deref_mut() else {
            return;
        };
        let meet = |two: &[SourceMarker]| match (&two[0].role, &two[1].role) {
            (MarkerRole::Close { id: a }, MarkerRole::Open { id: b, .. }) => {
                a == b && a & PIECE != 0 && two.iter().all(|mk| mk.at == at)
            }
            _ => false,
        };
        if let Some(i) = m.markers.windows(2).position(meet) {
            rejoin(&mut m.markers, i + 1, at);
        }
    }
}

/// Controls taken out of a line, to stand around its paragraphs: outer ones
/// first.
#[derive(Default)]
pub(crate) struct Lifted(Vec<(SourceMarker, u32, Vec<u8>)>);

/// `p` as Enter at byte `at` finds it. A temporary control the caret is in is
/// gone (its first edit removes it), and the controls that are all the
/// paragraph holds are out of the line. `None`: neither is there.
pub(crate) fn ready_for_enter(p: &Paragraph, at: u32) -> Option<(Paragraph, Lifted)> {
    let len = p.text.len() as u32;
    let markup = p.source_markup.as_deref()?;
    if markup.text_len != len || pairs(&markup.markers).is_empty() {
        return None;
    }
    let mut markers = markup.markers.clone();
    let mut lifted = Lifted::default();
    /* The caret in front of all the text is in front of the control too: it
    goes down whole. */
    let alone = |markers: &[SourceMarker], (o, c): (usize, usize)| {
        let slots = |mk: &SourceMarker| mk.closes_after == 0 && mk.opens_before == 0;
        (at > 0 || len == 0)
            && (markers[o].at, markers[c].at) == (0, len)
            && (o, c + 1) == (0, markers.len())
            && slots(&markers[o])
            && slots(&markers[c])
    };
    loop {
        let found = pairs(&markers).into_iter().find_map(|(o, c)| {
            let around = alone(&markers, (o, c));
            let cut = markers[o].at < at && at < markers[c].at;
            let control = (around || cut).then(|| ContentControl::parse(&markers[o].xml))??;
            let goes = cut && control.temporary;
            (goes || around && control.holds_blocks()).then_some((o, c, control.temporary))
        });
        let Some((o, c, temporary)) = found else {
            break;
        };
        let closer = markers.remove(c);
        let opener = markers.remove(o);
        if let (false, MarkerRole::Open { id, .. }) = (temporary, &opener.role) {
            let id = id | LIFTED;
            lifted.0.push((opener, id, closer.xml));
        }
    }
    if markers.len() == markup.markers.len() {
        return None;
    }
    let mut out = p.clone();
    if let Some(m) = out.source_markup.as_deref_mut() {
        m.markers = markers;
    }
    Some((out, lifted))
}

impl Lifted {
    /// The controls begin with `first` and end with `last`.
    pub(crate) fn stand_around(&self, first: &mut Paragraph, last: &mut Paragraph) {
        if self.0.is_empty() {
            return;
        }
        let ends = last.body_xml.get_or_insert_default();
        for (_, id, _) in &self.0 {
            ends.after.insert(0, BodyFragment::Close { id: *id });
        }
        let begins = first.body_xml.get_or_insert_default();
        for (opener, id, close_xml) in &self.0 {
            begins.before.push(BodyFragment::Open {
                id: *id,
                open_xml: opener.xml.clone(),
                close_xml: close_xml.clone(),
            });
            begins.set_placeholder(*id, opener.placeholder.clone());
        }
    }
}

impl Paragraph {
    /// A control that stood in the line before an Enter and holds this
    /// paragraph alone again stands in the line again.
    pub(crate) fn back_into_line(&mut self) {
        let len = self.text.len() as u32;
        loop {
            let Some(around) = self.body_xml.as_deref() else {
                return;
            };
            let id = match (around.before.last(), around.after.first()) {
                (Some(BodyFragment::Open { id, .. }), Some(BodyFragment::Close { id: end }))
                    if id == end && id & LIFTED != 0 =>
                {
                    *id
                }
                _ => return,
            };
            let markup = self.source_markup.get_or_insert_with(|| {
                Box::new(SourceMarkup {
                    text_len: len,
                    ..SourceMarkup::default()
                })
            });
            if markup.text_len != len {
                return;
            }
            let Some(around) = self.body_xml.as_deref_mut() else {
                return;
            };
            let Some(BodyFragment::Open {
                open_xml,
                close_xml,
                ..
            }) = around.before.pop()
            else {
                return;
            };
            around.after.remove(0);
            let placeholder = around.placeholder_of(id).map(str::to_owned);
            around.set_placeholder(id, None);
            let id = id & !LIFTED;
            markup.markers.insert(
                0,
                SourceMarker {
                    at: 0,
                    xml: open_xml,
                    role: MarkerRole::Open {
                        id,
                        close_xml: close_xml.clone(),
                    },
                    placeholder,
                    ..SourceMarker::default()
                },
            );
            markup.markers.push(SourceMarker {
                at: len,
                xml: close_xml,
                role: MarkerRole::Close { id },
                ..SourceMarker::default()
            });
            if self
                .body_xml
                .as_deref()
                .is_some_and(BodyPassthrough::is_empty)
            {
                self.body_xml = None;
            }
        }
    }
}

impl DocumentTree {
    /// The ids of the content controls of this tree.
    pub(crate) fn control_ids(&self) -> HashSet<i64> {
        let controls = self.content_controls();
        controls.into_iter().filter_map(|c| c.control.id).collect()
    }

    /// `second` is the second half of `first`'s paragraph: the controls that
    /// are in both have become two, and the second one gets its own id.
    pub(crate) fn name_halves(&self, first: &Paragraph, second: &mut Paragraph) {
        let piece = |mk: &SourceMarker| match mk.role {
            MarkerRole::Open { id, .. } if id & PIECE != 0 => Some(id),
            _ => None,
        };
        let markers = |p: &Paragraph| p.source_markup.as_deref().map(|m| m.markers.clone());
        let above: Vec<u32> = markers(first).iter().flatten().filter_map(piece).collect();
        if above.is_empty() {
            return;
        }
        let mut taken = self.control_ids();
        let Some(markup) = second.source_markup.as_deref_mut() else {
            return;
        };
        for mk in &mut markup.markers {
            if piece(mk).is_some_and(|id| above.contains(&id))
                && let Some(xml) = cc::as_another(&mk.xml, Another::Half, &mut taken)
            {
                mk.xml = xml;
            }
        }
    }
}

#[cfg(test)]
#[path = "control_split_tests.rs"]
mod tests;
