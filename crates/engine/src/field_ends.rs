//! Issue #1171 — the ends of fields over several paragraphs ([`FieldSpan`]) in
//! the text of one paragraph.
//!
//! Such an end is a point, and several can stand at one place: where a list of
//! figures begins right behind the table of contents, the `end` of the one and
//! the `begin` of the other are in front of the same letter. Nothing but their
//! ORDER in [`Paragraph::fields`] tells that from one field with nothing in
//! it. So the ends at one place are kept in the order they are read; the
//! readers put them down as they meet the marks, and whoever moves overlays
//! does it through this module.

use crate::{Block, Field, FieldSpan, Paragraph};

impl Field {
    /// Where a field is in its paragraph; the end of one over several
    /// paragraphs is a point.
    pub fn place(&self) -> u32 {
        match self.span {
            Some(FieldSpan::Tail) => self.end,
            _ => self.start,
        }
    }
}

/// `fields` by their places, those at one place in the order they had.
pub(crate) fn sort(fields: &mut [Field]) {
    fields.sort_by_key(Field::place);
}

/// The ends among `fields`, by index, in the order they are read.
pub(crate) fn in_order(fields: &[Field]) -> Vec<usize> {
    let mut ends: Vec<usize> = (0..fields.len())
        .filter(|&i| !fields[i].is_local())
        .collect();
    ends.sort_by_key(|&i| fields[i].place());
    ends
}

/// Some of the fields of a paragraph.
struct Picked(Vec<bool>);

impl Picked {
    fn new(fields: &[Field], which: &[usize]) -> Self {
        let mut picked = vec![false; if which.is_empty() { 0 } else { fields.len() }];
        for &i in which {
            picked[i] = true;
        }
        Self(picked)
    }

    fn has(&self, i: usize) -> bool {
        self.0.get(i).is_some_and(|picked| *picked)
    }
}

/// The ends read behind `at`, where the text is cut or something is put in:
/// that is behind the end of a field that began before it (issue #984: below
/// the entries of a table of contents is the document's own text) and in
/// front of one that begins there, with nothing in it or not.
fn behind(fields: &[Field], at: u32) -> Picked {
    let ends = in_order(fields);
    let in_front = |&i: &usize| {
        let f = &fields[i];
        f.place() < at || (f.place() == at && f.span == Some(FieldSpan::Tail))
    };
    let n = ends.iter().take_while(|&i| in_front(i)).count();
    Picked::new(fields, &ends[n..])
}

/// `len` bytes were put in at `at` (issue #43): a field they stand inside of
/// grows, at either edge they stay outside of it.
pub(crate) fn make_room(fields: &mut [Field], at: u32, len: u32) {
    let behind = behind(fields, at);
    for (i, f) in fields.iter_mut().enumerate() {
        let moves = if f.is_local() {
            f.start >= at
        } else {
            behind.has(i)
        };
        if moves {
            f.start += if f.span == Some(FieldSpan::Tail) {
                0
            } else {
                len
            };
            f.end += len;
        } else if f.end > at {
            f.end += len;
        }
    }
}

/// `fields` on the two sides of a cut at `at`. One over several paragraphs
/// goes on across it; the atom a local one is breaks (issue #43).
pub(crate) fn split(fields: &[Field], at: u32) -> (Vec<Field>, Vec<Field>) {
    let behind = behind(fields, at);
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for (i, f) in fields.iter().enumerate() {
        let goes_right = match f.span {
            None if f.end <= at => false,
            None if f.start >= at => true,
            None => continue,
            Some(_) => behind.has(i),
        };
        let (start, end) = match (f.span, goes_right) {
            (Some(FieldSpan::Head), false) => (f.start, at),
            (Some(FieldSpan::Tail), false) => (0, f.end),
            (None, false) => (f.start, f.end),
            (Some(FieldSpan::Tail), true) => (0, f.end - at),
            (_, true) => (f.start - at, f.end.max(f.start) - at),
        };
        let half = Field {
            start,
            end,
            ..f.clone()
        };
        if goes_right { &mut right } else { &mut left }.push(half);
    }
    (left, right)
}

