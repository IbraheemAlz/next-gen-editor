//! Issue #561 — deleting a range whose two ends sit in different
//! containers of one story (a body paragraph and a table cell, two cells,
//! a cell and a nested table inside it), and the plain text of any range.
//! Issue #615 — such a range snaps to WHOLE ROWS of every table it enters,
//! and Delete clears those rows where Backspace / Cut remove them.
//!
//! The rules, pinned from the clean-room cursor memo
//! (`plans/cleanroom/memos/onlyoffice-cursor-memo.md` §6 / §7),
//! `plans/UX_BEHAVIOR_SPEC.md` §IV.10 / §V.1 and the Word for the web
//! oracle (#615, 2026-12-23: `Before` + a 3 x 3 table, Shift+click in b2):
//!
//! - **A range entering a table from outside snaps to whole rows**
//!   ([`DocumentTree::snap_range_to_rows`], memo §6: "if the selection
//!   also spans blocks outside the table, the table contributes whole
//!   rows"): an end inside a table the other end is not in moves to the
//!   start (the range's start) or the end (the range's end) of its row of
//!   that table, at whichever depth the two ends part. The engine's
//!   selection stores the snapped range, so the overlay, the clipboard and
//!   every command see it; the deletion snaps again (idempotent), so an
//!   explicit range acts the same. Two ends inside ONE table (different
//!   cells) are a cell selection and are not snapped.
//! - **Delete and a replace clear, Backspace / Cut remove** ([`RowDelete`]):
//!   the rows of a table the range ENTERS (one end inside it) are cleared
//!   by Delete and by every replace (typing, paste, Enter, an IME commit:
//!   Word for the web 2026-12-24, #756) — every cell keeps one empty
//!   paragraph, its end-of-cell mark, the rows stay — and removed by
//!   Backspace and Cut; a table left with no rows goes. A table the range
//!   brackets (neither end inside it) is removed by all of them. The
//!   replacement goes in where the range's start landed: behind the head
//!   that stayed, else in the first cleared cell.
//! - **A body paragraph the range covers whole goes with its mark**: a
//!   range that starts at the very start of the paragraph before the
//!   table it enters takes that paragraph's mark too (the range runs past
//!   it), so the paragraph is removed — unless its mark ends a section, or
//!   nothing would be left to hold the caret (the table went whole and no
//!   paragraph follows it). Started mid-paragraph, the head stays.
//! - **Deletion never crosses a cell boundary** (memo §7). Two paragraphs
//!   merge only when they share a container (the same-container rule of
//!   [`DocumentTree::delete_range`]); a body paragraph never merges with a
//!   cell's, nor one cell's with another's. The text the range covers is
//!   removed from every paragraph it reaches — the same paragraphs, in the
//!   same document order, as [`DocumentTree::range_targets`] (issue #509).
//! - Inside ONE table (a Tab-selected cell's content, an explicit range
//!   across its cells): a cell the range covers only in part loses the
//!   covered text (its own paragraphs merge as in any container); a cell
//!   it covers whole keeps one empty paragraph; a row it covers whole is
//!   removed, and a table it covers whole too. A table that is the WHOLE
//!   range (a Tab-selected cell holding only a nested table) is replaced
//!   by an empty paragraph, the caret's home.
//! - A **`TABLE_CELLS` rectangle** clears its cells ([`Self::clear_cell_rect`]):
//!   Word's Delete over a cell selection empties the cells and keeps them.
//!   Issue #757 — a rectangle over EVERY cell of the table
//!   ([`Table::is_covered_by`]) is the table itself for Backspace (and
//!   Cut), which removes it ([`Self::delete_whole_table`]): Word for the
//!   web and Google Docs both do (oracle row C9). Delete still clears it,
//!   and a replace (typing, a paste) clears it and fills its first cell.
//! - Review mode: the tracked twin (`try_tracked_delete_range_rows`,
//!   issue #365) marks every row a range entering a table touches deleted
//!   for Backspace; for Delete and a replace it marks the text of those
//!   rows' cells deleted instead, so accepting it clears the cells like
//!   the untracked edit.
//!
//! Every edit goes through the tree's existing primitives — the
//! same-container [`DocumentTree::delete_range`] (section-marker fold,
//! anchor remap) and the block / table-cell anchor remaps of
//! `block_remap` — so comment anchors follow the text. A paragraph the
//! deletion has to create is minted through [`DocumentTree::new_paragraph`]
//! (issue #560).

use crate::Vector;

use crate::{
    Block, BlockPath, CellMove, DocumentTree, GridRect, InlineKind, LogicalPos, NoteLabels,
    ObjectText, PathStep, RangeTarget, ReviewStamp, RevisionKind, Table, VMergeRole, envelope,
    order_positions, replace_block_in_top, row_extents, same_parent, text_input::PAGE_BREAK,
    visible_pieces,
};

/// Issue #615 — what a range deletion does with the rows of a table the
/// range ENTERS from outside (one end inside the table, the other outside
/// it; the range snaps to whole rows of it, [`DocumentTree::snap_range_to_rows`]).
/// Word for the web: Delete and a replace (issue #756) clear them,
/// Backspace / Cut remove them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowDelete {
    /// Backspace and Cut: the rows go; a table left with no rows goes.
    #[default]
    Remove,
    /// Delete and every replace of the selection (typing, paste, Enter, an
    /// IME commit): every cell of the rows is cleared to one empty
    /// paragraph (its end-of-cell mark); the rows stay.
    Clear,
}

impl RowDelete {
    /// The intent of a key over a selection: Delete (`forward`) clears,
    /// Backspace — and Cut, which the shell sends as one — removes.
    pub fn for_key(forward: bool) -> Self {
        if forward { Self::Clear } else { Self::Remove }
    }
}

