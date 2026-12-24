//! Issue #47 — where everything went when tracked changes were resolved.
//!
//! The resolver ([`DocumentTree::resolve_revisions_mapped`]) writes down what
//! it does to the blocks, the rows and the bytes of each story
//! ([`StoryMap`]); this module answers, from those notes alone, where a
//! position of the document before stands in the document after, and back.
//! There is no second reading of what a change does to the document: a new
//! kind of change the resolver learns moves positions here by construction,
//! or by one note it writes.
//!
//! Who asks: the review views ([`crate::ReviewLens`]: the page shows the
//! resolved document, the selection and every address on the wire speak of
//! the stored one) and a command that resolves changes and must leave the
//! caret where it was.

use std::borrow::Cow;
use std::collections::HashMap;

use crate::hidden_text::{Gaps, SeamSide};
use crate::stories::StoryRef;
use crate::text_remap::TextEdit;
use crate::{
    Block, BlockPath, DocumentTree, LogicalPos, PathStep, RangeTarget, first_paragraph_in_blocks,
    last_paragraph_in_blocks,
};

/// What became of one block of a container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockFate {
    Stays,
    /// It lost its mark: the `len` bytes left of its text run on into the
    /// block behind it.
    RunsOn {
        len: u32,
    },
    /// It went, and the block behind it stands in its place.
    Goes,
    /// A table went that was alone in its container: an empty paragraph
    /// stands in its place.
    Replaced,
}

/// What a position of the resolved document is asked for. Where text went,
/// several stored positions stand at one shown place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// A caret: beside the character in front of it, at the start of a
    /// paragraph beside the one behind it. What is typed there shows there.
    Caret,
    /// Where a range starts: right in front of the character behind it.
    Start,
    /// Where a range ends: right behind the character in front of it.
    End,
}

/// Where a position stands after a resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedAt {
    pub pos: LogicalPos,
    /// `false`: what stood there went (it was inside removed text, a removed
    /// paragraph, row or table), `pos` is the place it left.
    pub exact: bool,
}

/// Where the positions of every story went; a story without changes of its
/// own kept them.
#[derive(Debug, Clone, Default)]
pub struct ResolveMap {
    stories: HashMap<StoryRef, StoryMap>,
}

/// The notes of one story. Every key is a path of the STORED story.
#[derive(Debug, Clone, Default)]
pub(crate) struct StoryMap {
    /// Per paragraph: the bytes that went.
    cuts: HashMap<Vec<PathStep>, Gaps>,
    /// Per container (the steps leading into it) whose list of blocks
    /// changed.
    lists: HashMap<Vec<PathStep>, BlockList>,
    /// Per table that lost rows and stayed: the stored rows it still has.
    rows: HashMap<Vec<PathStep>, Vec<u32>>,
}

/// The stored blocks of a container that still show, in order.
#[derive(Debug, Clone)]
struct BlockList {
    parts: Vec<Part>,
}

/// One stored block that still shows.
#[derive(Debug, Clone, Copy)]
struct Part {
    /// Its stored index.
    block: u32,
    /// The index of the shown block it is, or is part of.
    shown: u32,
    /// Where its text starts in that block (paragraphs that lost their marks
    /// share one).
    start: u32,
    /// [`BlockFate::Replaced`].
    replaced: bool,
}

impl BlockList {
    /// The part that is stored block `block`; `Err`: the shown index of the
    /// block standing where it was.
    fn of_stored(&self, block: u32) -> Result<&Part, u32> {
        let n = self.parts.partition_point(|p| p.block < block);
        match self.parts.get(n) {
            Some(p) if p.block == block => Ok(p),
            Some(p) => Err(p.shown),
            None => Err(self.parts.last().map_or(0, |p| p.shown + 1)),
        }
    }

    /// The parts of shown block `shown`.
    fn of_shown(&self, shown: u32) -> &[Part] {
        let lo = self.parts.partition_point(|p| p.shown < shown);
        let hi = self.parts.partition_point(|p| p.shown <= shown);
        &self.parts[lo..hi]
    }
}

