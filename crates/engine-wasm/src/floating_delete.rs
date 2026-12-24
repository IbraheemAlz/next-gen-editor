//! Issue #1105 — what happens to a floating object (a picture, a text box, a
//! watermark) whose anchor lies between selected letters.
//!
//! Measured in Word for the web on 2026-12-24: the letters go, the object
//! stays where it is, for Delete, Backspace and typing over the selection,
//! also when the selection runs from inside one paragraph into the next. The
//! object belongs to its paragraph and goes only with all of it, from its
//! start to its mark. So a selection of letters is its letters, for every
//! command that takes them away and for the copy a Cut makes: pasted back,
//! the text does not bring the object a second time.

use super::hidden_view::floating_places;
use super::*;

type Piece = (BridgeLogicalPos, BridgeLogicalPos);

/// The places of the floating objects in `[start, end]` (ordered) that stay
/// when it is deleted, in document order. `with_mark`: the selection holds
/// the mark of its last paragraph. None when there is nothing else in the
/// range: then the objects themselves are what is selected.
fn staying(
    doc: &DocumentTree,
    start: &BridgeLogicalPos,
    end: &BridgeLogicalPos,
    with_mark: bool,
) -> Vec<Piece> {
    let among = |pos: &BridgeLogicalPos, from: u32, to: u32| -> Vec<Piece> {
        let Some(p) = doc.paragraph_at_path(&bridge_to_engine_path(pos.path.clone())) else {
            return Vec::new();
        };
        let at = |offset: u32| BridgeLogicalPos {
            path: pos.path.clone(),
            offset,
        };
        floating_places(p)
            .filter(|&(lo, hi)| from <= lo && hi <= to)
            .map(|(lo, hi)| (at(lo), at(hi)))
            .collect()
    };
    if start.path == end.path {
        if with_mark && start.offset == 0 {
            return Vec::new();
        }
        let mut stay = among(start, start.offset, end.offset);
        let taken: u32 = stay.iter().map(|(lo, hi)| hi.offset - lo.offset).sum();
        if taken == end.offset - start.offset {
            stay.clear();
        }
        return stay;
    }
    let mut stay = Vec::new();
    if start.offset > 0 && !in_entered_rows(&start.path, &end.path) {
        stay = among(start, start.offset, u32::MAX);
    }
    if !with_mark && !in_entered_rows(&end.path, &start.path) {
        stay.extend(among(end, 0, end.offset));
    }
    stay
}

/// Whether `path` lies in a table that `other` is not in: a range between
/// them takes the rows of that table whole, with what is in them.
fn in_entered_rows(path: &bridge::BlockPath, other: &bridge::BlockPath) -> bool {
    let (steps, others) = (&path.steps, &other.steps);
    let k = steps.iter().zip(others).take_while(|(a, b)| a == b).count();
    matches!(steps.get(k), Some(BridgePathStep::Block { .. })) && steps.len() > k + 1
}

/// What a deletion of `[start, end]` takes, in document order: all of it but
/// the objects that stay.
pub(super) fn pieces(
    doc: &DocumentTree,
    start: &BridgeLogicalPos,
    end: &BridgeLogicalPos,
    with_mark: bool,
) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut from = start.clone();
    for (lo, hi) in staying(doc, start, end, with_mark) {
        if from != lo {
            pieces.push((from, lo));
        }
        from = hi;
    }
    if from != *end {
        pieces.push((from, end.clone()));
    }
    pieces
}

/// `doc` without the objects a deletion of `[start, end]` leaves, for a copy
/// of the range, and where the range ends then. `None` when it leaves none.
pub(super) fn without_staying(
    doc: &DocumentTree,
    start: &BridgeLogicalPos,
    end: &BridgeLogicalPos,
    with_mark: bool,
) -> Option<(DocumentTree, BridgeLogicalPos)> {
    let stay = staying(doc, start, end, with_mark);
    let mut end = end.clone();
    let mut out = doc.clone();
    for (lo, hi) in stay.iter().rev() {
        if lo.path == end.path {
            end.offset -= hi.offset - lo.offset;
        }
        out = out.delete_range(to_engine_pos(lo.clone()), to_engine_pos(hi.clone()));
    }
    (!stay.is_empty()).then_some((out, end))
}
