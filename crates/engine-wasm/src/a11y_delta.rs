//! The accessibility mirror's list semantics (issue #758) and its
//! incremental delta (Backlog #10).

use bridge::{A11yCell, A11yListItem, A11yNode, A11yParagraph, A11yPatch, A11yRow};

/// Issue #758 — the list facts of `p` for the mirror: its list, its level
/// and the marker the page paints (`resolved_marker`, symbol-font codes
/// already mapped, #730). `None` for a paragraph in no list and for a list
/// paragraph that shows NO marker (a dangling `numId`, a `none` level with
/// an empty `lvlText`, a number that is hidden, #916): the page shows plain
/// text there, and so does the mirror. `hidden` is absent outside a document.
pub(crate) fn a11y_list_item(
    p: &engine::Paragraph,
    hidden: Option<engine::HiddenText<'_>>,
) -> Option<A11yListItem> {
    let item = p.list_item?;
    let marker = match hidden {
        Some(hidden) => hidden.marker(p),
        None => p.resolved_marker.as_deref(),
    }?
    .trim();
    (!marker.is_empty()).then(|| A11yListItem {
        num_id: item.num_id,
        level: item.ilvl.saturating_add(1),
        marker: marker.to_owned(),
    })
}

/// The list marker of a paragraph node.
fn marker_of(node: &A11yNode) -> Option<&str> {
    match node {
        A11yNode::Paragraph(p) => p.list.as_ref().map(|l| l.marker.as_str()),
        _ => None,
    }
}

/// Issue #892 — where `link` leads, as the mirror tells it.
pub(crate) fn a11y_link(link: &engine::ParagraphLink) -> bridge::A11yLink {
    match link.address.strip_prefix('#') {
        Some(name) => bridge::A11yLink::Place { name: name.into() },
        None => match engine::openable_url(&link.address) {
            Some(url) => bridge::A11yLink::Url { url: url.into() },
            None => bridge::A11yLink::Blocked {
                address: link.address.clone(),
            },
        },
    }
}

/// Whether two nodes are equal once the text of a list marker is ignored.
/// Destructured whole, so a new field has to be compared (or shown to be
/// carried by another patch) before this compiles.
fn same_but_marker(a: &A11yNode, b: &A11yNode) -> bool {
    let (A11yNode::Paragraph(a), A11yNode::Paragraph(b)) = (a, b) else {
        return a == b;
    };
    let A11yParagraph {
        direction,
        resolved_direction,
        heading,
        list,
        runs,
    } = a;
    let same_list = match (list, &b.list) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            let A11yListItem {
                num_id,
                level,
                marker: _,
            } = x;
            *num_id == y.num_id && *level == y.level
        }
        _ => false,
    };
    same_list
        && *direction == b.direction
        && *resolved_direction == b.resolved_direction
        && *heading == b.heading
        && *runs == b.runs
}

/// Issue #1071 — the rows that make `old`, the rows of the table at `index`
/// from row `first` on, the rows `new`. `None` when they have none in common.
pub(crate) fn changed_rows(
    index: u32,
    first: usize,
    old: &[A11yRow],
    new: &[A11yRow],
) -> Option<A11yPatch> {
    let most = old.len().min(new.len());
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let by = new.len() as i64 - old.len() as i64;
    let moved = |a: &A11yCell| A11yCell {
        row: (i64::from(a.row) + by) as u32,
        ..a.clone()
    };
    let same = |(a, b): &(&A11yRow, &A11yRow)| match by {
        0 => a == b,
        _ => {
            let cells = a.cells.iter().map(moved);
            a.cells.len() == b.cells.len() && cells.eq(b.cells.iter().cloned())
        }
    };
    let tail = old.iter().rev().zip(new.iter().rev());
    let tail = tail.take(most - head).take_while(same).count();
    (head + tail > 0).then(|| A11yPatch::Rows {
        index,
        from: (first + head) as u32,
        removed: (old.len() - head - tail) as u32,
        rows: new[head..new.len() - tail].to_vec(),
    })
}