impl StoryMap {
    /// Whether the paragraph at `path` lost some of its text.
    pub(crate) fn lost_text(&self, path: &BlockPath) -> bool {
        self.cuts.contains_key(&path.steps)
    }

    /// `edits`, the removals the resolver made in the paragraph at `path`,
    /// from its end.
    pub(crate) fn text_went(&mut self, path: &BlockPath, edits: &[TextEdit]) {
        let gaps: Vec<(u32, u32)> = edits
            .iter()
            .rev()
            .filter(|e| e.removed > 0)
            .map(|e| (e.at, e.at + e.removed))
            .collect();
        if !gaps.is_empty() {
            self.cuts.insert(path.steps.clone(), Gaps::new(gaps));
        }
    }

    /// Rows `gone` (ascending) of the `rows` of the table at `table` went.
    pub(crate) fn rows_went(&mut self, table: &BlockPath, rows: u32, gone: &[u32]) {
        let left = (0..rows)
            .filter(|r| gone.binary_search(r).is_err())
            .collect();
        self.rows.insert(table.steps.clone(), left);
    }

    /// What became of the blocks of `container`, its LAST block first.
    pub(crate) fn blocks_moved(&mut self, container: &[PathStep], fates: Vec<BlockFate>) {
        if fates.iter().all(|f| *f == BlockFate::Stays) {
            return;
        }
        let mut parts = Vec::with_capacity(fates.len());
        let (mut shown, mut start) = (0u32, 0u32);
        for (block, fate) in fates.into_iter().rev().enumerate() {
            let part = Part {
                block: block as u32,
                shown,
                start,
                replaced: fate == BlockFate::Replaced,
            };
            match fate {
                BlockFate::Goes => {}
                BlockFate::RunsOn { len } => {
                    parts.push(part);
                    start = start.saturating_add(len);
                }
                BlockFate::Stays | BlockFate::Replaced => {
                    parts.push(part);
                    shown += 1;
                    start = 0;
                }
            }
        }
        self.lists.insert(container.to_vec(), BlockList { parts });
    }

    fn is_identity(&self) -> bool {
        self.cuts.is_empty() && self.lists.is_empty() && self.rows.is_empty()
    }

    /// Where the stored position `pos` stands in `after`, the resolved story.
    fn place(&self, after: &DocumentTree, pos: &LogicalPos) -> PlacedAt {
        let steps = &pos.path.steps;
        let mut out: Vec<PathStep> = Vec::with_capacity(steps.len());
        let mut d = 0;
        while let Some(&PathStep::Block(block)) = steps.get(d) {
            let part = match self.lists.get(&steps[..d]).map(|l| l.of_stored(block)) {
                None => (block, 0, false),
                Some(Ok(p)) => (p.shown, p.start, p.replaced),
                Some(Err(n)) => return left_behind(after, out, n),
            };
            let (shown, start, replaced) = part;
            out.push(PathStep::Block(shown));
            let Some(&step) = steps.get(d + 1) else {
                let gaps = self.cuts.get(steps.as_slice());
                let (offset, inside) = match gaps {
                    Some(g) => (g.to_visible(pos.offset), g.around(pos.offset).is_some()),
                    None => (pos.offset, false),
                };
                return PlacedAt {
                    pos: LogicalPos::new(BlockPath { steps: out }, start.saturating_add(offset)),
                    exact: !inside && !replaced,
                };
            };
            let PathStep::Cell { row, col } = step else {
                break;
            };
            if replaced {
                return PlacedAt {
                    pos: LogicalPos::new(BlockPath { steps: out }, 0),
                    exact: false,
                };
            }
            let row = match self.rows.get(&steps[..=d]) {
                None => row,
                Some(left) => match left.binary_search(&row) {
                    Ok(r) => r as u32,
                    /* The row went: the start of the one standing there, else
                    the end of the one in front of it. */
                    Err(r) => {
                        let table = BlockPath { steps: out };
                        return PlacedAt {
                            pos: beside_row(after, &table, r as u32, left.len() as u32),
                            exact: false,
                        };
                    }
                },
            };
            out.push(PathStep::Cell { row, col });
            d += 2;
        }
        PlacedAt {
            pos: pos.clone(),
            exact: false,
        }
    }

