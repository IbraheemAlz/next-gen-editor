//! Issue #47 — the tracked changes as a reviewer goes through them.
//!
//! [`DocumentTree::revision_entries`] lists every record. A person sees
//! fewer changes: what was typed with an Enter in it is three records (the
//! text, the paragraph mark, the text behind it), an inserted table one per
//! row and more for its text. Records that touch, of one kind and by one
//! author, are ONE [`Change`]: one step of Previous / Next, one decision, one
//! card of the review pane. Formatting is one change only where it was made at
//! one time. A deletion and what the same author typed beside it are one
//! change too, as in Word for the web ("Replaced old words with new words").
//!
//! What a decision over a selection reaches is
//! [`DocumentTree::resolve_changes_in`]: the changes in it, and of a change
//! that sticks out of it the part inside.

use std::collections::{HashMap, HashSet};

use crate::resolve_map::tree;
use crate::tracked::split_revisions;
use crate::{
    Block, BlockPath, DocumentTree, LogicalPos, PathStep, RangeTarget, ResolveMap, Revision,
    RevisionEntry, RevisionKind, RevisionPick, RevisionRef, RevisionSlot, StoryRef, VMergeRole,
    bump_last_block_index, mutate_paragraph_in_top,
};

/// One tracked change of the document (module docs).
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub story: StoryRef,
    pub kind: RevisionKind,
    /// The records it is made of (`revision_id`s), the first one first.
    pub ids: Vec<u32>,
    /// What it covers.
    pub start: LogicalPos,
    pub end: LogicalPos,
    /// It covers the mark of the paragraph it ends in, too.
    pub to_mark: bool,
    /// It is rows `1..=2` of the table at `0` and nothing else.
    pub rows: Option<(BlockPath, u32, u32)>,
    /// It is a deletion and the insertion in its place; `kind` is the one's
    /// that stands first.
    pub replaced: bool,
    /// Where it stands among the others (they are listed in this order).
    pub at: LogicalPos,
    key: ChangeKey,
}

/// What two records have to share to be one change.
#[derive(Debug, Clone, PartialEq)]
struct ChangeKey {
    kind: RevisionKind,
    author: String,
    move_name: Option<String>,
    /// Formatting: when it was made, and what was formatted.
    formatting: Option<(String, Formatted)>,
}

/// What a change of formatting is about, the narrowest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Formatted {
    Text,
    Paragraph,
    Section,
    /// A table, its rows and its cells, together.
    Table,
}

impl ChangeKey {
    fn of(e: &RevisionEntry) -> Self {
        let r = e.revision;
        let what = match e.at.slot {
            RevisionSlot::Text(_) | RevisionSlot::Mark(_) | RevisionSlot::Row { .. } => {
                Formatted::Text
            }
            RevisionSlot::Props => Formatted::Paragraph,
            RevisionSlot::Section | RevisionSlot::BodySection => Formatted::Section,
            RevisionSlot::Table
            | RevisionSlot::RowProps { .. }
            | RevisionSlot::CellProps { .. } => Formatted::Table,
        };
        ChangeKey {
            kind: r.kind,
            author: r.author.clone(),
            move_name: r.move_name.clone(),
            formatting: (r.kind == RevisionKind::FormatChange).then(|| (r.date.clone(), what)),
        }
    }
}

/// A point of a story as the record in front of it and the one behind it
/// both name it.
#[derive(Debug, Clone, PartialEq)]
enum Seam {
    /// Between two characters of a paragraph.
    Inside(BlockPath, u32),
    /// Where a block starts.
    Block(BlockPath),
    /// Where row `1` of a table starts.
    Row(BlockPath, u32),
    /// A paragraph's formatting: where its paragraph starts.
    Props(BlockPath),
    /// Where the section that ends in the block ends: nothing joins there.
    Section(BlockPath),
    /// How a table is set, its rows and cells with it.
    Table(BlockPath),
}

impl Seam {
    fn block(&self) -> &BlockPath {
        match self {
            Seam::Inside(p, _)
            | Seam::Block(p)
            | Seam::Row(p, _)
            | Seam::Props(p)
            | Seam::Section(p)
            | Seam::Table(p) => p,
        }
    }
}

