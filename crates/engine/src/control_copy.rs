//! Issue #1088 — content controls that are copied and moved.
//!
//! A copy brings what a cut of the same selection would take away
//! ([`cc::drop_covered_wrappers`]): a control the selection reaches past on
//! one side at least, and one whose prompt or box is all of the selection. Of
//! any other control the text is copied, as in Word. A control around rows or
//! cells of a table is copied as what is in them.
//!
//! In a slice a control has the shape it has in a document, the ends of it on
//! the paragraph or on the first and the last block it is around. Both ends
//! are in the slice, or none.

use crate::content_control::{self as cc, is_control, pairs, wrapper_pairs};
use crate::{
    Block, BlockPath, BodyFragment, BodyPassthrough, DocumentTree, MarkerRole, Paragraph,
    SourceMarker, SourceMarkup, comment_copy,
};
use std::collections::HashSet;

/// The controls of the line of `p` that lie in `lo..hi`, the small texts over
/// its words there (issue #1189), what its line breaks there clear (issue #1352)
/// and the names of comments there (issue #1277), for the paragraph that is cut
/// out there.
pub(crate) fn of_the_line(p: &Paragraph, (lo, hi): (u32, u32)) -> Option<Box<SourceMarkup>> {
    let markup = p.source_markup.as_deref()?;
    if markup.markers.is_empty() || !markup.offsets_valid(p.text.len()) {
        return None;
    }
    let (lo, hi) = (p.snap_offset(lo), p.snap_offset(hi));
    let all = &markup.markers;
    let inside = |&(o, c): &(usize, usize)| {
        let travels = is_control(&all[o].xml) || all[o].begins_a_guide();
        travels && lo <= all[o].at && all[c].at <= hi
    };
    let kept: HashSet<usize> = wrapper_pairs(all)
        .into_iter()
        .filter(inside)
        .flat_map(|(o, c)| [o, c])
        .collect();
    let clears = |mk: &SourceMarker| lo <= mk.at && mk.at < hi && p.cleared_by(mk).is_some();
    let names = |mk: &SourceMarker| comment_copy::is_name(mk) && lo <= mk.at && mk.at <= hi;
    let markers = all.iter().enumerate();
    let markers = markers.filter(|(i, mk)| kept.contains(i) || clears(mk) || names(mk));
    with_markers(
        markers
            .map(|(_, mk)| SourceMarker {
                at: mk.at - lo,
                xml: mk.xml.clone(),
                role: mk.role.clone(),
                placeholder: mk.placeholder.clone(),
                comment: mk.comment.filter(|_| names(mk)),
                ..SourceMarker::default()
            })
            .collect(),
        hi - lo,
    )
}

/// The markup of a paragraph of `len` bytes that has nothing but `markers`.
pub(crate) fn with_markers(markers: Vec<SourceMarker>, len: u32) -> Option<Box<SourceMarkup>> {
    (!markers.is_empty()).then(|| {
        Box::new(SourceMarkup {
            markers,
            text_len: len,
            ..SourceMarkup::default()
        })
    })
}

/// The ends of controls at a block that is copied from its start (`from`) and
/// to its end (`to`).
pub(crate) fn ends_at(
    envelope: &Option<Box<BodyPassthrough>>,
    (from, to): (bool, bool),
) -> Option<Box<BodyPassthrough>> {
    let envelope = envelope.as_deref()?;
    let begins = |f: &&BodyFragment| match f {
        BodyFragment::Open { open_xml, .. } => from && is_control(open_xml),
        _ => false,
    };
    let ends = |f: &&BodyFragment| to && matches!(f, BodyFragment::Close { .. });
    let before: Vec<_> = envelope.before.iter().filter(begins).cloned().collect();
    let after: Vec<_> = envelope.after.iter().filter(ends).cloned().collect();
    (!before.is_empty() || !after.is_empty()).then(|| {
        Box::new(BodyPassthrough {
            before,
            after,
            placeholders: envelope.placeholders.clone(),
        })
    })
}

fn envelope_of(block: &mut Block) -> &mut Option<Box<BodyPassthrough>> {
    match block {
        Block::Paragraph(p) => &mut p.body_xml,
        Block::Table(t) => &mut t.body_xml,
    }
}

/// The controls around `blocks`, those of one container, of which both ends
/// are there: the id, and the blocks they are at.
fn around(blocks: &[Block]) -> Vec<(u32, usize, usize)> {
    let mut open: Vec<(u32, usize)> = Vec::new();
    let mut whole = Vec::new();
    for (i, block) in blocks.iter().enumerate() {
        let Some(envelope) = block.body_xml() else {
            continue;
        };
        for f in &envelope.before {
            if let BodyFragment::Open { id, .. } = f {
                open.push((*id, i));
            }
        }
        for f in &envelope.after {
            if let BodyFragment::Close { id } = f
                && let Some(at) = open.iter().rposition(|(o, _)| o == id)
            {
                whole.push((*id, open.remove(at).1, i));
            }
        }
    }
    whole
}