    /// The stored position that shows as `pos`.
    fn stored(&self, pos: &LogicalPos, reach: Reach) -> LogicalPos {
        let steps = &pos.path.steps;
        let mut out: Vec<PathStep> = Vec::with_capacity(steps.len());
        let mut d = 0;
        while let Some(&PathStep::Block(shown)) = steps.get(d) {
            let parts = self.lists.get(&out).map(|l| l.of_shown(shown));
            let Some(&step) = steps.get(d + 1) else {
                let (block, start) = match parts {
                    None | Some([]) => (shown, 0),
                    Some(parts) => part_at(parts, pos.offset, reach),
                };
                out.push(PathStep::Block(block));
                let local = pos.offset - start;
                let offset = match self.cuts.get(&out) {
                    None => local,
                    Some(g) => g.to_stored(local, seam_side(pos.offset, reach)),
                };
                return LogicalPos::new(BlockPath { steps: out }, offset);
            };
            out.push(PathStep::Block(
                parts.and_then(<[Part]>::first).map_or(shown, |p| p.block),
            ));
            let PathStep::Cell { row, col } = step else {
                break;
            };
            let row = self
                .rows
                .get(&out)
                .map_or(row, |left| left.get(row as usize).copied().unwrap_or(row));
            out.push(PathStep::Cell { row, col });
            d += 2;
        }
        pos.clone()
    }

    /// Where the character at `pos` stands; `None` when it went.
    fn place_char(&self, after: &DocumentTree, pos: &LogicalPos) -> Option<LogicalPos> {
        let gone = self.cuts.get(&pos.path.steps).is_some_and(|g| {
            g.ranges()
                .iter()
                .any(|&(lo, hi)| lo <= pos.offset && pos.offset < hi)
        });
        let placed = self.place(after, pos);
        (placed.exact && !gone).then_some(placed.pos)
    }
}

/// The part of a paragraph made of `parts` that `offset` of it is in, and
/// where that part starts.
fn part_at(parts: &[Part], offset: u32, reach: Reach) -> (u32, u32) {
    /* In front of `offset`: the part its last character is in. Behind it (and
    for a caret at the very start): the one its next character is in. */
    let n = match seam_side(offset, reach) {
        SeamSide::Before => parts.partition_point(|p| p.start < offset),
        SeamSide::After => parts.partition_point(|p| p.start <= offset),
    };
    let p = &parts[n.max(1) - 1];
    (p.block, p.start)
}

/// Which end of what went a position with `reach` at `offset` of a shown
/// paragraph means.
fn seam_side(offset: u32, reach: Reach) -> SeamSide {
    match reach {
        Reach::Start => SeamSide::After,
        Reach::Caret if offset == 0 => SeamSide::After,
        Reach::Caret | Reach::End => SeamSide::Before,
    }
}

/// The place a block left in the container `into` of `after`: the start of
/// the paragraph that stands at `n` now, else the end of the one in front,
/// else the nearest one inside a table there.
fn left_behind(after: &DocumentTree, into: Vec<PathStep>, n: u32) -> PlacedAt {
    let at = |n: u32| {
        BlockPath {
            steps: into.clone(),
        }
        .push(PathStep::Block(n))
    };
    let end = |path: BlockPath| {
        let len = after.paragraph_at_path(&path).map_or(0, |p| p.text.len());
        LogicalPos::new(path, len as u32)
    };
    let here = at(n);
    let front = n.checked_sub(1).map(at);
    let pos = if after.paragraph_at_path(&here).is_some() {
        LogicalPos::new(here, 0)
    } else if let Some(front) = front
        .clone()
        .filter(|p| after.paragraph_at_path(p).is_some())
    {
        end(front)
    } else if let Some(p) = first_in_table(after, &here) {
        LogicalPos::new(p, 0)
    } else if let Some(p) = front.and_then(|p| last_in_table(after, &p)) {
        end(p)
    } else {
        LogicalPos::new(here, 0)
    };
    PlacedAt { pos, exact: false }
}

