//! The accessibility mirror's list semantics (issue #758) and its
//! incremental delta (Backlog #10).

use bridge::{
    A11yCell, A11yListItem, A11yNode, A11yParagraph, A11yPatch, A11yRow, A11yStory, A11yTable,
};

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
        checked: hidden.and_then(|hidden| hidden.tick_box(p)),
    })
}

/// The list marker of a paragraph node.
fn marker_of(node: &A11yNode) -> Option<&str> {
    match node {
        A11yNode::Paragraph(p) => p.list.as_ref().map(|l| l.marker.as_str()),
        _ => None,
    }
}

/// Issue #892 — where `link` leads, as the mirror tells it, and the document's
/// own tip for it (issue #1092; every run of the link carries it, so no more
/// of it than of a name).
pub(crate) fn a11y_link(link: &engine::ParagraphLink) -> bridge::A11yLink {
    let tip = link.tooltip.as_deref().map(str::trim);
    let tip = tip
        .filter(|t| !t.is_empty())
        .map(crate::a11y_review::told_name);
    match link.address.strip_prefix('#') {
        Some(name) => bridge::A11yLink::Place {
            name: name.into(),
            tip,
        },
        None => match engine::openable_url(&link.address) {
            Some(url) => bridge::A11yLink::Url {
                url: url.into(),
                tip,
            },
            None => bridge::A11yLink::Blocked {
                address: link.address.clone(),
                tip,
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
                checked,
            } = x;
            *num_id == y.num_id && *level == y.level && *checked == y.checked
        }
        _ => false,
    };
    same_list
        && *direction == b.direction
        && *resolved_direction == b.resolved_direction
        && *heading == b.heading
        && *runs == b.runs
}

/// The id of a note's, a text box's or a comment's region.
pub(crate) fn region_id(node: &A11yNode) -> Option<&str> {
    match node {
        A11yNode::Note(n) => Some(&n.id),
        A11yNode::TextBox(b) => Some(&b.id),
        A11yNode::Comment(c) => Some(&c.id),
        A11yNode::Paragraph(_) | A11yNode::Table(_) | A11yNode::Story(_) => None,
    }
}

/// Issue #216 — whether `now` is `was` but for the regions inside it that
/// join `out`. Destructured whole, like [`same_but_marker`].
fn only_regions<'a>(was: &A11yNode, now: &'a A11yNode, out: &mut Vec<&'a A11yNode>) -> bool {
    match (was, now) {
        (A11yNode::Table(was), A11yNode::Table(now)) => {
            let A11yTable { block_index, rows } = now;
            was.block_index == *block_index && only_regions_in_rows(&was.rows, rows, out)
        }
        (A11yNode::Story(was), A11yNode::Story(now)) => {
            let A11yStory { header, rid, nodes } = now;
            was.header == *header && was.rid == *rid && only_regions_among(&was.nodes, nodes, out)
        }
        _ => false,
    }
}

fn only_regions_in_rows<'a>(
    was: &[A11yRow],
    now: &'a [A11yRow],
    out: &mut Vec<&'a A11yNode>,
) -> bool {
    let mut same_cell = |(was, now): (&A11yCell, &'a A11yCell)| {
        let A11yCell {
            row,
            col,
            row_span,
            col_span,
            nodes,
        } = now;
        (was.row, was.col, was.row_span, was.col_span) == (*row, *col, *row_span, *col_span)
            && only_regions_among(&was.nodes, nodes, out)
    };
    was.len() == now.len()
        && was.iter().zip(now).all(|(was, now)| {
            let A11yRow { cells, header } = now;
            was.header == *header
                && was.cells.len() == cells.len()
                && was.cells.iter().zip(cells).all(&mut same_cell)
        })
}

fn only_regions_among<'a>(
    was: &[A11yNode],
    now: &'a [A11yNode],
    out: &mut Vec<&'a A11yNode>,
) -> bool {
    let same = |(was, now): (&A11yNode, &'a A11yNode)| {
        if was == now {
            return true;
        }
        if region_id(now).is_some() && region_id(was) == region_id(now) {
            out.push(now);
            return true;
        }
        only_regions(was, now, out)
    };
    was.len() == now.len() && was.iter().zip(now).all(same)
}

/// Replace the regions `changed` inside the node at `index`.
fn update_regions(index: u32, changed: Vec<&A11yNode>) -> Vec<A11yPatch> {
    let update = |region: &A11yNode| {
        Some(A11yPatch::UpdateRegion {
            index,
            id: region_id(region)?.to_owned(),
            node: region.clone(),
        })
    };
    changed.into_iter().filter_map(update).collect()
}

/// What makes `old`, the rows of the table at `index` from row `first` on,
/// the rows `new`: the regions in them that changed (issue #216), else the
/// rows (issue #1071). `None` when they have none in common.
pub(crate) fn changed_rows(
    index: u32,
    first: usize,
    old: &[A11yRow],
    new: &[A11yRow],
) -> Option<Vec<A11yPatch>> {
    let mut regions = Vec::new();
    if only_regions_in_rows(old, new, &mut regions) {
        return Some(update_regions(index, regions));
    }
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
            a.header == b.header
                && a.cells.len() == b.cells.len()
                && cells.eq(b.cells.iter().cloned())
        }
    };
    let tail = old.iter().rev().zip(new.iter().rev());
    let tail = tail.take(most - head).take_while(same).count();
    (head + tail > 0).then(|| {
        vec![A11yPatch::Rows {
            index,
            from: (first + head) as u32,
            removed: (old.len() - head - tail) as u32,
            rows: new[head..new.len() - tail].to_vec(),
        }]
    })
}

/// What makes `was`, the node at `index`, the node `now`: patches of what is
/// inside it where they do, else the node.
fn changed_node(index: u32, was: &A11yNode, now: &A11yNode) -> Vec<A11yPatch> {
    let inside = match (was, now) {
        (A11yNode::Table(a), A11yNode::Table(b)) if a.block_index == b.block_index => {
            changed_rows(index, 0, &a.rows, &b.rows)
        }
        _ => {
            let mut regions = Vec::new();
            only_regions(was, now, &mut regions).then(|| update_regions(index, regions))
        }
    };
    inside.unwrap_or_else(|| {
        let node = now.clone();
        vec![A11yPatch::Update { index, node }]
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
            updates.extend(changed_node(old as u32, was, node));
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
            | A11yPatch::UpdateRegion { index, .. }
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