/// Take the ends of controls from `blocks` that are not of one of `whole`.
fn keep_only(blocks: &mut [Block], whole: &[(u32, usize, usize)]) {
    for (i, block) in blocks.iter_mut().enumerate() {
        let slot = envelope_of(block);
        let Some(envelope) = slot.as_deref_mut() else {
            continue;
        };
        envelope.before.retain(|f| match f {
            BodyFragment::Open { id, .. } => whole.iter().any(|w| (w.0, w.1) == (*id, i)),
            _ => false,
        });
        envelope.after.retain(|f| match f {
            BodyFragment::Close { id } => whole.iter().any(|w| (w.0, w.2) == (*id, i)),
            _ => false,
        });
        if envelope.is_empty() {
            *slot = None;
        }
    }
}

/// `blocks`, cut out of one container, without the ends of controls that lie
/// partly outside.
pub(crate) fn drop_cut_controls(blocks: &mut [Block]) {
    if blocks.iter().any(|b| b.body_xml().is_some()) {
        let whole = around(blocks);
        keep_only(blocks, &whole);
    }
}

/// `blocks` are all that is copied: the controls the selection does not reach
/// past stay where they are.
pub(crate) fn drop_controls_around_all(blocks: &mut [Block]) {
    let last = blocks.len().saturating_sub(1);
    for (i, block) in blocks.iter_mut().enumerate() {
        let Block::Paragraph(p) = block else { continue };
        let len = p.text.len() as u32;
        let Some(markup) = p.source_markup.as_deref_mut() else {
            continue;
        };
        let stays = |&(o, c): &(usize, usize)| {
            let opener = &markup.markers[o];
            let begins = i == 0 && opener.at == 0;
            let ends = i == last && markup.markers[c].at == len;
            match opener.at == markup.markers[c].at {
                true => begins || ends,
                false => begins && ends && !cc::goes_with_content(&opener.xml),
            }
        };
        let gone: HashSet<usize> = pairs(&markup.markers)
            .into_iter()
            .filter(stays)
            .flat_map(|(o, c)| [o, c])
            .collect();
        let mut n = 0;
        markup.markers.retain(|_| {
            n += 1;
            !gone.contains(&(n - 1))
        });
        if !gone.is_empty() {
            written_anew(p);
        }
    }
    let mut whole = around(blocks);
    let before = whole.len();
    whole.retain(|&(id, from, to)| {
        let opener = blocks[from].body_xml().and_then(|e| {
            e.before.iter().find_map(|f| match f {
                BodyFragment::Open {
                    id: o, open_xml, ..
                } if *o == id => Some(open_xml),
                _ => None,
            })
        });
        (from, to) != (0, last) || opener.is_some_and(|xml| cc::goes_with_content(xml))
    });
    if whole.len() < before {
        keep_only(blocks, &whole);
    }
}

/// The controls of `p`, or the marks of comments in it, are not those of the
/// bytes it was read from any more.
pub(crate) fn written_anew(p: &mut Paragraph) {
    let bare = p.source_markup.as_deref();
    if bare.is_some_and(|markup| markup.markers.is_empty()) {
        p.source_markup = None;
    }
    (p.dirty, p.source_xml) = (true, None);
}

/// What is left of a paragraph's markup where it is pasted
/// ([`of_the_line`]).
pub(crate) fn keep_controls(p: &mut Paragraph) {
    let len = p.text.len() as u32;
    p.source_markup = of_the_line(p, (0, len));
    p.body_xml = ends_at(&p.body_xml, (true, true));
}

impl Paragraph {
    /// Whether a content control stands around a part of its text.
    pub fn holds_a_control(&self) -> bool {
        let markup = self.source_markup.as_deref();
        let mut markers = markup.into_iter().flat_map(|m| &m.markers);
        markers.any(|mk| matches!(mk.role, MarkerRole::Open { .. }) && is_control(&mk.xml))
    }
}