/// The start of row `row` of the table at `table`; behind its last row, the
/// end of that.
fn beside_row(after: &DocumentTree, table: &BlockPath, row: u32, rows: u32) -> LogicalPos {
    let cells = |r: u32| {
        after
            .table_at_path(table)
            .and_then(|t| t.rows.get(r as usize))
            .map_or(0, |r| r.cells.len() as u32)
    };
    let blocks = |row: u32, col: u32| -> Option<(BlockPath, &[Block])> {
        let t = after.table_at_path(table)?;
        let cell = t.rows.get(row as usize)?.cells.get(col as usize)?;
        let base = table.clone().push(PathStep::Cell { row, col });
        Some((base, cell.blocks.as_slice()))
    };
    if row < rows {
        let first = (0..cells(row)).find_map(|col| {
            let (base, blocks) = blocks(row, col)?;
            first_paragraph_in_blocks(blocks, &base)
        });
        if let Some(path) = first {
            return LogicalPos::new(path, 0);
        }
    }
    let row = rows.saturating_sub(1).min(row);
    let last = (0..cells(row)).rev().find_map(|col| {
        let (base, blocks) = blocks(row, col)?;
        last_paragraph_in_blocks(blocks, &base)
    });
    match last {
        Some(path) => {
            let len = after.paragraph_at_path(&path).map_or(0, |p| p.text.len());
            LogicalPos::new(path, len as u32)
        }
        None => LogicalPos::new(table.clone(), 0),
    }
}

fn first_in_table(doc: &DocumentTree, table: &BlockPath) -> Option<BlockPath> {
    crate::first_cell_paragraph_path(doc.table_at_path(table)?, table)
}

fn last_in_table(doc: &DocumentTree, table: &BlockPath) -> Option<BlockPath> {
    crate::last_cell_paragraph_path(doc.table_at_path(table)?, table)
}

impl ResolveMap {
    pub(crate) fn insert(&mut self, at: StoryRef, map: StoryMap) {
        if !map.is_identity() {
            self.stories.insert(at, map);
        }
    }

    /// Nothing moved: every position is where it was.
    pub fn is_identity(&self) -> bool {
        self.stories.is_empty()
    }

    /// The story of the resolved document `after` that the story `at` of the
    /// document before is; `None` when it went (a text box whose anchor did).
    pub fn story_after(&self, after: &DocumentTree, at: &StoryRef) -> Option<StoryRef> {
        let mut out = StoryRef::of(at.root.clone());
        for (n, (host, byte)) in at.boxes.iter().enumerate() {
            let anchor = LogicalPos::new(host.clone(), *byte);
            let outer = StoryRef {
                root: at.root.clone(),
                boxes: at.boxes[..n].to_vec(),
            };
            let to = match self.stories.get(&outer) {
                None => anchor,
                Some(map) => map.place_char(&*tree(after, &out)?, &anchor)?,
            };
            out.boxes.push((to.path, to.offset));
        }
        Some(out)
    }

    /// The story of the document before that shows as `at`.
    pub fn story_before(&self, at: &StoryRef) -> StoryRef {
        let mut out = StoryRef::of(at.root.clone());
        for (host, byte) in &at.boxes {
            let anchor = LogicalPos::new(host.clone(), *byte);
            let from = match self.stories.get(&out) {
                None => anchor,
                Some(map) => map.stored(&anchor, Reach::Start),
            };
            out.boxes.push((from.path, from.offset));
        }
        out
    }

    /// The stories something went from, each as the document before names it
    /// and as `after` does, the last of `after` first: what is written into
    /// one of them moves the address of none that is still to come.
    pub fn changed_stories(&self, after: &DocumentTree) -> Vec<(StoryRef, StoryRef)> {
        let now = after.story_refs();
        let place = |at: &StoryRef| now.iter().position(|r| r == at);
        let mut out: Vec<_> = self
            .stories
            .keys()
            .filter_map(|at| {
                let is = self.story_after(after, at)?;
                Some((place(&is), at.clone(), is))
            })
            .collect();
        crate::sort::by_key(&mut out, |(place, ..)| std::cmp::Reverse(*place));
        out.into_iter().map(|(_, was, is)| (was, is)).collect()
    }