/// What a deletion did to a table it reached.
enum TableCut {
    /// The range covered every row: the caller removes the table.
    Whole,
    /// Rows and / or cell text went; the position the range's start now
    /// sits at, inside the table.
    Kept(LogicalPos),
}

/// The path of block `idx` of the container `c` leads into.
pub(crate) fn child(c: &[PathStep], idx: u32) -> BlockPath {
    let mut steps = c.to_vec();
    steps.push(PathStep::Block(idx));
    BlockPath { steps }
}

/// The block index `pos` sits under at depth `d` (its step `d`).
fn block_index_at(pos: &LogicalPos, d: usize) -> Option<u32> {
    match pos.path.steps.get(d)? {
        PathStep::Block(i) => Some(*i),
        PathStep::Cell { .. } => None,
    }
}

/// The cell `pos` sits in at depth `d` (its step `d`).
fn cell_at(pos: &LogicalPos, d: usize) -> Option<(u32, u32)> {
    match pos.path.steps.get(d)? {
        PathStep::Cell { row, col } => Some((*row, *col)),
        PathStep::Block(_) => None,
    }
}

/// Where two ordered ends of a range part at two different blocks of one
/// container: `(d, i, j)` — the container is `start.path.steps[..d]`, the
/// start lies under its block `i`, the end under block `j > i`. `None`
/// inside one paragraph, across the cells of one table (a cell
/// selection), or for a malformed pair.
fn parting_blocks(start: &LogicalPos, end: &LogicalPos) -> Option<(usize, u32, u32)> {
    let (ss, es) = (&start.path.steps, &end.path.steps);
    let d = ss.iter().zip(es).take_while(|(a, b)| a == b).count();
    match (ss.get(d)?, es.get(d)?) {
        (PathStep::Block(i), PathStep::Block(j)) if i < j => Some((d, *i, *j)),
        _ => None,
    }
}

impl Table {
    /// Issue #757 — `rect` (grid rows by GRID columns, the `TABLE_CELLS`
    /// selection's rectangle) covers EVERY cell of the table: all its rows,
    /// and in each of them every cell whole, wherever a ragged row starts
    /// or ends. `false` for a table with no cell.
    pub fn is_covered_by(&self, rect: GridRect) -> bool {
        let last_row = self.rows.len().saturating_sub(1);
        rect.top == 0
            && rect.bottom as usize >= last_row
            && self.rows.iter().any(|r| !r.cells.is_empty())
            && self
                .rows
                .iter()
                .flat_map(row_extents)
                .all(|(_, start, span)| {
                    start >= rect.left as usize && start + span - 1 <= rect.right as usize
                })
    }
}

impl DocumentTree {
    /// Issue #757 — Backspace over a selection of every cell of the table
    /// at `table` (any depth): the table goes, and the caret with it to
    /// the start of the paragraph after it; with none there, to the
    /// nearest place that can hold it — the first cell of a table that
    /// follows, else the end of the paragraph before. Where neither can
    /// (nothing is left in the container, or in the table's section: issue
    /// #1104; or a table precedes: two tables never become adjacent and a
    /// cell never ends in one) an empty paragraph is put in the table's
    /// place. `None`, nothing changed, when `table` addresses no table.
    pub fn delete_whole_table(&self, table: &BlockPath) -> Option<(Self, LogicalPos)> {
        self.table_at_path(table)?;
        let (PathStep::Block(i), c) = table.steps.split_last()? else {
            return None;
        };
        let i = *i;
        let before = i.checked_sub(1).map(|p| child(c, p));
        let after = child(c, i + 1);
        let last = self.block_at(&after).is_none();
        let fresh = self.paragraph_at_path(&after).is_none()
            && match &before {
                Some(before) => self
                    .paragraph_at_path(before)
                    .is_none_or(|p| last && p.section_end.is_some()),
                None => last,
            };
        let insert = if fresh {
            vec![Block::Paragraph(self.new_paragraph())]
        } else {
            Vec::new()
        };
        let (doc, caret) =
            self.without_table(table, |doc| doc.splice_container(c, i, 1, insert))?;
        Some((doc.with_list_markers_refreshed(), caret))
    }

    /// What `take_out` makes of this tree by removing the table at `table`,
    /// and the position its place has now. Issue #866 — a bookmark that only
    /// starts or ends in the table closes up there.
    pub(crate) fn without_table(
        &self,
        table: &BlockPath,
        take_out: impl FnOnce(&Self) -> Option<Self>,
    ) -> Option<(Self, LogicalPos)> {
        let (PathStep::Block(i), c) = table.steps.split_last()? else {
            return None;
        };
        let ends = |doc: &Self| Some((doc.first_position_in(table)?, doc.last_position_in(table)?));
        let lifted = ends(self).and_then(|(from, to)| self.lift_bookmarks(&from, &to, false));
        let (host, bookmarks) = lifted.unwrap_or_else(|| (self.clone(), Vec::new()));
        let doc = take_out(&host)?;
        let caret = doc
            .first_position_in(table)
            .or_else(|| doc.last_position_in(&child(c, i.checked_sub(1)?)))
            .unwrap_or_else(|| LogicalPos::new(table.clone(), 0));
        Some((doc.set_down_bookmarks(&caret, bookmarks), caret))
    }

    /// Epic #555 row 28 — whether Delete at the paragraph at `para` removes
    /// it: an EMPTY paragraph right above a table whose mark ends no section
    /// (the break would go with it) and is not recorded as deleted already.
    pub fn is_empty_paragraph_above_table(&self, para: &BlockPath) -> bool {
        self.paragraph_at_path(para).is_some_and(|p| {
            p.text.is_empty()
                && p.section_end.is_none()
                && !p
                    .mark_revisions
                    .iter()
                    .any(|r| matches!(r.kind, RevisionKind::Delete | RevisionKind::MoveFrom))
        }) && self.next_table_first_paragraph(para).is_some()
    }