/// `slot`, the markup of a paragraph of `len` bytes in which there is room for
/// the text of `pasted` at `at`, gets the controls of that text, and the small
/// texts over its words where no other one stands over the place (issue #1189).
pub(crate) fn put_in(
    slot: &mut Option<Box<SourceMarkup>>,
    (at, len): (u32, u32),
    pasted: &Paragraph,
) {
    let own = pasted.source_markup.as_deref();
    let Some(own) = own.filter(|m| m.offsets_valid(pasted.text.len())) else {
        return;
    };
    let (from, to) = (at, at + pasted.text.len() as u32);
    let over = slot.as_deref().map_or(&[][..], |markup| &markup.markers);
    let guided = wrapper_pairs(over)
        .into_iter()
        .any(|(o, c)| over[o].begins_a_guide() && over[o].at < from && to < over[c].at);
    let guides: HashSet<usize> = wrapper_pairs(&own.markers)
        .into_iter()
        .filter(|&(o, _)| guided && own.markers[o].begins_a_guide())
        .flat_map(|(o, c)| [o, c])
        .collect();
    let markers = own.markers.iter().enumerate();
    let markers = markers.filter(|(i, _)| !guides.contains(i));
    let markers = markers.map(|(_, mk)| SourceMarker {
        at: mk.at + at,
        ..mk.clone()
    });
    match slot.as_deref_mut() {
        None => *slot = with_markers(markers.collect(), len),
        Some(markup) if markup.offsets_valid(len as usize) => {
            let there = &markup.markers;
            /* What stays in front of the text stays in front of them. */
            let front = match pasted.text.is_empty() {
                true => there
                    .partition_point(|mk| mk.at < at)
                    .max(cc::markers_before_insertion(there, at)),
                false => there.partition_point(|mk| mk.at <= at),
            };
            markup.markers.splice(front..front, markers);
        }
        Some(_) => {}
    }
}

/// The openers of all controls in `blocks`, at any depth.
fn for_each_opener(blocks: &mut [Block], f: &mut dyn FnMut(&mut Vec<u8>)) {
    for block in blocks {
        if let Some(envelope) = envelope_of(block) {
            for part in &mut envelope.before {
                if let BodyFragment::Open { open_xml, .. } = part {
                    f(open_xml);
                }
            }
        }
        match block {
            Block::Paragraph(p) => {
                let markers = p.source_markup.iter_mut().flat_map(|m| &mut m.markers);
                let mut any = false;
                for mk in markers.filter(|mk| matches!(mk.role, MarkerRole::Open { .. })) {
                    any = true;
                    f(&mut mk.xml);
                }
                if any {
                    written_anew(p);
                }
            }
            Block::Table(t) => {
                for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    for_each_opener(&mut cell.blocks, f);
                }
            }
        }
    }
}

/// `blocks` are for a file of their own: their controls name nothing that is
/// in other parts of this one.
pub(crate) fn name_no_parts(blocks: &mut [Block]) {
    for_each_opener(blocks, &mut |xml| *xml = cc::without_parts(xml));
}

/// Whether a control stands around some of `blocks`.
pub(crate) fn around_some(blocks: &[Block]) -> bool {
    blocks.iter().any(|b| b.body_xml().is_some())
}

/// Put the control `open` … `close` around `blocks`, all of them.
pub(crate) fn stand_around(blocks: &mut [Block], open: BodyFragment, prompt: Option<String>) {
    let BodyFragment::Open { id, .. } = open else {
        return;
    };
    let [first, ..] = blocks else { return };
    let begins = envelope_of(first).get_or_insert_default();
    begins.before.insert(0, open);
    begins.set_placeholder(id, prompt);
    let [.., last] = blocks else { return };
    let ends = envelope_of(last).get_or_insert_default();
    ends.after.push(BodyFragment::Close { id });
}

impl DocumentTree {
    /// `blocks`, to be pasted at byte `offset` of the paragraph at `target`,
    /// with the paragraphs that a control around some of them needs beside it:
    /// it holds whole ones, so what stands in front of the caret and behind it
    /// is in others.
    pub(crate) fn with_room_for_controls(
        &self,
        (target, offset): (&BlockPath, u32),
        blocks: &[Block],
    ) -> Vec<Block> {
        let paragraph = |b: Option<&Block>| b.is_some_and(|b| matches!(b, Block::Paragraph(_)));
        let starts = |e: &BodyPassthrough| !e.before.is_empty();
        let ends = |e: &BodyPassthrough| !e.after.is_empty();
        let first = blocks.first().filter(|b| b.body_xml().is_some_and(starts));
        let last = blocks.last().filter(|b| b.body_xml().is_some_and(ends));
        let there = self.paragraph_at_path(target);
        let text_in_front = there.is_some_and(|p| p.snap_offset(offset) > 0);
        let beside = |room: bool| {
            let p = there.filter(|_| room)?;
            Some(Block::Paragraph(Paragraph::default().with_look_of(p)))
        };
        let in_front = beside(paragraph(first) && text_in_front);
        let behind = beside(paragraph(last));
        let blocks = blocks.iter().cloned();
        in_front.into_iter().chain(blocks).chain(behind).collect()
    }
}