/// Issue #1002 — the fields over several paragraphs that a removal of text
/// leaves nothing of: both ends are among `fields`, there was something between
/// them, and `after` (where a place is then) puts them at one. The whole field
/// was deleted, and one nobody sees would come back with the next update.
fn emptied(fields: &[Field], after: impl Fn(u32) -> u32) -> Picked {
    let ends = in_order(fields);
    let mut open: Vec<usize> = Vec::new();
    /* First and last end of each, none inside another. */
    let mut gone: Vec<(usize, usize)> = Vec::new();
    for (last, &i) in ends.iter().enumerate() {
        if fields[i].span == Some(FieldSpan::Head) {
            open.push(last);
        } else if let Some(first) = open.pop() {
            let (from, to) = (fields[ends[first]].place(), fields[i].place());
            if from < to && after(from) == after(to) {
                while gone.last().is_some_and(|inner| inner.0 > first) {
                    gone.pop();
                }
                gone.push((first, last));
            }
        }
    }
    let which: Vec<usize> = gone
        .into_iter()
        .flat_map(|(first, last)| &ends[first..=last])
        .copied()
        .collect();
    Picked::new(fields, &which)
}

/// `fields` without those [`emptied`] by a removal that moves places as
/// `after` says; the places themselves are not moved.
pub(crate) fn drop_emptied(fields: &mut Vec<Field>, after: impl Fn(u32) -> u32) {
    let gone = emptied(fields, after);
    let mut i = 0;
    fields.retain(|_| {
        i += 1;
        !gone.has(i - 1)
    });
}

/// `fields` after the bytes `s..e` were deleted (issue #43): what is in front
/// of them stays, what is behind them follows, a local field around them
/// shrinks (Word keeps a field whose result you edit), one across an edge of
/// them breaks. The end of a field over several paragraphs is a point, not an
/// atom: it survives, at `s` where the deletion reaches over it, unless
/// nothing is left of the field ([`emptied`]).
pub(crate) fn delete(fields: &[Field], s: u32, e: u32) -> Vec<Field> {
    let gap = e - s;
    let after = |o: u32| if o >= e { o - gap } else { o.min(s) };
    let mut out = fields.to_vec();
    drop_emptied(&mut out, after);
    out.retain_mut(|f| {
        let stays = !f.is_local()
            || f.end <= s
            || f.start >= e
            || (f.start <= s && f.end >= e && f.end - f.start > gap);
        (f.start, f.end) = (after(f.start), after(f.end));
        f.end = f.end.max(f.start);
        stays
    });
    out
}

/// The ends a deletion over several paragraphs would tear off: it reaches
/// from byte `from` of `first` over `between` to byte `to` of `last`, and the
/// other end of their fields lies outside. They stay as well, at the end of
/// what is left of `first`: a field without its `end` swallows what follows in
/// the saved file and is never updated again.
pub(crate) fn torn_off<'a>(
    (first, from): (&'a Paragraph, u32),
    between: impl Iterator<Item = &'a Block>,
    (last, to): (&'a Paragraph, u32),
) -> Vec<Field> {
    let ends = |p: &'a Paragraph| in_order(&p.fields).into_iter();
    let (from, to) = (first.snap_offset(from), last.snap_offset(to));
    let (after_from, after_to) = (behind(&first.fields, from), behind(&last.fields, to));
    let reached = ends(first)
        .filter(|&i| after_from.has(i))
        .map(|i| &first.fields[i])
        .chain(
            between
                .filter_map(Block::as_paragraph)
                .flat_map(|p| ends(p).map(|i| &p.fields[i])),
        )
        .chain(
            ends(last)
                .filter(|&i| !after_to.has(i))
                .map(|i| &last.fields[i]),
        );
    let (mut out, mut open) = (Vec::new(), Vec::new());
    for f in reached {
        if f.span == Some(FieldSpan::Head) {
            open.push(f);
        } else if open.pop().is_none() {
            out.push(f);
        }
    }
    let kept = |f: &Field| Field {
        start: if f.span == Some(FieldSpan::Head) {
            from
        } else {
            0
        },
        end: from,
        ..f.clone()
    };
    out.into_iter().chain(open).map(kept).collect()
}

/// The ends of `p` with their index in its fields, in the order they are read,
/// taken out of it.
pub(crate) fn take(p: &mut Paragraph) -> Vec<(usize, Field)> {
    let ends = in_order(&p.fields)
        .into_iter()
        .map(|i| (i, p.fields[i].clone()))
        .collect();
    p.fields.retain(Field::is_local);
    ends
}

/// Puts `ends` ([`take`]) into `p`, whose text begins at byte `from` of the one
/// they were taken out of.
pub(crate) fn put(p: &mut Paragraph, ends: Vec<(usize, Field)>, from: u32) {
    let len = p.text.len() as u32;
    for (_, f) in ends {
        let place = f.place().saturating_sub(from).min(len);
        let (start, end) = if f.span == Some(FieldSpan::Head) {
            (place, len)
        } else {
            (0, place)
        };
        p.fields.push(Field { start, end, ..f });
    }
    sort(&mut p.fields);
}