    /// Where the position `pos` of the story `at` of the document before
    /// stands in `after` (rooted in the same story there,
    /// [`Self::story_after`]).
    pub fn after(&self, after: &DocumentTree, at: &StoryRef, pos: &LogicalPos) -> PlacedAt {
        let whole = || PlacedAt {
            pos: pos.clone(),
            exact: true,
        };
        let Some(map) = self.stories.get(at) else {
            return whole();
        };
        self.story_after(after, at)
            .and_then(|story| Some(map.place(&*tree(after, &story)?, pos)))
            .unwrap_or_else(whole)
    }

    /// The position of the story `at` of the document before that shows as
    /// `pos` in the document after.
    pub fn before(&self, at: &StoryRef, pos: &LogicalPos, reach: Reach) -> LogicalPos {
        match self.stories.get(at) {
            None => pos.clone(),
            Some(map) => map.stored(pos, reach),
        }
    }

    /// The rows `rows` (first, last) of the table at `table` of the story
    /// `at` in the document `after`: its path there and the ones of them it
    /// still has; `None` when the table or all of them went.
    pub fn rows_after(
        &self,
        after: &DocumentTree,
        at: &StoryRef,
        table: &BlockPath,
        rows: (u32, u32),
    ) -> Option<(BlockPath, (u32, u32))> {
        let placed = self.after(after, at, &LogicalPos::new(table.clone(), 0));
        if !placed.exact {
            return None;
        }
        let left = self.stories.get(at).and_then(|m| m.rows.get(&table.steps));
        let rows = match left {
            None => rows,
            Some(left) => {
                let lo = left.partition_point(|&r| r < rows.0) as u32;
                let hi = left.partition_point(|&r| r <= rows.1) as u32;
                (lo, hi.checked_sub(1).filter(|&hi| hi >= lo)?)
            }
        };
        Some((placed.pos.path, rows))
    }

    /// [`Self::rows_after`] the other way: the rows of the document before
    /// from the one that shows as `rows.0` to the one that shows as `rows.1`.
    pub fn rows_before(
        &self,
        at: &StoryRef,
        table: &BlockPath,
        rows: (u32, u32),
    ) -> (BlockPath, (u32, u32)) {
        let path = self
            .before(at, &LogicalPos::new(table.clone(), 0), Reach::Start)
            .path;
        let left = self.stories.get(at).and_then(|m| m.rows.get(&path.steps));
        let stored = |row: u32| left.map_or(row, |l| l.get(row as usize).copied().unwrap_or(row));
        let rows = (stored(rows.0), stored(rows.1));
        (path, rows)
    }

    /// What `targets`, parts of the story `at` of the document before, are in
    /// `after`: a paragraph that went is none, and the parts of those that
    /// run on into each other are one.
    pub fn targets_after(
        &self,
        after: &DocumentTree,
        at: &StoryRef,
        targets: &[RangeTarget],
    ) -> Vec<RangeTarget> {
        let mut out: Vec<RangeTarget> = Vec::with_capacity(targets.len());
        for t in targets {
            let place = |offset| self.after(after, at, &LogicalPos::new(t.path.clone(), offset));
            let start = place(0);
            if !start.exact {
                continue;
            }
            let part = RangeTarget {
                path: start.pos.path,
                lo: place(t.lo).pos.offset,
                hi: place(t.hi).pos.offset,
                mark: t.mark,
            };
            match out.last_mut().filter(|last| last.path == part.path) {
                Some(last) => (last.hi, last.mark) = (part.hi, part.mark),
                None => out.push(part),
            }
        }
        out
    }
}

/// The story `at` of `doc` as a tree of its own.
pub(crate) fn tree<'a>(doc: &'a DocumentTree, at: &StoryRef) -> Option<Cow<'a, DocumentTree>> {
    if at.is_body() {
        Some(Cow::Borrowed(doc))
    } else {
        doc.story_tree(at).map(Cow::Owned)
    }
}