    /// Issue #756 (Word for the web, 2026-12-24) — Delete in the EMPTY
    /// paragraph at `para` right above a table
    /// ([`Self::is_empty_paragraph_above_table`]): the paragraph goes
    /// ([`Self::join_paragraph_into_next_table`]: nothing in it is lost, the
    /// table moves up into its slot) and the caret lands at the END of the
    /// paragraph above it; with none there — the table starts its story or
    /// cell, or follows another table — at the start of the table's first
    /// cell. With `review` its mark is recorded as deleted instead, which
    /// removes the paragraph once accepted (issue #755) — except a mark
    /// that reviewer inserted: that paragraph goes at once. `None`, nothing
    /// changed, for any other paragraph.
    pub fn remove_empty_paragraph_above_table(
        &self,
        para: &BlockPath,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<(Self, LogicalPos)> {
        if !self.is_empty_paragraph_above_table(para) {
            return None;
        }
        let (PathStep::Block(i), c) = para.steps.split_last()? else {
            return None;
        };
        let inserted_by = |author: &str| {
            self.paragraph_at_path(para).is_some_and(|p| {
                p.mark_revisions
                    .iter()
                    .any(|r| r.kind == RevisionKind::Insert && r.author == author)
            })
        };
        let (doc, first_cell) = match review {
            Some(stamp) if !inserted_by(stamp.author) => (
                self.with_mark_recorded_deleted(para, stamp)?,
                LogicalPos::new(self.next_table_first_paragraph(para)?, 0),
            ),
            _ => self.join_paragraph_into_next_table(para)?,
        };
        let above = i
            .checked_sub(1)
            .map(|above| child(c, above))
            .filter(|above| doc.paragraph_at_path(above).is_some());
        let caret = above.map_or(first_cell, |above| doc.end_position_of(&above));
        Some((doc, caret))
    }

    /// Issue #615 — the range `[start, end]` (either order; returned
    /// ordered) snapped to WHOLE ROWS of every table it enters from
    /// outside (memo §6; Word for the web, #615): where the two ends part
    /// at two blocks of one container — the body, a cell, at any depth —
    /// an end that lies inside a table among those blocks moves to the
    /// start (the range's start) or the end (the range's end) of its row
    /// of that table: the deep first paragraph of the row's first cell,
    /// offset 0, or the end of the deep last paragraph of its last cell
    /// (vertically merged continuations skipped, as everywhere). Ends in
    /// one paragraph, one container, or different cells of ONE table (a
    /// cell selection) come back unchanged; snapping a snapped range is a
    /// no-op. The engine's selection and [`Self::delete_range_at`] both go
    /// through it.
    pub fn snap_range_to_rows(
        &self,
        start: LogicalPos,
        end: LogicalPos,
    ) -> (LogicalPos, LogicalPos) {
        let (mut start, mut end) = order_positions(start, end);
        let Some((d, i, j)) = parting_blocks(&start, &end) else {
            return (start, end);
        };
        let container = start.path.steps[..d].to_vec();
        if let Some((row, _)) = cell_at(&start, d + 1)
            && let Some(edge) = self.row_edge(&child(&container, i), row, false)
        {
            start = edge;
        }
        if let Some((row, _)) = cell_at(&end, d + 1)
            && let Some(edge) = self.row_edge(&child(&container, j), row, true)
        {
            end = edge;
        }
        (start, end)
    }

    /// Issue #561 — [`Self::delete_range`] and where the caret goes: the
    /// position the range's start now sits at, which is also where a
    /// replacement (typing over the selection, a paste) is inserted. For a
    /// range inside one container that is the start itself; across
    /// containers the start's own table may be gone (a Tab-selected cell
    /// whose content begins with a nested table), and the range snaps to
    /// whole rows of a table it enters (issue #615), whose rows `rows`
    /// clears (Delete, a replace) or removes (Backspace, Cut).
    pub fn delete_range_at(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        rows: RowDelete,
    ) -> (Self, LogicalPos) {
        let (start, end) = order_positions(start, end);
        if start.path == end.path || same_parent(&start.path, &end.path) {
            return (self.delete_range(start.clone(), end), start);
        }
        self.delete_across_containers(&start, &end, rows)
            .unwrap_or_else(|| (self.clone(), start))
    }

    /// The cross-container branch of [`Self::delete_range_at`]: both ends
    /// (ordered) address paragraphs in different containers. `None` when
    /// either end addresses no paragraph or the paths do not meet in one
    /// container (nothing is deleted then). The range is snapped to whole
    /// rows first (issue #615).
    pub(crate) fn delete_across_containers(
        &self,
        start: &LogicalPos,
        end: &LogicalPos,
        rows: RowDelete,
    ) -> Option<(Self, LogicalPos)> {
        self.paragraph_at_path(&start.path)?;
        self.paragraph_at_path(&end.path)?;
        let (start, end) = self.snap_range_to_rows(start.clone(), end.clone());
        /* Issue #866 — the bookmarks in the range, as `delete_range` does. */
        let Some((doc, ends)) = self.lift_bookmarks(&start, &end, false) else {
            return self.delete_across(&start, &end, rows);
        };
        let (doc, caret) = doc.delete_across(&start, &end, rows)?;
        Some((doc.set_down_bookmarks(&caret, ends), caret))
    }

    /// [`Self::delete_across_containers`] of a snapped range, bookmarks
    /// settled.
    fn delete_across(
        &self,
        start: &LogicalPos,
        end: &LogicalPos,
        rows: RowDelete,
    ) -> Option<(Self, LogicalPos)> {
        let (ss, es) = (&start.path.steps, &end.path.steps);
        let k = ss.iter().zip(es).take_while(|(a, b)| a == b).count();
        /* The container both ends live in: where they part at two blocks,
        it is the one holding those blocks; where they part at two cells of
        one table, it is the one holding that table. */
        let c = match (ss.get(k)?, es.get(k)?) {
            (PathStep::Block(_), PathStep::Block(_)) => &ss[..k],
            (PathStep::Cell { .. }, PathStep::Cell { .. }) => &ss[..k.checked_sub(1)?],
            _ => return None,
        };
        let (doc, caret) = self.delete_between(c, start, end, rows)?;
        Some((doc.with_list_markers_refreshed(), caret))
    }

    /// Delete `[from, to]` inside the container `c` leads into (the body or
    /// a cell's block list); both ends address paragraphs at or below it,
    /// `from` first. Returns the tree and where `from` landed. A table the
    /// range enters from outside (one end inside it, the range snapped to
    /// its whole rows by the caller) has those rows cleared or removed
    /// per `rows` (issue #615); inside one table (`i == j`) the #561 rules
    /// hold whatever `rows` says.
    fn delete_between(
        &self,
        c: &[PathStep],
        from: &LogicalPos,
        to: &LogicalPos,
        rows: RowDelete,
    ) -> Option<(Self, LogicalPos)> {
        let d = c.len();
        let i = block_index_at(from, d)?;
        let j = block_index_at(to, d)?;
        let from_direct = from.path.steps.len() == d + 1;
        let to_direct = to.path.steps.len() == d + 1;
        if i == j {
            if from_direct || to_direct {
                /* One paragraph (or, defensively, a malformed pair). */
                return Some((self.delete_range(from.clone(), to.clone()), from.clone()));
            }
            /* Both ends inside the table at `i`. */
            return match self.cut_table(&child(c, i), from, to)? {
                (doc, TableCut::Kept(caret)) => Some((doc, caret)),
                /* The range IS this table: an empty paragraph takes its
                place and holds the caret. */
                (doc, TableCut::Whole) => {
                    let fresh = Block::Paragraph(doc.new_paragraph());
                    let doc = doc.splice_container(c, i, 1, vec![fresh])?;
                    Some((doc, LogicalPos::new(child(c, i), 0)))
                }
            };
        }
        if j < i {
            return None;
        }
        let mut doc = self.clone();
        /* 1. The end side's table, first: nothing before it moves. The
        range enters it from before, so it covers its rows `0 ..= re`. */
        let mut end_whole = false;
        if !to_direct {
            let t = child(c, j);
            match rows {
                RowDelete::Remove => {
                    let first = doc.first_position_in(&t)?;
                    let (next, cut) = doc.cut_table(&t, &first, to)?;
                    doc = next;
                    end_whole = matches!(cut, TableCut::Whole);
                }
                RowDelete::Clear => {
                    let (re, _) = cell_at(to, d + 1)?;
                    doc = doc.clear_rows(&t, 0, re).0;
                }
            }
        }
        /* 2. The blocks between, merged through the same-container rule
        (its section-marker fold and anchor remap included). Afterwards
        the end block sits at `end_at`. */
        let mut start_gone = false;
        let end_at = match (from_direct, to_direct) {
            (true, true) => {
                return Some((self.delete_range(from.clone(), to.clone()), from.clone()));
            }
            /* Whatever lies between the start and the end table goes, the
            last mark before the table stays (the paragraph the start
            merges into). Issue #615 — a start at the very start of its
            paragraph takes that mark too (the range runs past it): the
            paragraph goes, unless its mark ends a section (the break would
            go with it) or nothing would hold the caret (the table goes
            whole and no paragraph follows it). Otherwise the head stays. */
            (true, false) => {
                let to_end = if j > i + 1 {
                    doc.end_position_of(&child(c, j - 1))
                } else {
                    doc.end_position_of(&from.path)
                };
                let blocks = |doc: &Self| crate::parent_container_len(doc, &from.path);
                let before = blocks(&doc)?;
                doc = doc.delete_range(from.clone(), to_end);
                /* One paragraph is left of them, or two with the edge of a
                control between them (issue #862). */
                let t = j - (before - blocks(&doc)?) as u32;
                start_gone = self.snap_pos(from.clone()).offset == 0
                    && doc
                        .paragraph_at_path(&from.path)
                        .is_some_and(|p| p.section_end.is_none())
                    && (!end_whole || doc.paragraph_at_path(&child(c, t + 1)).is_some());
                if start_gone {
                    doc = doc.splice_container(c, i, 1, Vec::new())?;
                    t - 1
                } else {
                    t
                }
            }
            /* The end paragraph keeps its tail; whatever lies between the
            start table and it merges into it (an empty head merges away,
            so the tail keeps its own paragraph formatting). */
            (false, true) => {
                let from_start = if j > i + 1 {
                    LogicalPos::new(child(c, i + 1), 0)
                } else {
                    LogicalPos::new(to.path.clone(), 0)
                };
                doc = doc.delete_range(from_start, to.clone());
                i + 1
            }
            /* Two tables: what lies between collapses to ONE empty
            paragraph, so the tables never become adjacent. */
            (false, false) => {
                if j > i + 1 {
                    let between = child(c, i + 1);
                    if j == i + 2 && doc.paragraph_at_path(&between).is_none() {
                        let fresh = Block::Paragraph(doc.new_paragraph());
                        doc = doc.splice_container(c, i + 1, 1, vec![fresh])?;
                    } else {
                        let last = doc.end_position_of(&child(c, j - 1));
                        doc = doc.delete_range(LogicalPos::new(between, 0), last);
                    }
                    i + 2
                } else {
                    i + 1
                }
            }
        };
        /* 3. The start side's table. The range enters it from after, so
        it covers its rows `rs ..` to the last. */
        let mut start_whole = false;
        let mut caret = from.clone();
        if !from_direct {
            let t = child(c, i);
            match rows {
                RowDelete::Remove => {
                    let last = doc.last_position_in(&t)?;
                    let (next, cut) = doc.cut_table(&t, from, &last)?;
                    doc = next;
                    match cut {
                        TableCut::Whole => start_whole = true,
                        TableCut::Kept(at) => caret = at,
                    }
                }
                RowDelete::Clear => {
                    let (rs, _) = cell_at(from, d + 1)?;
                    let last_row = (doc.table_at_path(&t)?.rows.len() as u32).checked_sub(1)?;
                    let (next, home) = doc.clear_rows(&t, rs, last_row);
                    doc = next;
                    if let Some(home) = home {
                        caret = home;
                    }
                }
            }
        }
        /* 4. Whole tables go, the later one first. */
        if end_whole {
            doc = doc.splice_container(c, end_at, 1, Vec::new())?;
        }
        if start_gone {
            /* The start paragraph went: the caret enters the table that
            took its place (the first of the rows left, or of the cleared
            ones), else — the table went too — the paragraph after it. */
            caret = if end_whole {
                LogicalPos::new(child(c, i), 0)
            } else {
                doc.first_position_in(&child(c, i))
                    .unwrap_or_else(|| LogicalPos::new(child(c, i), 0))
            };
        }
        if start_whole {
            doc = doc.splice_container(c, i, 1, Vec::new())?;
            /* The block that took the start's place holds the caret; when
            it is not a paragraph (another table, or nothing) an empty one
            is put there. */
            if doc.paragraph_at_path(&child(c, i)).is_none() {
                let fresh = Block::Paragraph(doc.new_paragraph());
                doc = doc.splice_container(c, i, 0, vec![fresh])?;
            }
            caret = LogicalPos::new(child(c, i), 0);
        }
        Some((doc, caret))
    }

    /// Issue #615 — Delete over the rows `r0 ..= r1` of the table at `t`
    /// that a range entered from outside: every cell of them cleared
    /// ([`Self::clear_cell_rect`] over the full width — each keeps one
    /// empty paragraph, its end-of-cell mark), the rows kept. Returns the
    /// tree and the start of the first cleared cell (`None`, the tree
    /// unchanged, when the rows hold no cell).
    fn clear_rows(&self, t: &BlockPath, r0: u32, r1: u32) -> (Self, Option<LogicalPos>) {
        match self.clear_cell_rect(t, (r0, r1), (0, u32::MAX)) {
            Some((doc, home)) => (doc, Some(home)),
            None => (self.clone(), None),
        }
    }

    /// Delete `[from, to]` inside the table at `t` (both ends in its cells,
    /// `from` first): the rows the range covers whole go, every other cell
    /// it reaches loses the covered text ([`Self::delete_between`] per
    /// cell, from the last one back). `Whole` when it covers every row —
    /// the caller removes the table.
    fn cut_table(
        &self,
        t: &BlockPath,
        from: &LogicalPos,
        to: &LogicalPos,
    ) -> Option<(Self, TableCut)> {
        let d = t.steps.len();
        let table = self.table_at_path(t)?;
        let (rs, cs) = cell_at(from, d)?;
        let (re, ce) = cell_at(to, d)?;
        let n_rows = table.rows.len() as u32;
        if rs > re || re >= n_rows {
            return None;
        }
        let at_row_start = self
            .row_edge(t, rs, false)
            .is_some_and(|p| p.path == from.path && self.snap_pos(from.clone()).offset == 0);
        let at_row_end = self
            .row_edge(t, re, true)
            .is_some_and(|p| p.path == to.path && self.snap_pos(to.clone()).offset >= p.offset);
        let whole = |r: u32| (r > rs || at_row_start) && (r < re || at_row_end);
        let mut whole_rows: Vec<u32> = (rs..=re).filter(|&r| whole(r)).collect();
        /* Issue #638 — rows below the range's last one that hold nothing but
        continuations of its vertical merges have no position of their own
        (the descent skips them): they go with the row they continue. */
        if whole(re) {
            let merged = |r: &u32| {
                table.rows[*r as usize]
                    .cells
                    .iter()
                    .all(|c| c.props.v_merge == VMergeRole::Continue)
            };
            whole_rows.extend((re + 1..n_rows).take_while(merged));
        }
        if whole_rows.len() as u32 == n_rows {
            return Some((self.clone(), TableCut::Whole));
        }
        let mut doc = self.clone();
        let mut caret = from.clone();
        for r in (rs..=re).rev() {
            if whole(r) {
                continue;
            }
            let Some(row) = table.rows.get(r as usize) else {
                continue;
            };
            let lo = if r == rs { cs } else { 0 };
            let hi = if r == re {
                ce
            } else {
                (row.cells.len() as u32).saturating_sub(1)
            };
            for col in (lo..=hi).rev() {
                let Some(cell) = row.cells.get(col as usize) else {
                    continue;
                };
                if cell.props.v_merge == VMergeRole::Continue {
                    continue;
                }
                let cell_path = t.clone().push(PathStep::Cell { row: r, col });
                let Some((first, last)) = doc.cell_paragraph_bounds(&cell_path) else {
                    continue;
                };
                let is_first = (r, col) == (rs, cs);
                let f = if is_first {
                    from.clone()
                } else {
                    LogicalPos::new(first, 0)
                };
                let l = if (r, col) == (re, ce) {
                    to.clone()
                } else {
                    doc.end_position_of(&last)
                };
                let (next, landed) =
                    doc.delete_between(&cell_path.steps, &f, &l, RowDelete::Remove)?;
                doc = next;
                if is_first {
                    caret = landed;
                }
            }
        }
        if !whole_rows.is_empty() {
            doc = doc.remove_rows(t, &whole_rows)?;
            if whole(rs) {
                /* The start's row went: the start of the row that took its
                place, else (the rows went to the table's end) the end of
                what is left. */
                caret = match doc.row_edge(t, rs, false) {
                    Some(p) => p,
                    None => doc.last_position_in(t)?,
                };
            }
        }
        Some((doc, TableCut::Kept(caret)))
    }

    /// The first (`at_end == false`: deep first paragraph, offset 0) or
    /// last (deep last paragraph, its end) position of row `row` of the
    /// table at `t`, over the cells a range walk visits (vertically merged
    /// continuations skipped, as in [`Self::range_targets`]).
    pub(crate) fn row_edge(&self, t: &BlockPath, row: u32, at_end: bool) -> Option<LogicalPos> {
        let r = self.table_at_path(t)?.rows.get(row as usize)?;
        let cols: Vec<u32> = (0..r.cells.len() as u32)
            .filter(|&c| r.cells[c as usize].props.v_merge != VMergeRole::Continue)
            .collect();
        let cell = |c: u32| t.clone().push(PathStep::Cell { row, col: c });
        if at_end {
            cols.iter().rev().find_map(|&c| {
                let (_, last) = self.cell_paragraph_bounds(&cell(c))?;
                Some(self.end_position_of(&last))
            })
        } else {
            cols.iter().find_map(|&c| {
                let (first, _) = self.cell_paragraph_bounds(&cell(c))?;
                Some(LogicalPos::new(first, 0))
            })
        }
    }

    /// The first paragraph position (deep, offset 0) under the block at
    /// `block`.
    pub(crate) fn first_position_in(&self, block: &BlockPath) -> Option<LogicalPos> {
        let b = self.block_at(block)?;
        let path = crate::first_paragraph_in_blocks(std::iter::once(b), &block.parent())?;
        Some(LogicalPos::new(rebase_first(path, block), 0))
    }

    /// The last paragraph position (deep, its end) under the block at
    /// `block`.
    pub(crate) fn last_position_in(&self, block: &BlockPath) -> Option<LogicalPos> {
        let b = self.block_at(block)?;
        let path = crate::last_paragraph_in_blocks(std::iter::once(b), &block.parent())?;
        Some(self.end_position_of(&rebase_first(path, block)))
    }

    /// The end of the paragraph at `path`; offset 0 at a path that is not
    /// a paragraph (a table between two deleted blocks — the same-container
    /// merge then treats it as an empty tail).
    pub(crate) fn end_position_of(&self, path: &BlockPath) -> LogicalPos {
        let len = self
            .paragraph_at_path(path)
            .map_or(0, |p| p.text.len() as u32);
        LogicalPos::new(path.clone(), len)
    }

    /// Replace `remove` blocks at `at` of the container `c` leads into with
    /// `insert`, every table on the way marked dirty, comment anchors
    /// remapped ([`Self::remap_block_splice`]). `None` when `c` addresses
    /// no container or the run is out of range.
    fn splice_container(
        &self,
        c: &[PathStep],
        at: u32,
        remove: u32,
        insert: Vec<Block>,
    ) -> Option<Self> {
        let (at, remove) = (at as usize, remove as usize);
        let inserted = insert.len() as u32;
        let mut out = self.clone();
        /* Issue #862 — one block for another stays in the controls it was in,
        one that goes hands its ends of them on. */
        fn splice<R: envelope::Run<Item = Block>>(
            run: &mut R,
            at: usize,
            remove: usize,
            mut insert: Vec<Block>,
            put: impl Fn(&mut R, usize, Block),
        ) {
            if remove == 1 && insert.len() == 1 {
                if let (Some(old), Some(new)) = (run.take(at), insert.pop()) {
                    put(run, at, envelope::in_place_of(&old, new));
                }
                return;
            }
            for _ in 0..remove {
                envelope::remove_handing_over(run, at);
            }
            for (k, b) in insert.into_iter().enumerate() {
                put(run, at + k, b);
            }
        }
        match c.split_last() {
            None => {
                if at + remove > out.blocks.len() {
                    return None;
                }
                splice(&mut out.blocks, at, remove, insert, Vector::insert);
            }
            Some((PathStep::Cell { row, col }, table_steps)) => {
                let table_path = BlockPath {
                    steps: table_steps.to_vec(),
                };
                let mut t = out.table_at_path(&table_path)?.clone();
                let cell = t
                    .rows
                    .get_mut(*row as usize)?
                    .cells
                    .get_mut(*col as usize)?;
                if at + remove > cell.blocks.len() {
                    return None;
                }
                splice(&mut cell.blocks, at, remove, insert, Vec::insert);
                t.dirty = true;
                t.source_xml = None;
                let mut blocks = out.blocks.clone();
                replace_block_in_top(&mut blocks, &table_path, Block::Table(t))?;
                out.blocks = blocks;
            }
            Some((PathStep::Block(_), _)) => return None,
        }
        out.remap_block_splice(c, at as u32, remove as u32, inserted);
        Some(out)
    }

    /// Remove rows `rows` (ascending) of the table at `t` (any depth),
    /// re-rooting vertical merges whose first row went, comment anchors in
    /// a removed row collapsed onto the row that takes its place (else the
    /// one above), later rows' anchors shifted up — the
    /// [`Self::delete_row`] rule for a run of rows.
    fn remove_rows(&self, t: &BlockPath, rows: &[u32]) -> Option<Self> {
        let mut table = self.table_at_path(t)?.clone();
        let before = table.rows.len() as u32;
        for &r in rows.iter().rev() {
            envelope::remove_handing_over(&mut table.rows, r as usize);
        }
        table.heal_orphan_continuations();
        table.dirty = true;
        table.source_xml = None;
        let left = table.rows.len() as u32;
        let mut out = self.clone();
        let mut blocks = out.blocks.clone();
        replace_block_in_top(&mut blocks, t, Block::Table(table))?;
        out.blocks = blocks;
        let removed_before = |r: u32| rows.iter().filter(|&&x| x < r).count() as u32;
        out.remap_table_cells(t, |r, col| {
            if r >= before {
                CellMove::Keep
            } else if !rows.contains(&r) {
                match removed_before(r) {
                    0 => CellMove::Keep,
                    n => CellMove::To { row: r - n, col },
                }
            } else {
                let here = r - removed_before(r);
                if here < left {
                    CellMove::Collapse {
                        row: here,
                        col: 0,
                        at_end: false,
                    }
                } else {
                    CellMove::Collapse {
                        row: left.saturating_sub(1),
                        col: 0,
                        at_end: left > 0,
                    }
                }
            }
        });
        Some(out)
    }

    /// Issue #561 — clear every cell of the rectangle
    /// `rows.0..=rows.1` x `cols.0..=cols.1` of the table at `table` (a
    /// `TABLE_CELLS` selection's Delete; issue #810 — GRID columns, as
    /// everywhere since #484, never cell indices): each cell keeps one empty
    /// paragraph (its last paragraph's mark), the cells and rows stay (memo
    /// §7 — deletion never crosses a cell boundary). Each cell's content is
    /// cleared by the one cross-container routine ([`Self::delete_between`]
    /// over the cell's whole span, run on the cell's blocks alone), the
    /// table is cloned ONCE — a rectangle over a 5 000-cell table is not
    /// 5 000 table clones (the #509 rule) — and a comment anchor inside a
    /// cleared cell collapses onto its start. Returns the tree and the
    /// start of the rectangle's first cell, or `None` when the rectangle
    /// holds no cell.
    pub fn clear_cell_rect(
        &self,
        table: &BlockPath,
        rows: (u32, u32),
        cols: (u32, u32),
    ) -> Option<(Self, LogicalPos)> {
        let mut t = self.table_at_path(table)?.clone();
        let mut cleared: Vec<(u32, u32)> = Vec::new();
        for (ri, row) in t.rows.iter_mut().enumerate() {
            let r = ri as u32;
            if r < rows.0 || r > rows.1 {
                continue;
            }
            /* Issue #810 — by GRID column, the walk of `cell_rect_targets`:
            every cell whose span reaches into the columns, a merged cell
            once (its continuations hold nothing). */
            let reached: Vec<usize> = row_extents(row)
                .filter(|&(ci, start, span)| {
                    let (first, last) = (start as u32, (start + span - 1) as u32);
                    last >= cols.0
                        && first <= cols.1
                        && row.cells[ci].props.v_merge != VMergeRole::Continue
                })
                .map(|(ci, ..)| ci)
                .collect();
            for ci in reached {
                let cell = &mut row.cells[ci];
                let c = ci as u32;
                /* The cell's blocks as a tree of their own: the routine's
                paths are then rooted at the cell. It carries the style
                tables, so a paragraph it mints (issue #560) is formatted
                like the document's. */
                let alone = DocumentTree {
                    blocks: cell.blocks.iter().cloned().collect(),
                    styles: self.styles.clone(),
                    style_defaults: self.style_defaults.clone(),
                    style_run_defaults: self.style_run_defaults.clone(),
                    default_char_style: self.default_char_style.clone(),
                    char_styles: self.char_styles.clone(),
                    ..DocumentTree::default()
                };
                let (Some(first), Some(last)) = (
                    alone.path_to_first_paragraph_deep(),
                    alone.path_to_last_paragraph_deep(),
                ) else {
                    continue;
                };
                let to = alone.end_position_of(&last);
                let (out, _) = alone.delete_between(
                    &[],
                    &LogicalPos::new(first, 0),
                    &to,
                    RowDelete::Remove,
                )?;
                cell.blocks = out.blocks.into_iter().collect();
                cleared.push((r, c));
            }
        }
        let &(r0, c0) = cleared.first()?;
        t.dirty = true;
        t.source_xml = None;
        let mut out = self.clone();
        let mut blocks = out.blocks.clone();
        replace_block_in_top(&mut blocks, table, Block::Table(t))?;
        out.blocks = blocks;
        out.remap_table_cells(table, |r, c| {
            if cleared.contains(&(r, c)) {
                CellMove::Collapse {
                    row: r,
                    col: c,
                    at_end: false,
                }
            } else {
                CellMove::Keep
            }
        });
        let (home, _) =
            out.cell_paragraph_bounds(&table.clone().push(PathStep::Cell { row: r0, col: c0 }))?;
        Some((out.with_list_markers_refreshed(), LogicalPos::new(home, 0)))
    }

    /// Issue #561 — the plain text of a range's paragraphs, as the
    /// clipboard's `text/plain` carries it (UX_BEHAVIOR_SPEC §V.1, Word's
    /// convention): paragraphs joined with `\n`; the cells of one table row
    /// with `\t` (one per column stepped over, so a skipped vertically
    /// merged continuation keeps the row's width), rows with `\n`. Inside
    /// a cell of a table the range crosses, the cell's own line breaks and
    /// tabs become spaces so one row stays one line — the rule
    /// [`Self::to_plain_text`] applies to a whole table. `targets` is what
    /// [`Self::range_targets`] / [`Self::cell_rect_targets`] resolved.
    ///
    /// Issues #579 / #835 — a picture or a text box has no plain-text form
    /// (Word writes no character for one either): no U+FFFC leaves the
    /// document. One handed to another application, or pasted back through a
    /// text door, is an object with no object (#580); the object itself
    /// travels in the other flavours. A note's reference is the number the
    /// page shows ([`ObjectText::Notes`]).
    ///
    /// Issue #1038 — a line break is a new line.
    ///
    /// Issue #857 — hidden text is left out too, and a paragraph nothing
    /// of which shows gives no line of its own.
    pub fn targets_plain_text(&self, targets: &[RangeTarget]) -> String {
        self.targets_plain_text_with(targets, &|| self.note_markers())
    }

    /// [`Self::targets_plain_text`] with `notes`: what the references show on
    /// the page (issue #238).
    pub fn targets_plain_text_with(&self, targets: &[RangeTarget], notes: NoteLabels) -> String {
        let hidden = self.hidden_text();
        let shown: Vec<RangeTarget> = targets
            .iter()
            .filter(|t| {
                self.paragraph_at_path(&t.path)
                    .is_none_or(|p| !hidden.paragraph_at(self, &t.path, p))
            })
            .cloned()
            .collect();
        self.targets_text(&shown, Some(notes))
    }

    /// The walk behind [`Self::targets_plain_text`] and
    /// [`Self::text_range`]: without `notes` the model's text as it is —
    /// every picture's U+FFFC sentinel and the hidden text (issue #857)
    /// included.
    pub(crate) fn targets_text(
        &self,
        targets: &[RangeTarget],
        notes: Option<NoteLabels>,
    ) -> String {
        let hidden = self.hidden_text().shown(notes.is_none());
        let noted = |t: &RangeTarget| {
            let paragraph = self.paragraph_at_path(&t.path);
            paragraph.is_some_and(|p| {
                p.inline_objects.iter().any(|o| {
                    matches!(
                        o.kind,
                        InlineKind::FootnoteRef { .. } | InlineKind::EndnoteRef { .. }
                    )
                })
            })
        };
        /* The numbers take a walk over the whole document. */
        let markers = match notes {
            Some(labels) if targets.iter().any(noted) => labels(),
            _ => Default::default(),
        };
        let objects = match notes {
            None => ObjectText::Stored,
            Some(_) => ObjectText::Notes(&markers),
        };
        self.targets_text_as(targets, &hidden, objects)
    }

    /// [`Self::targets_text`] for who asks many times: `hidden` and `objects`
    /// are made once.
    pub(crate) fn targets_text_as(
        &self,
        targets: &[RangeTarget],
        hidden: &crate::HiddenText<'_>,
        objects: ObjectText<'_>,
    ) -> String {
        let (Some(first), Some(last)) = (targets.first(), targets.last()) else {
            return String::new();
        };
        let stored = matches!(objects, ObjectText::Stored);
        let (fs, ls) = (&first.path.steps, &last.path.steps);
        /* A cell (a step prefix ending in its `Cell` step) the range
        crosses: not every target lies inside it. */
        let crossed = |steps: &[PathStep]| {
            steps.iter().enumerate().any(|(p, step)| {
                matches!(step, PathStep::Cell { .. })
                    && !(fs.starts_with(&steps[..=p]) && ls.starts_with(&steps[..=p]))
            })
        };
        let mut out = String::new();
        let mut prev: Option<&[PathStep]> = None;
        for t in targets {
            let steps = t.path.steps.as_slice();
            if let Some(p) = prev {
                let k = p.iter().zip(steps).take_while(|(a, b)| a == b).count();
                match (p.get(k), steps.get(k)) {
                    (
                        Some(PathStep::Cell { row: r1, col: c1 }),
                        Some(PathStep::Cell { row: r2, col: c2 }),
                    ) if r1 == r2 => {
                        for _ in 0..c2.saturating_sub(*c1).max(1) {
                            out.push('\t');
                        }
                    }
                    (Some(PathStep::Cell { .. }), Some(PathStep::Cell { .. })) => out.push('\n'),
                    _ if crossed(&steps[..k]) => out.push(' '),
                    _ => out.push('\n'),
                }
            }
            prev = Some(steps);
            let Some(p) = self.paragraph_at_path(&t.path) else {
                continue;
            };
            let (lo, hi) = (p.snap_offset(t.lo) as usize, p.snap_offset(t.hi) as usize);
            if lo >= hi {
                continue;
            }
            let crossed = crossed(steps);
            hidden.reading_at(self, &t.path, |here| {
                let seen = here.visible(p);
                for (lo, hi) in visible_pieces(seen.hidden(), lo as u32, hi as u32) {
                    /* Issue #730 — a symbol-font run and a `<w:sym>` read as
                    the character they stand for. */
                    let text = here.displayed_with_objects(p, lo as usize, hi as usize, objects);
                    if stored && !crossed {
                        out.push_str(&text);
                        continue;
                    }
                    let plain = text.chars().map(crate::html_text::plain_char);
                    out.extend(plain.map(|c| match c {
                        '\n' | '\t' | PAGE_BREAK if crossed => ' ',
                        other => other,
                    }));
                }
            });
        }
        out
    }
}

/// `path` — found by a descent rooted at `block`'s parent over `block`
/// alone, so its step at `block`'s depth reads `Block(0)` — re-rooted at
/// `block`'s own index.
fn rebase_first(mut path: BlockPath, block: &BlockPath) -> BlockPath {
    let d = block.steps.len() - 1;
    if let (Some(step), Some(own)) = (path.steps.get_mut(d), block.steps.last()) {
        *step = *own;
    }
    path
}