/// One record: where it starts and stops, and what is selected for it.
struct Piece {
    from: Seam,
    to: Seam,
    start: LogicalPos,
    end: LogicalPos,
    to_mark: bool,
    row: Option<(BlockPath, u32)>,
    at: LogicalPos,
}

/// The changes of one list of blocks while they may still grow.
struct Chain {
    container: Vec<PathStep>,
    open: Vec<(usize, Seam)>,
    /// The changes that took or brought the row at hand: what is changed the
    /// same way inside it belongs to them.
    rows: Vec<(usize, BlockPath, u32)>,
}

impl DocumentTree {
    /// Every tracked change (module docs), in the order of
    /// [`Self::revision_entries`].
    pub fn changes(&self) -> Vec<Change> {
        self.changes_among(&self.revision_entries())
    }

    /// [`Self::changes`] for who has the records at hand (`entries`, all of
    /// [`Self::revision_entries`]).
    pub fn changes_among(&self, entries: &[RevisionEntry<'_>]) -> Vec<Change> {
        let mut out = Vec::new();
        for of_story in entries.chunk_by(|a, b| a.at.story == b.at.story) {
            if let Some(story) = of_story.first()
                && let Some(tree) = tree(self, &story.at.story)
            {
                let mut changes = Vec::new();
                changes_of(&tree, of_story.iter().collect(), &mut changes);
                out.extend(with_replacements(&tree, changes));
            }
        }
        out
    }

    /// The change the record listed under `revision_id` is part of.
    pub fn change_by_id(&self, revision_id: u32) -> Option<Change> {
        let holds = |c: &Change| c.ids.contains(&revision_id);
        self.changes().into_iter().find(holds)
    }

    /// The change a caret at `pos` of the story `at` is in, the innermost one:
    /// of the text around it, else of the text beside it, else its paragraph's
    /// formatting, else its table row's, else, where a section ends, the
    /// section's.
    pub fn change_at(&self, at: &StoryRef, pos: &LogicalPos) -> Option<Change> {
        use core::cmp::Ordering;
        let cmp = |a: &LogicalPos, b: &LogicalPos| {
            let by_path = a.path.cmp_doc_order(&b.path);
            by_path.then_with(|| a.offset.cmp(&b.offset))
        };
        let mut best: Option<(u8, Change)> = None;
        for c in self.changes().into_iter().filter(|c| c.story == *at) {
            let formatted = c.key.formatting.as_ref().map(|(_, what)| *what);
            let rank = if let Some((table, first, last)) = &c.rows {
                let row = pos.path.steps.get(table.steps.len());
                let inside = pos.path.steps.starts_with(&table.steps)
                    && matches!(row, Some(PathStep::Cell { row, .. }) if (first..=last).contains(&row));
                if !inside {
                    continue;
                }
                1
            } else {
                match (cmp(&c.start, pos), cmp(pos, &c.end)) {
                    (Ordering::Greater, _) | (_, Ordering::Greater) => continue,
                    _ if formatted == Some(Formatted::Section) => 0,
                    _ if formatted == Some(Formatted::Table) => 1,
                    _ if formatted == Some(Formatted::Paragraph) => 2,
                    (Ordering::Less, Ordering::Less) => 4,
                    _ => 3,
                }
            };
            if best.as_ref().is_none_or(|(r, _)| rank >= *r) {
                best = Some((rank, c));
            }
        }
        best.map(|(_, c)| c)
    }

    /// Accept or reject the changes listed under `ids`, and where every
    /// position went. `None`: there are none of them.
    pub fn resolve_changes(&self, ids: &[u32], accept: bool) -> Option<(Self, ResolveMap)> {
        let entries = self.revision_entries();
        let ids: HashSet<u32> = ids.iter().copied().collect();
        let picked = entries.iter().filter(|e| ids.contains(&e.id));
        let pick = pick_of(&entries, picked.map(|e| e.at.clone()).collect())?;
        Some(self.resolve_revisions_mapped(accept, &pick))
    }

    /// Accept or reject what `targets`, a selection in the story `at`, reach
    /// (module docs). `None`: no change is in it.
    pub fn resolve_changes_in(
        &self,
        at: &StoryRef,
        targets: &[RangeTarget],
        accept: bool,
    ) -> Option<(Self, ResolveMap)> {
        let reached: HashMap<&BlockPath, &RangeTarget> =
            targets.iter().map(|t| (&t.path, t)).collect();
        let cut = self.with_changes_cut(at, targets);
        let doc = cut.as_ref().unwrap_or(self);
        let story = tree(doc, at)?;
        let entries = doc.revision_entries();
        let mut picked = HashSet::new();
        for e in entries.iter().filter(|e| e.at.story == *at) {
            let r = e.revision;
            let target = reached.get(&e.at.path);
            let hit = match e.at.slot {
                RevisionSlot::Text(_) => {
                    target.is_some_and(|t| r.start < r.end && t.lo <= r.start && r.end <= t.hi)
                }
                RevisionSlot::Mark(_) => target.is_some_and(|t| t.mark),
                RevisionSlot::Props => target.is_some_and(|t| {
                    let len = e.paragraph.map_or(0, |p| p.text.len() as u32);
                    t.mark || (len > 0 && t.lo == 0 && t.hi >= len)
                }),
                RevisionSlot::Row { row, .. } | RevisionSlot::RowProps { row } => {
                    row_reached(&story, &e.at.path, row, &reached)
                }
                RevisionSlot::Table => {
                    let table = story.table_at_path(&e.at.path);
                    let rows = table.map_or(0, |t| t.rows.len() as u32);
                    rows > 0 && (0..rows).all(|r| row_reached(&story, &e.at.path, r, &reached))
                }
                RevisionSlot::CellProps { row, col } => {
                    cell_reached(&story, &e.at.path, (row, col), &reached).is_some()
                }
                RevisionSlot::Section | RevisionSlot::BodySection => {
                    let end = story.section_ends_at(&e.at.path);
                    end.is_some_and(|end| reached.get(&end.path).is_some_and(|t| t.mark))
                }
            };
            if hit {
                picked.insert(e.at.clone());
            }
        }
        let pick = pick_of(&entries, picked)?;
        Some(doc.resolve_revisions_mapped(accept, &pick))
    }

    /// This document with every text change that sticks out of `targets` cut
    /// at their ends; `None` when none does.
    fn with_changes_cut(&self, at: &StoryRef, targets: &[RangeTarget]) -> Option<Self> {
        let mut story = tree(self, at)?.into_owned();
        let mut any = false;
        for t in targets {
            let straddles =
                |r: &Revision| (r.start < t.lo && t.lo < r.end) || (r.start < t.hi && t.hi < r.end);
            let sticks_out = t.lo < t.hi
                && story
                    .paragraph_at_path(&t.path)
                    .is_some_and(|p| p.revisions.iter().any(straddles));
            if sticks_out {
                any = true;
                let _ = mutate_paragraph_in_top(&mut story.blocks, &t.path, |p| {
                    p.revisions = cut_at(cut_at(std::mem::take(&mut p.revisions), t.lo), t.hi);
                });
            }
        }
        any.then(|| self.with_story_blocks(at, story.blocks.into_iter().collect()))?
    }
}

/// `revisions` with none of them reaching over byte `at`.
fn cut_at(revisions: Vec<Revision>, at: u32) -> Vec<Revision> {
    let (mut out, behind) = split_revisions(&revisions, at);
    out.extend(behind.into_iter().map(|r| Revision {
        start: r.start + at,
        end: r.end + at,
        ..r
    }));
    out
}

/// `picked`, with every other part of the moves in it (issue #304: either
/// half of a move decides the whole move); `None` when it is empty.
pub(crate) fn pick_of(
    entries: &[RevisionEntry<'_>],
    mut picked: HashSet<RevisionRef>,
) -> Option<RevisionPick> {
    let moves: HashSet<&str> = entries
        .iter()
        .filter(|e| picked.contains(&e.at))
        .filter_map(|e| move_of(e.revision))
        .collect();
    if !moves.is_empty() {
        let halves = entries
            .iter()
            .filter(|e| move_of(e.revision).is_some_and(|name| moves.contains(name)));
        picked.extend(halves.map(|e| e.at.clone()));
    }
    (!picked.is_empty()).then_some(RevisionPick::Only(picked))
}

/// The name of the tracked move `r` is a half of (`None`: not a move, or
/// a move read outside a named range — nothing to pair it with).
fn move_of(r: &Revision) -> Option<&str> {
    match r.kind {
        RevisionKind::MoveFrom | RevisionKind::MoveTo => r.move_name.as_deref(),
        _ => None,
    }
}

/// Whether the selection `reached` holds row `row` of the table at `table`
/// whole: all text of all its cells, and more than a cell's text (the text of
/// a one-cell row is not the row).
fn row_reached(
    story: &DocumentTree,
    table: &BlockPath,
    row: u32,
    reached: &HashMap<&BlockPath, &RangeTarget>,
) -> bool {
    let Some(cells) = story
        .table_at_path(table)
        .and_then(|t| t.rows.get(row as usize))
        .map(|r| &r.cells)
    else {
        return false;
    };
    let mut live = 0;
    let mut to_mark = false;
    for (col, cell) in cells.iter().enumerate() {
        if cell.props.v_merge == VMergeRole::Continue {
            continue;
        }
        live += 1;
        match cell_reached(story, table, (row, col as u32), reached) {
            Some(mark) => to_mark = mark,
            None => return false,
        }
    }
    live > 1 || (live == 1 && to_mark)
}

/// Whether the selection `reached` holds all text of the cell `cell` (row,
/// cell) of the table at `table`; and the last mark in it too?
fn cell_reached(
    story: &DocumentTree,
    table: &BlockPath,
    (row, col): (u32, u32),
    reached: &HashMap<&BlockPath, &RangeTarget>,
) -> Option<bool> {
    let row_of = story.table_at_path(table)?.rows.get(row as usize)?;
    let mut to_mark = false;
    for (i, block) in row_of.cells.get(col as usize)?.blocks.iter().enumerate() {
        let mut path = table.clone();
        path.steps.push(PathStep::Cell { row, col });
        path.steps.push(PathStep::Block(i as u32));
        let Block::Paragraph(p) = block else { continue };
        let t = reached.get(&path)?;
        if t.lo != 0 || (t.hi as usize) < p.text.len() {
            return None;
        }
        to_mark = t.mark;
    }
    Some(to_mark)
}

/// The changes `entries`, records of the one story `story`, make, behind
/// `out`.
fn changes_of(story: &DocumentTree, mut entries: Vec<&RevisionEntry<'_>>, out: &mut Vec<Change>) {
    /* The overlays of a paragraph by where they start, the longer first. */
    for of_block in entries.chunk_by_mut(|a, b| a.at.path == b.at.path) {
        crate::sort::by_key(of_block, |e| match e.at.slot {
            RevisionSlot::Text(_) => (0, e.revision.start, u32::MAX - e.revision.end),
            _ => (1, 0, 0),
        });
    }
    let mut chains: Vec<Chain> = Vec::new();
    for e in entries {
        let Some(piece) = piece_of(story, e) else {
            continue;
        };
        let key = ChangeKey::of(e);
        let path = &e.at.path;
        let container = path.steps.split_last().map_or(&[][..], |(_, c)| c);
        while chains
            .last()
            .is_some_and(|c| !container.starts_with(&c.container))
        {
            chains.pop();
        }
        let holds = |(n, table, row): &&(usize, BlockPath, u32)| {
            let step = container.get(table.steps.len());
            container.starts_with(&table.steps)
                && matches!(step, Some(PathStep::Cell { row: r, .. }) if r == row)
                && out[*n].key == key
        };
        let holder = chains.iter().rev().find_map(|c| c.rows.iter().find(holds));
        if let Some(&(n, ..)) = holder {
            out[n].ids.push(e.id);
            continue;
        }
        if chains.last().is_none_or(|c| c.container != container) {
            chains.push(Chain {
                container: container.to_vec(),
                open: Vec::new(),
                rows: Vec::new(),
            });
        }
        let Some(chain) = chains.last_mut() else {
            continue;
        };
        /* The one that ends behind this block may go on there. */
        chain
            .open
            .retain(|(_, end)| end.block().cmp_doc_order(path).is_ge());
        let n = chain
            .open
            .iter()
            .position(|(n, end)| *end == piece.from && out[*n].key == key);
        let n = match n {
            Some(open) => {
                let n = chain.open[open].0;
                let change = &mut out[n];
                change.ids.push(e.id);
                /* A table's own piece reaches further than its cells'. */
                let behind = match key.formatting {
                    Some((_, Formatted::Table)) => {
                        let path = piece.end.path.cmp_doc_order(&change.end.path);
                        path.then(piece.end.offset.cmp(&change.end.offset)).is_gt()
                    }
                    _ => true,
                };
                if behind {
                    change.end = piece.end;
                }
                change.to_mark = piece.to_mark;
                change.rows = match (change.rows.take(), &piece.row) {
                    (Some((table, first, _)), Some((t, row))) if table == *t => {
                        Some((table, first, *row))
                    }
                    _ => None,
                };
                chain.open[open].1 = piece.to;
                n
            }
            None => {
                out.push(Change {
                    story: e.at.story.clone(),
                    kind: key.kind,
                    ids: vec![e.id],
                    start: piece.start,
                    end: piece.end,
                    to_mark: piece.to_mark,
                    rows: piece.row.clone().map(|(table, row)| (table, row, row)),
                    replaced: false,
                    at: piece.at,
                    key,
                });
                chain.open.push((out.len() - 1, piece.to));
                out.len() - 1
            }
        };
        if let Some((table, row)) = piece.row {
            chain.rows.retain(|(_, t, r)| (t, *r) == (&table, row));
            chain.rows.push((n, table, row));
        }
    }
}

/// `changes` of one story with every deletion and the insertion in its place
/// as one: what the same author typed right behind it or right in front of it
/// (after a Backspace), in the same paragraph. The first two that meet are a
/// pair, whenever they were made; a third one stays alone, and so does an
/// Enter beside a deletion (all measured in Word for the web).
fn with_replacements(story: &DocumentTree, changes: Vec<Change>) -> Vec<Change> {
    use RevisionKind::{Delete, Insert};
    let mut out: Vec<Change> = Vec::with_capacity(changes.len());
    /* The single ones by where they end. */
    let mut single: HashMap<(BlockPath, u32), usize> = HashMap::new();
    for change in changes {
        let of_text = change.rows.is_none() && matches!(change.kind, Insert | Delete);
        let place = |p: &LogicalPos| (p.path.clone(), p.offset);
        /* What starts at the end of a paragraph starts with its mark. */
        let with_text = |p: &LogicalPos| {
            let text = story.paragraph_at_path(&p.path).map(|para| &para.text);
            text.is_some_and(|text| (p.offset as usize) < text.len())
        };
        if of_text
            && let Some(&n) = single.get(&place(&change.start))
            && out[n].kind != change.kind
            && out[n].key.author == change.key.author
            && with_text(&change.start)
        {
            single.remove(&place(&change.start));
            let pair = &mut out[n];
            pair.ids.extend(change.ids);
            pair.end = change.end;
            pair.to_mark = change.to_mark;
            pair.replaced = true;
            continue;
        }
        if of_text && change.end.offset > 0 {
            single.insert(place(&change.end), out.len());
        }
        out.push(change);
    }
    out
}

/// Where the record `e` of `story` is; `None` when the tree does not have it.
fn piece_of(story: &DocumentTree, e: &RevisionEntry<'_>) -> Option<Piece> {
    let path = &e.at.path;
    let pos = |offset| LogicalPos::new(path.clone(), offset);
    if let RevisionSlot::Row { row, .. } = e.at.slot {
        let table = story.table_at_path(path)?;
        let (first, last) = row_bounds(story, path, row)?;
        let end = story.paragraph_at_path(&last)?.text.len() as u32;
        let start = LogicalPos::new(first, 0);
        return Some(Piece {
            from: match row {
                0 => Seam::Block(path.clone()),
                r => Seam::Row(path.clone(), r),
            },
            to: if (row as usize + 1) < table.rows.len() {
                Seam::Row(path.clone(), row + 1)
            } else {
                Seam::Block(bump_last_block_index(path))
            },
            at: start.clone(),
            start,
            end: LogicalPos::new(last, end),
            to_mark: true,
            row: Some((path.clone(), row)),
        });
    }
    if let Some((first, last)) = table_piece(story, e) {
        let end = story.paragraph_at_path(&last)?.text.len() as u32;
        let start = LogicalPos::new(first, 0);
        return Some(Piece {
            from: Seam::Table(path.clone()),
            to: Seam::Table(path.clone()),
            at: start.clone(),
            start,
            end: LogicalPos::new(last, end),
            to_mark: true,
            row: None,
        });
    }
    if matches!(e.at.slot, RevisionSlot::Section | RevisionSlot::BodySection) {
        let end = story.section_ends_at(path)?;
        return Some(Piece {
            from: Seam::Section(path.clone()),
            to: Seam::Section(path.clone()),
            start: end.clone(),
            end: end.clone(),
            to_mark: false,
            row: None,
            at: end,
        });
    }
    let len = e.paragraph?.text.len() as u32;
    let seam = |offset| match offset {
        0 => Seam::Block(path.clone()),
        n => Seam::Inside(path.clone(), n),
    };
    Some(match e.at.slot {
        RevisionSlot::Text(_) => {
            let (start, end) = (e.revision.start.min(len), e.revision.end.min(len));
            Piece {
                from: seam(start),
                to: seam(end),
                start: pos(start),
                end: pos(end),
                to_mark: false,
                row: None,
                at: pos(start),
            }
        }
        RevisionSlot::Mark(_) => {
            /* Up to where the text behind it starts, when that is text. */
            let next = bump_last_block_index(path);
            let behind = story.paragraph_at_path(&next).is_some();
            Piece {
                from: seam(len),
                to: Seam::Block(next.clone()),
                start: pos(len),
                end: match behind {
                    true => LogicalPos::new(next, 0),
                    false => pos(len),
                },
                to_mark: !behind,
                row: None,
                at: pos(len),
            }
        }
        _ => Piece {
            from: Seam::Props(path.clone()),
            to: Seam::Props(bump_last_block_index(path)),
            start: pos(0),
            end: pos(len),
            to_mark: true,
            row: None,
            at: pos(len),
        },
    })
}

/// The first and the last paragraph of what a change of a table, a row or a
/// cell is about; `None` for any other one.
fn table_piece(story: &DocumentTree, e: &RevisionEntry<'_>) -> Option<(BlockPath, BlockPath)> {
    let table = &e.at.path;
    match e.at.slot {
        RevisionSlot::Table => {
            let last = story.table_at_path(table)?.rows.len().checked_sub(1)?;
            let (first, _) = row_bounds(story, table, 0)?;
            Some((first, row_bounds(story, table, last as u32)?.1))
        }
        RevisionSlot::RowProps { row } => row_bounds(story, table, row),
        RevisionSlot::CellProps { row, col } => {
            story.cell_paragraph_bounds(&table.clone().push(PathStep::Cell { row, col }))
        }
        _ => None,
    }
}

/// The first and the last paragraph of row `row` of the table at `table`; a
/// row that shows no cell of its own (all merged with the one above) answers
/// with the paragraphs of its cells all the same.
pub(crate) fn row_bounds(
    story: &DocumentTree,
    table: &BlockPath,
    row: u32,
) -> Option<(BlockPath, BlockPath)> {
    let cells = &story.table_at_path(table)?.rows.get(row as usize)?.cells;
    let bounds = |col: usize| {
        let col = col as u32;
        story.cell_paragraph_bounds(&table.clone().push(PathStep::Cell { row, col }))
    };
    let shows = |col: &usize| cells[*col].props.v_merge != VMergeRole::Continue;
    let mut live: Vec<usize> = (0..cells.len()).filter(shows).collect();
    if live.is_empty() {
        live = (0..cells.len()).collect();
    }
    Some((bounds(*live.first()?)?.0, bounds(*live.last()?)?.1))
}