/// Diff two accessibility node lists into the minimal patch set (Backlog
/// #10).
///
/// A prefix/suffix trim: nodes equal at the front and back are skipped,
/// leaving one changed region. That region grows or shrinks at ONE place:
/// the nodes before it are paired from the front, those after it from the
/// back, and a pair that differs is an `Update`; what is left over on the
/// longer side is `Insert`ed or `Remove`d there — never both. Typing in
/// paragraph K trims to `{K}` → one `Update`; pressing Enter in K yields
/// `Update(K)` + `Insert(K+1)`.
///
/// The place is the one that needs the fewest `Update`s (the last such
/// one). It matters when something past the edit changed too: a table
/// names its block index, so an Enter anywhere above a table used to pair
/// every paragraph in between with its neighbour and send them all again.
///
/// Issue #758 — two paragraphs that differ in their list marker alone count
/// as equal here ([`same_but_marker`]): an Enter at the top of a numbered
/// list gives every later item another number, and comparing the markers
/// would re-send the whole list. The new markers follow as `Relabel`s, one
/// per unbroken run of renumbered paragraphs.
pub(crate) fn diff_a11y(prev: &[A11yNode], next: &[A11yNode]) -> Vec<A11yPatch> {
    let max_common = prev.len().min(next.len());

    /* Common prefix: nodes identical from the front. */
    let mut pre = 0;
    while pre < max_common && same_but_marker(&prev[pre], &next[pre]) {
        pre += 1;
    }

    /* Common suffix: nodes identical from the back, not overrunning the
    prefix already matched on either side. */
    let mut suf = 0;
    while suf < max_common - pre
        && same_but_marker(&prev[prev.len() - 1 - suf], &next[next.len() - 1 - suf])
    {
        suf += 1;
    }

    /* The changed region holds `region` pairs and the surplus of the
    longer side, which sits after its first `at` pairs. */
    let region = max_common - pre - suf;
    let (grown, shrunk) = (next.len() - max_common, prev.len() - max_common);
    let at = split_point(region, |k| {
        let (old, new) = (pre + k, pre + k);
        (
            !same_but_marker(&prev[old], &next[new]),
            !same_but_marker(&prev[old + shrunk], &next[new + grown]),
        )
    });
    let before = pre + at;
    let pairs = (0..before)
        .map(|i| (i, i))
        .chain((before..max_common).map(|i| (i + shrunk, i + grown)));

    let mut updates: Vec<A11yPatch> = Vec::new();
    /* What was matched on both sides and only changed its number. */
    let mut relabels: Vec<(usize, Vec<String>)> = Vec::new();
    for (old, new) in pairs {
        let (was, node) = (&prev[old], &next[new]);
        if !same_but_marker(was, node) {
            let rows = match (was, node) {
                (A11yNode::Table(a), A11yNode::Table(b)) if a.block_index == b.block_index => {
                    changed_rows(old as u32, 0, &a.rows, &b.rows)
                }
                _ => None,
            };
            updates.push(rows.unwrap_or_else(|| A11yPatch::Update {
                index: old as u32,
                node: node.clone(),
            }));
            continue;
        }
        let Some(marker) = marker_of(node).filter(|m| marker_of(was) != Some(m)) else {
            continue;
        };
        match relabels.last_mut() {
            Some((index, markers)) if *index + markers.len() == new => {
                markers.push(marker.to_owned());
            }
            _ => relabels.push((new, vec![marker.to_owned()])),
        }
    }

    let mut patches = updates;
    patches.extend(
        next[before..before + grown]
            .iter()
            .enumerate()
            .map(|(j, node)| A11yPatch::Insert {
                index: (before + j) as u32,
                node: node.clone(),
            }),
    );
    /* Each removal shrinks the list, so the next stale node slides into the
    same index — remove there repeatedly. */
    patches.extend((0..shrunk).map(|_| A11yPatch::Remove {
        index: before as u32,
    }));
    patches.extend(
        relabels
            .into_iter()
            .map(|(index, markers)| A11yPatch::Relabel {
                index: index as u32,
                markers,
            }),
    );
    patches
}

/// [`diff_a11y`] of what stands behind the first `at` nodes of the mirror.
pub(crate) fn diff_a11y_behind(at: usize, prev: &[A11yNode], next: &[A11yNode]) -> Vec<A11yPatch> {
    let mut patches = diff_a11y(prev, next);
    for patch in &mut patches {
        match patch {
            A11yPatch::Replace { .. } => {}
            A11yPatch::Shift { index, .. }
            | A11yPatch::Update { index, .. }
            | A11yPatch::Rows { index, .. }
            | A11yPatch::Insert { index, .. }
            | A11yPatch::Remove { index }
            | A11yPatch::Relabel { index, .. } => *index += at as u32,
        }
    }
    patches
}

/// How many of `region` pairs to take from the front, the rest from the
/// back, so that the fewest differ; `differs(k)` says whether pair `k`
/// differs `(from the front, from the back)`. The last minimum wins.
fn split_point(region: usize, differs: impl Fn(usize) -> (bool, bool)) -> usize {
    let pairs: Vec<(bool, bool)> = (0..region).map(differs).collect();
    let mut cost = pairs.iter().filter(|p| p.1).count();
    let (mut best, mut at) = (cost, 0);
    for (k, (front, back)) in pairs.into_iter().enumerate() {
        cost = cost + usize::from(front) - usize::from(back);
        if cost <= best {
            (best, at) = (cost, k + 1);
        }
    }
    at
}
