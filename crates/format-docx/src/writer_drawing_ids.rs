//! Issue #1129 — the numbers of the drawings (`<wp:docPr id>`, ECMA-376 Part 1
//! §20.4.2.5: one drawing, one number). Every drawing made here used to be
//! number 1.
//!
//! One made here is written with a mark in the place of its number
//! ([`mint`]), a copy with the number of what it was copied from. When all
//! parts are written, [`number`] gives both a number nobody has. What the file
//! says itself keeps its bytes: an id it spells several times ([`alike`]) may
//! stand there as often.

use super::revision_ids::{attr_span, tag_end, token};
use engine::{InlineKind, InlineObject};
use std::collections::{BTreeMap, HashMap};

/// The highest number Word reads.
const LAST: u32 = i32::MAX as u32;

/// The number of a drawing that never had one (`engine::object_props`).
const STOCK: &[u8] = b"1";

/// `out` ends with the drawing of `obj`, from `start` on. When the writer made
/// it, and no file, it waits for its number.
pub(super) fn mint(obj: &InlineObject, out: &mut String, start: usize) {
    let from_a_file = match &obj.kind {
        InlineKind::TextBox { story, .. } => story.source_xml.is_some(),
        _ => (obj.source_xml.as_deref()).is_some_and(|xml| !xml.starts_with(b"<wp:docPr")),
    };
    if from_a_file {
        return;
    }
    /* Its own comes first, those of the drawings in it behind. */
    let own = ids(&out.as_bytes()[start..]).next();
    if let Some((s, e)) = own.map(|(s, e)| (start + s, start + e))
        && &out.as_bytes()[s..e] == STOCK
    {
        out.replace_range(s..e, &token(None));
    }
}

/// The numbers several drawings of the `parts` share, and how many do.
pub(crate) fn alike<'a>(parts: impl Iterator<Item = &'a [u8]>) -> Vec<(u32, u32)> {
    let mut count: BTreeMap<u32, u32> = BTreeMap::new();
    for n in parts.flat_map(numbers) {
        *count.entry(n).or_default() += 1;
    }
    count.into_iter().filter(|(_, c)| *c > 1).collect()
}

/// Give every drawing in `written`, in this order, that waits for a number,
/// or has that of another one, a number of its own. `others` are the parts of
/// the package that stay as they are, `alike` what the file says of itself.
pub(super) fn number<'a>(
    written: &mut [&mut Vec<u8>],
    others: impl Iterator<Item = &'a [u8]>,
    alike: &[(u32, u32)],
) {
    let mut seen: HashMap<u32, u32> = HashMap::new();
    let mut again = |n: u32| {
        let count = seen.entry(n).or_default();
        *count += 1;
        let known = alike.binary_search_by_key(&n, |(id, _)| *id);
        *count > known.map_or(1, |at| alike[at].1)
    };
    others.flat_map(numbers).for_each(|n| {
        again(n);
    });
    let mark = token(None).into_bytes();
    let wanting: Vec<Vec<(usize, usize)>> = (written.iter())
        .map(|xml| {
            let wants = |&(s, e): &(usize, usize)| match value(&xml[s..e]) {
                Some(n) => again(n),
                None => xml[s..e] == mark,
            };
            ids(xml).filter(wants).collect()
        })
        .collect();
    if wanting.iter().all(Vec::is_empty) {
        return;
    }
    let highest = seen.keys().copied().filter(|n| *n < LAST).max();
    let highest = highest.unwrap_or(0);
    let mut free = (highest + 1..=LAST)
        .chain(1..=highest)
        .filter(|n| !seen.contains_key(n));
    for (xml, places) in written.iter_mut().zip(wanting) {
        if places.is_empty() {
            continue;
        }
        let mut out = Vec::with_capacity(xml.len() + 8 * places.len());
        let mut from = 0;
        for (s, e) in places {
            out.extend_from_slice(&xml[from..s]);
            out.extend_from_slice(free.next().unwrap_or(LAST).to_string().as_bytes());
            from = e;
        }
        out.extend_from_slice(&xml[from..]);
        **xml = out;
    }
}

fn numbers(xml: &[u8]) -> impl Iterator<Item = u32> + '_ {
    ids(xml).filter_map(|(s, e)| value(&xml[s..e]))
}

fn value(id: &[u8]) -> Option<u32> {
    std::str::from_utf8(id).ok()?.trim().parse().ok()
}

/// Where the values stand of the ids of the drawings in `xml`, in order.
fn ids(xml: &[u8]) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut from = 0;
    std::iter::from_fn(move || {
        loop {
            let open = from + xml.get(from..)?.iter().position(|b| *b == b'<')? + 1;
            let ends = |b: &u8| b.is_ascii_whitespace() || matches!(b, b'/' | b'>' | b'<');
            let len = xml[open..].iter().position(ends)?;
            from = open + len;
            let is_doc_pr = (xml[open..from].strip_suffix(b"docPr"))
                .is_some_and(|prefix| prefix.last().is_none_or(|b| *b == b':'));
            if is_doc_pr {
                let end = tag_end(xml, from);
                if let Some(id) = attr_span(xml, from, end, b"id") {
                    from = end;
                    return Some(id);
                }
            }
        }
    })
}

#[cfg(test)]
#[path = "writer_drawing_ids_tests.rs"]
mod tests;
