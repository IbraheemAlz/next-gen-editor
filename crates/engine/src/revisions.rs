//! Issues #262 / #247 — resolving tracked changes structurally: the
//! document-wide accept / reject ([`DocumentTree::resolve_all_revisions`])
//! and the paragraph-MARK revisions (a tracked paragraph split or merge,
//! [`crate::Paragraph::mark_revisions`], several on one mark since #303).
//!
//! Issue #305 — ONE implementation: accept-all / reject-all and the
//! single-revision path ([`DocumentTree::accept_revision_at`], the
//! `revision_refs` addressing) are both [`DocumentTree::resolve_revisions`]
//! with a different [`RevisionPick`]. Issue #368 — and ONE for every story:
//! a header, a footer, a note or a text box resolves as a tree of its own
//! ([`DocumentTree::story_tree`]) through the pass the body takes.
//!
//! Every text removal goes through [`remove_text`] —
//! [`Paragraph::splice_text`] plus the one overlay-shift rule — and the
//! returned edit through [`DocumentTree::remap_text_edit_record`]; every
//! merge through [`DocumentTree::remap_paragraph_merge`] (or, for a head
//! that vanishes whole, [`DocumentTree::remap_block_splice`]) — so the
//! source markup and the comment anchors stay in step with the text
//! (issues #250 / #252 / #253).

use std::collections::HashSet;
use std::sync::Arc;

use crate::nesting::{MAX_TABLE_NESTING, for_each_paragraph_nested};
use crate::resolve_map::{BlockFate, ResolveMap, StoryMap};
use crate::revision_refs::RevisionPick;
use crate::stories::{StoryRef, push_story};
use crate::text_remap::TextEdit;
use crate::whole_fields::{Place, pieces_inside, take_out_of_body};
use crate::{
    Block, BlockPath, CellMove, DocumentTree, FieldSpan, Paragraph, PathStep, Revision,
    RevisionKind, Table, bump_last_block_index, delete_block_at_path, envelope,
    mutate_paragraph_in_top, parent_container_len, replace_block_in_top,
};

impl DocumentTree {
    /// `true` when any paragraph of any story (table cells included; issue
    /// #368 — the body, headers, footers, notes, text boxes) carries a
    /// tracked change — text overlay or paragraph mark — or, issue #365,
    /// any table row (nested tables included) a tracked row insertion /
    /// deletion.
    pub fn has_revisions(&self) -> bool {
        self.body_section.change.is_some()
            || self
                .stories()
                .iter()
                .any(|(_, blocks)| blocks_have_revisions(blocks))
    }

    /// Issue #262 — accept (`accept == true`) or reject every tracked
    /// change of the document (table cells included; issue #368 — every
    /// story), as ONE new tree (one undo step). Per story, in document
    /// order:
    ///
    /// 1. Text revisions, per paragraph: an accepted deletion / move
    ///    source or a rejected insertion / move destination removes its
    ///    text; the rest stays live. A rejected formatting change
    ///    restores the recorded style.
    /// 2. Paragraph-mark revisions, per container from the END (so a
    ///    chain of merges resolves in one pass): an accepted deleted /
    ///    moved-away mark, or a rejected inserted / moved-in one, merges
    ///    the paragraph with the next one; otherwise the mark just loses
    ///    its revision. A mark in front of a table or at the end of its
    ///    container cannot merge and only loses its revision (issue #755:
    ///    one of a paragraph left EMPTY in front of a table takes the
    ///    paragraph with it, as the untracked deletion does —
    ///    [`Self::remove_emptied_before_table`]); a mark
    ///    carrying a section break merges by Word's rule (issue #367 —
    ///    [`Self::merge_paragraph_with_next`]: the text joins the
    ///    following section). A mark carrying several changes (issue #303)
    ///    resolves them in order: any one that removes the mark merges.
    ///    Issue #365 — a table's rows resolve in the same walk, after the
    ///    marks inside its cells and before the paragraph in front of it:
    ///    an accepted row deletion or a rejected row insertion removes
    ///    the row (a table left without rows goes), any other decision
    ///    just drops the row's revision — so a paragraph whose deleted
    ///    mark stood in front of a fully deleted table merges with the
    ///    paragraph after it.
    ///    Before the marks, the changed properties (issue #382 the
    ///    paragraphs', issue #967 the sections').
    /// 3. With every move resolved, the orphaned in-paragraph move-range
    ///    markers (`<w:moveFromRangeStart/>` …) are dropped.
    pub fn resolve_all_revisions(&self, accept: bool) -> Self {
        self.resolve_revisions(accept, &RevisionPick::All)
    }

    /// Issues #262 / #305 — accept (`accept == true`) or reject the
    /// tracked changes `pick` selects, as ONE new tree (one undo step).
    /// The single implementation behind accept-all / reject-all
    /// ([`RevisionPick::All`], steps 1–3 of
    /// [`Self::resolve_all_revisions`]) and the single-revision path
    /// ([`RevisionPick::Only`]): a revision the pick leaves out stays
    /// pending and travels with its text like every other overlay
    /// ([`remove_text`]); a resolved move drops only its own range
    /// markers.
    ///
    /// Issue #368 — story by story, a text box before the paragraph it is
    /// anchored in (whose own text revisions may move or remove the
    /// anchor), the body last. A story the pick does not reach is not
    /// touched, so its part keeps its source bytes.
    pub fn resolve_revisions(&self, accept: bool, pick: &RevisionPick) -> Self {
        self.resolve_revisions_mapped(accept, pick).0
    }

    /// Issue #47 — [`Self::resolve_revisions`], and where every position of
    /// this document went.
    pub fn resolve_revisions_mapped(
        &self,
        accept: bool,
        pick: &RevisionPick,
    ) -> (Self, ResolveMap) {
        let touched: Vec<StoryRef> = self
            .stories()
            .into_iter()
            .rev()
            .filter(|(at, blocks)| {
                !at.is_body()
                    && match pick {
                        RevisionPick::All => blocks_have_revisions(blocks),
                        RevisionPick::Only(set) => set.iter().any(|r| r.story == *at),
                    }
            })
            .map(|(at, _)| at)
            .collect();
        let mut out = self.clone();
        let mut map = ResolveMap::default();
        for at in touched {
            let resolved = out.story_tree(&at).and_then(|tree| {
                let (done, moved) = tree.resolve_own_revisions(accept, &pick.within(&at));
                let next = out.with_story_blocks(&at, done.blocks.into_iter().collect())?;
                Some((next, moved))
            });
            if let Some((next, moved)) = resolved {
                out = next;
                map.insert(at, moved);
            }
        }
        let (mut out, moved) = out.resolve_own_revisions(accept, &pick.within(&StoryRef::body()));
        map.insert(StoryRef::body(), moved);
        if !accept {
            out.drop_notes_gone_since(self);
        }
        out.decided_revision_ids = self.ids_out_of_use(pick);
        let out = out.with_whole_fields(self).without_doubled_comments(self);
        match accept {
            true => (out, map),
            false => (out.without_unnamed_toc_marks(), map),
        }
    }

    /// Issue #830 — a rejected note is gone whole: the story of every note
    /// that had a reference in `before` and has none any more goes with it.
    /// (A deleted reference leaves its story to the writer, which saves only
    /// the notes something refers to.) The next note may take its number, and
    /// is not one that came over from the other part.
    fn drop_notes_gone_since(&mut self, before: &Self) {
        let normal = |s: &crate::NoteStory| s.note_type == crate::NoteType::Normal;
        let kinds = [crate::NoteKind::Footnote, crate::NoteKind::Endnote];
        if !kinds
            .iter()
            .any(|k| self.note_stories(*k).values().any(normal))
        {
            return;
        }
        let now = self.all_note_reference_anchors();
        for gone in before.all_note_reference_anchors().difference(&now) {
            if let Ok(id) = i32::try_from(gone.id)
                && self.note_stories_mut(gone.kind).remove(&id).is_some()
            {
                self.notes_dirty.mark(gone.kind);
                self.notes_dirty.moved.remove(gone);
            }
        }
    }

    /// [`Self::resolve_revisions_mapped`] over this tree's own blocks — the
    /// body, or the story the tree is rooted in.
    pub(crate) fn resolve_own_revisions(
        &self,
        accept: bool,
        pick: &RevisionPick,
    ) -> (Self, StoryMap) {
        let mut out = self.clone();
        let mut map = StoryMap::default();
        let mut moves = ResolvedMoves::default();
        let mut paths = Vec::new();
        /* Issue #1177 — the ends of fields over several paragraphs that lie in
        what goes; the paragraph behind a mark that goes. */
        let mut ends = Vec::new();
        let mut behind: Option<BlockPath> = None;
        for_each_paragraph_nested(&out.blocks, &mut |path, p| {
            let mut picked = Vec::new();
            for (i, r) in p.revisions.iter().enumerate() {
                if pick.text(&path, i) {
                    picked.push(r);
                    moves.note(r);
                }
            }
            let joined = behind.take().is_some_and(|behind| behind == path);
            for (j, r) in p.mark_revisions.iter().enumerate() {
                if pick.mark(&path, j) {
                    moves.note(r);
                    if r.kind.removes_text(accept) {
                        behind = Some(bump_last_block_index(&path));
                    }
                }
            }
            if joined || behind.is_some() {
                let cuts = cuts(p, &picked, accept);
                let next = behind.as_ref().and_then(|behind| self.block_at(behind));
                let runs_on = match next {
                    Some(Block::Paragraph(_)) => true,
                    /* In front of a table an emptied paragraph goes whole. */
                    Some(Block::Table(_)) => {
                        p.text.is_empty() || cuts == [(0, p.text.len() as u32)]
                    }
                    None => false,
                };
                let gone = pieces_inside(&path, p, &cuts, (joined, runs_on));
                /* Issue #1095 — the entries of a list brought up to date under
                review are in the field, whatever goes in front of it. */
                let begins = |place: Place| {
                    matches!(place, Place::Field(i)
                        if p.fields[i].span == Some(FieldSpan::Head))
                };
                let stays = |place| begins(place) && accept && self.new_behind(&path, pick);
                ends.extend(gone.into_iter().filter(|gone| !stays(gone.2)));
            }
            if !picked.is_empty() {
                paths.push(path);
            }
        });
        if !ends.is_empty() {
            take_out_of_body(&mut out.blocks, &ends);
            /* The other end goes before the marks are decided: its paragraph
            vanishes as if the field had not been there. */
            out = out.with_whole_fields(self);
        }
        for path in paths {
            let mut edits = Vec::new();
            let _ = mutate_paragraph_in_top(&mut out.blocks, &path, |para| {
                edits = resolve_text_revisions(para, accept, |i| pick.text(&path, i));
            });
            map.text_went(&path, &edits);
            for e in edits {
                out.remap_text_edit_record(&path, e);
            }
        }
        out.drop_emptied_tocs(self, |r| match accept {
            true => self.toc_marks_go(r, pick),
            false => self.toc_is_inserted(r),
        });
        out.resolve_props_changes(accept, pick);
        out.resolve_section_changes(accept, pick);
        out.resolve_table_changes(accept, pick);
        out.resolve_marks_in(&[], accept, pick, &mut map);
        out.drop_move_range_markers(&moves, pick);
        (out.with_list_markers_refreshed(), map)
    }

    /// Issue #382 — step 1b: the paragraph-property changes `pick`
    /// selects ([`crate::para_change`]): accepted, the record goes;
    /// rejected, the recorded properties come back and re-cascade. Before
    /// the mark walk, so a paragraph a resolved mark merges away has its
    /// own properties settled first.
    fn resolve_props_changes(&mut self, accept: bool, pick: &RevisionPick) {
        let mut paths = Vec::new();
        for_each_paragraph_nested(&self.blocks, &mut |path, p| {
            if p.props_change().is_some() && pick.props(&path) {
                paths.push(path);
            }
        });
        if paths.is_empty() {
            return;
        }
        let cascade = crate::StyleCascade::new(&self.styles);
        for path in &paths {
            let _ = mutate_paragraph_in_top(&mut self.blocks, path, |para| {
                if accept {
                    crate::para_change::accept(para);
                } else {
                    crate::para_change::reject(para, &cascade, &self.style_defaults);
                }
            });
        }
    }

    /// Step 3: drop the range markers of the moves this pass resolved, in a
    /// paragraph or (issue #302) between two blocks — every move-range marker
    /// when everything was resolved, otherwise the `w:name`d starts of the
    /// resolved moves and the ends sharing their `w:id`.
    fn drop_move_range_markers(&mut self, moves: &ResolvedMoves, pick: &RevisionPick) {
        if !moves.any {
            return;
        }
        let names = match pick {
            RevisionPick::All => None,
            RevisionPick::Only(_) => Some(&moves.names),
        };
        /* The ends carry only `w:id`: pair them through their starts. */
        let mut ends: HashSet<(bool, String)> = HashSet::new();
        if let Some(names) = names {
            let mut note = |xml: &[u8]| {
                if let Some((from, true)) = move_range_role(xml)
                    && xml_attr(xml, b"w:name").is_some_and(|n| names.contains(&n))
                    && let Some(id) = xml_attr(xml, b"w:id")
                {
                    ends.insert((from, id));
                }
            };
            for_each_paragraph_nested(&self.blocks, &mut |_, p| {
                for mk in p.source_markup.iter().flat_map(|m| m.markers.iter()) {
                    note(&mk.xml);
                }
            });
            self.markup_between_blocks(&mut note);
        }
        let drops = |xml: &[u8]| match (move_range_role(xml), names) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some((_, true)), Some(names)) => {
                xml_attr(xml, b"w:name").is_some_and(|n| names.contains(&n))
            }
            (Some((from, false)), Some(_)) => {
                xml_attr(xml, b"w:id").is_some_and(|id| ends.contains(&(from, id)))
            }
        };
        let mut marked = Vec::new();
        for_each_paragraph_nested(&self.blocks, &mut |path, p| {
            if p.source_markup
                .as_deref()
                .is_some_and(|m| m.markers.iter().any(|mk| drops(&mk.xml)))
            {
                marked.push(path);
            }
        });
        for path in marked {
            let _ = mutate_paragraph_in_top(&mut self.blocks, &path, |para| {
                if let Some(m) = para.source_markup.as_deref_mut() {
                    m.markers.retain(|mk| !drops(&mk.xml));
                }
            });
        }
        self.drop_between_blocks(&drops);
    }

    /// Resolve every paragraph-mark revision `pick` selects in the
    /// container `container` (the steps leading INTO a block list: empty
    /// = the body), deepest first, from the container's end — so a merge
    /// never moves a block this walk has still to visit.
    ///
    /// Issue #440 — nested tables recurse like the body's, down to
    /// [`MAX_TABLE_NESTING`] levels (the walkers' shared bound).
    ///
    /// Issue #47 — nothing in front of the block at hand has moved yet, so
    /// every path this walk sees is the STORED one: what it notes in `map`.
    fn resolve_marks_in(
        &mut self,
        container: &[PathStep],
        accept: bool,
        pick: &RevisionPick,
        map: &mut StoryMap,
    ) {
        let Some(len) = parent_container_len(self, &child(container, 0)) else {
            return;
        };
        let depth = table_depth(container);
        let mut fates = Vec::new();
        for i in (0..len as u32).rev() {
            let path = child(container, i);
            let fate = match self.block_at(&path) {
                Some(Block::Table(t)) if depth < MAX_TABLE_NESTING => {
                    let cells: Vec<(u32, u32)> = t
                        .rows
                        .iter()
                        .enumerate()
                        .flat_map(|(r, row)| {
                            (0..row.cells.len()).map(move |c| (r as u32, c as u32))
                        })
                        .collect();
                    for (row, col) in cells {
                        let mut inner = path.steps.clone();
                        inner.push(PathStep::Cell { row, col });
                        self.resolve_marks_in(&inner, accept, pick, map);
                    }
                    /* Issue #365 — then the rows themselves. */
                    self.resolve_rows(&path, accept, pick, map)
                }
                Some(Block::Paragraph(p))
                    if (0..p.mark_revisions.len()).any(|j| pick.mark(&path, j)) =>
                {
                    let lost_text = map.lost_text(&path);
                    self.resolve_mark(container, i, accept, pick, lost_text)
                }
                _ => BlockFate::Stays,
            };
            fates.push(fate);
        }
        map.blocks_moved(container, fates);
    }

    /// The first paragraph behind the one at `path` that stays once the picked
    /// changes are accepted came in under review.
    fn new_behind(&self, path: &BlockPath, pick: &RevisionPick) -> bool {
        let mut path = bump_last_block_index(path);
        while let Some(Block::Paragraph(p)) = self.block_at(&path) {
            let mut marks = p.mark_revisions.iter().enumerate();
            if !marks.any(|(j, r)| r.kind.removes_text(true) && pick.mark(&path, j)) {
                let new = |r: &Revision| r.kind == RevisionKind::Insert;
                return p.mark_revisions.iter().any(new);
            }
            path = bump_last_block_index(&path);
        }
        false
    }

    /// Resolve the mark revisions `pick` selects of paragraph `i` of
    /// `container` (every one for accept-all, the addressed one for a
    /// single decision). Issue #303 — a mark's changes resolve in order:
    /// a decided change that removes the mark (an accepted deletion /
    /// move source, a rejected insertion / move destination) merges the
    /// paragraph with the next one, and every other change goes with the
    /// mark it described; otherwise the decided changes are dropped and
    /// the rest stay pending — issue #372: a rejected mark formatting
    /// change (`FormatChange`, the mark `<w:rPrChange>`) gives the mark
    /// its recorded formatting back first.
    fn resolve_mark(
        &mut self,
        container: &[PathStep],
        i: u32,
        accept: bool,
        pick: &RevisionPick,
        lost_text: bool,
    ) -> BlockFate {
        let path = child(container, i);
        let Some(Block::Paragraph(head)) = self.block_at(&path) else {
            return BlockFate::Stays;
        };
        let decided: Vec<bool> = (0..head.mark_revisions.len())
            .map(|j| pick.mark(&path, j))
            .collect();
        if !decided.contains(&true) {
            return BlockFate::Stays;
        }
        let removes = head
            .mark_revisions
            .iter()
            .zip(&decided)
            .any(|(r, &d)| d && r.kind.removes_text(accept));
        let (vanishes, len) = (vanishes_whole(head), head.text.len() as u32);
        let merged = removes
            && match accept {
                true => self.merge_paragraph(container, i, lost_text),
                false => self.take_back_mark(container, i),
            };
        if merged {
            return if vanishes {
                BlockFate::Goes
            } else {
                BlockFate::RunsOn { len }
            };
        }
        if removes && self.remove_emptied_before_table(container, i, accept) {
            return BlockFate::Goes;
        }
        let _ = mutate_paragraph_in_top(&mut self.blocks, &path, |p| {
            if !accept {
                let rejected: Vec<Revision> = p
                    .mark_revisions
                    .iter()
                    .zip(&decided)
                    .filter(|&(r, &d)| d && r.kind == RevisionKind::FormatChange)
                    .map(|(r, _)| r.clone())
                    .collect();
                for r in &rejected {
                    p.reject_mark_format_change(r);
                }
            }
            let mut j = 0;
            p.mark_revisions.retain(|_| {
                let keep = !decided.get(j).copied().unwrap_or(false);
                j += 1;
                keep
            });
        });
        BlockFate::Stays
    }

    /// Issue #365 — resolve the row revisions `pick` selects of the table
    /// at `table`: per row, in order, a decided change that removes the
    /// row (an accepted deletion, a rejected insertion) removes it — and
    /// every other change with it — otherwise the decided changes are
    /// dropped and the rest stay pending ([`Self::remove_table_rows`]).
    fn resolve_rows(
        &mut self,
        table: &BlockPath,
        accept: bool,
        pick: &RevisionPick,
        map: &mut StoryMap,
    ) -> BlockFate {
        let Some(t) = self.table_at_path(table) else {
            return BlockFate::Stays;
        };
        let rows = t.rows.len() as u32;
        let mut gone = Vec::new();
        let mut kept: Vec<(usize, Vec<Revision>)> = Vec::new();
        for (r, row) in t.rows.iter().enumerate() {
            let revs = &row.props.revisions;
            let decided: Vec<bool> = (0..revs.len()).map(|j| pick.row(table, r, j)).collect();
            if !decided.contains(&true) {
                continue;
            }
            if revs
                .iter()
                .zip(&decided)
                .any(|(rv, &d)| d && rv.kind.removes_text(accept))
            {
                gone.push(r as u32);
            } else {
                let rest = revs
                    .iter()
                    .zip(&decided)
                    .filter(|&(_, &d)| !d)
                    .map(|(rv, _)| rv.clone())
                    .collect();
                kept.push((r, rest));
            }
        }
        if !kept.is_empty() {
            let mut t = t.clone();
            for (r, rest) in kept {
                t.rows[r].props.revisions = rest;
            }
            t.dirty = true;
            t.source_xml = None;
            let _ = replace_block_in_top(&mut self.blocks, table, Block::Table(t));
        }
        if gone.is_empty() {
            return BlockFate::Stays;
        }
        let left_container = self.remove_table_rows(table, &gone);
        if left_container {
            return BlockFate::Goes;
        }
        if gone.len() as u32 == rows {
            return BlockFate::Replaced;
        }
        map.rows_went(table, rows, &gone);
        BlockFate::Stays
    }

    /// Issue #365 — remove rows `rows` (indices into the table as it is
    /// now, any order) of the table at `table`, comment anchors following
    /// ([`Self::remap_table_cells`]: an anchor in a removed row collapses
    /// onto the start of the next surviving row, else the end of the
    /// previous one). A table left without rows goes too
    /// ([`Self::remap_block_splice`]) — replaced by an empty paragraph
    /// when it was its container's only block, so a cell or the body is
    /// never left empty. Returns `true` when the table left its container
    /// (the blocks after it moved up one).
    pub(crate) fn remove_table_rows(&mut self, table: &BlockPath, rows: &[u32]) -> bool {
        let Some(t) = self.table_at_path(table) else {
            return false;
        };
        let before = t.rows.len() as u32;
        let mut gone: Vec<u32> = rows.iter().copied().filter(|&r| r < before).collect();
        gone.sort_unstable();
        gone.dedup();
        if gone.is_empty() {
            return false;
        }
        let mut left_container = false;
        let mut take = |doc: &Self| {
            let mut doc = doc.clone();
            left_container = doc.take_table_rows(table, &gone);
            doc
        };
        if gone.len() as u32 == before {
            if let Some((doc, _)) = self.without_table(table, |doc| Some(take(doc))) {
                *self = doc;
            }
        } else {
            let is_gone = |r: usize, _, _| gone.binary_search(&(r as u32)).is_ok();
            let cells = crate::table_delete::cells_that_go(t, is_gone);
            *self = self.around_cells_left(table, &cells, take);
        }
        left_container
    }

    /// [`Self::remove_table_rows`], the bookmarks in the rows settled: `gone`
    /// names some of the table's rows, in order.
    fn take_table_rows(&mut self, table: &BlockPath, gone: &[u32]) -> bool {
        let Some(t) = self.table_at_path(table) else {
            return false;
        };
        let before = t.rows.len() as u32;
        let Some((PathStep::Block(idx), container)) = table.steps.split_last() else {
            return false;
        };
        let mut t = t.clone();
        for &r in gone.iter().rev() {
            envelope::remove_handing_over(&mut t.rows, r as usize);
        }
        /* Issue #634 — a vertical merge whose first row went restarts in
        the next row it reaches (the accepted deletion took the merged
        content with it), never left as orphaned continuations. */
        t.heal_orphan_continuations();
        t.dirty = true;
        t.source_xml = None;
        if t.rows.is_empty() {
            let alone = parent_container_len(self, table) == Some(1);
            if alone {
                let fresh = Block::Paragraph(self.new_paragraph());
                let fresh = envelope::in_place_of(&Block::Table(t), fresh);
                let _ = replace_block_in_top(&mut self.blocks, table, fresh);
                self.remap_block_splice(container, *idx, 1, 1);
            } else {
                let _ = envelope::remove_block(&mut self.blocks, table);
                self.remap_block_splice(container, *idx, 1, 0);
            }
            return !alone;
        }
        let last_cols: Vec<u32> = t
            .rows
            .iter()
            .map(|r| r.cells.len().saturating_sub(1) as u32)
            .collect();
        let _ = replace_block_in_top(&mut self.blocks, table, Block::Table(t));
        let new_index = |r: u32| r - gone.iter().filter(|&&g| g < r).count() as u32;
        self.remap_table_cells(table, |r, col| {
            if gone.binary_search(&r).is_err() {
                let to = new_index(r);
                return if to == r {
                    CellMove::Keep
                } else {
                    CellMove::To { row: to, col }
                };
            }
            if let Some(next) = (r + 1..before).find(|x| gone.binary_search(x).is_err()) {
                return CellMove::Collapse {
                    row: new_index(next),
                    col: 0,
                    at_end: false,
                };
            }
            let prev = (0..r)
                .rev()
                .find(|x| gone.binary_search(x).is_err())
                .unwrap_or(0);
            let row = new_index(prev);
            CellMove::Collapse {
                row,
                col: last_cols.get(row as usize).copied().unwrap_or(0),
                at_end: true,
            }
        });
        false
    }

    /// Issue #755 — a mark of paragraph `i` of `container` that goes but
    /// cannot merge because a table follows it: when its paragraph is left
    /// empty ([`vanishes_whole`]), the paragraph goes. Accepting a deletion
    /// then leaves what the untracked deletion of a range from a paragraph's
    /// start into a table does (#615, `range_delete.rs`); rejecting an
    /// insertion (#866, a caption above a table; #1076, a section break)
    /// leaves the document as it was. `false` — nothing done — otherwise
    /// (the mark just loses its revision).
    pub(crate) fn remove_emptied_before_table(
        &mut self,
        container: &[PathStep],
        i: u32,
        accept: bool,
    ) -> bool {
        let path = child(container, i);
        let (Some(Block::Paragraph(head)), Some(Block::Table(_))) = (
            self.block_at(&path),
            self.block_at(&child(container, i + 1)),
        ) else {
            return false;
        };
        if !vanishes_whole(head) {
            return false;
        }
        let ended = head.section_end.clone();
        if delete_block_at_path(&mut self.blocks, &path).is_none() {
            return false;
        }
        self.remap_block_splice(container, i, 1, 0);
        /* A break goes here as it does in front of a paragraph
        ([`Self::merge_paragraph_with_next`], [`Self::take_back_mark`]). */
        if let Some(section) = ended.filter(|_| container.is_empty()) {
            self.backfill_dropped_refs(i, &section.header_refs, &section.footer_refs);
            if !accept {
                self.change_section_at(i, |s| s.begin_with(section.section_type));
                self.link_bands_again(i);
            }
        }
        true
    }

    /// Remove the MARK of paragraph `i` of `container`: merge it with the
    /// paragraph after it (the merged paragraph ends with the tail's mark
    /// and its revisions), remapping the comment anchors. `false` — and
    /// nothing done — when that mark cannot go: the next block is not a
    /// paragraph (a table, or the container's end). Shared by the mark
    /// resolution above and the tracked deletion of a reviewer's own
    /// inserted mark (issue #298).
    ///
    /// Issue #367 — a mark carrying a SECTION BREAK goes too, by Word's
    /// rule for deleting a section break (the one `delete_range` applies,
    /// issue #70): the text before the break joins the FOLLOWING section
    /// and takes its properties — the merged paragraph ends with the
    /// tail's mark, so the tail's `section_end` (or, with none, the next
    /// terminal's / the body's) is what survives — and the dropped
    /// section's header / footer references are backfilled into the
    /// surviving terminal's EMPTY slots ([`Self::backfill_dropped_refs`]):
    /// a slot the following section owns keeps its own part, a slot it
    /// inherited (absence = link-to-previous) keeps resolving to the part
    /// it inherited, now that the section it inherited from is gone.
    pub(crate) fn merge_paragraph_with_next(&mut self, container: &[PathStep], i: u32) -> bool {
        self.merge_paragraph(container, i, false)
    }

    /// [`Self::merge_paragraph_with_next`]; `lost_text`: the paragraph had
    /// text that goes with the mark. When that was all of it, a control that
    /// held nothing else goes too, as in the untracked deletion.
    fn merge_paragraph(&mut self, container: &[PathStep], i: u32, lost_text: bool) -> bool {
        let path = child(container, i);
        let next = child(container, i + 1);
        let (Some(Block::Paragraph(head)), Some(Block::Paragraph(tail))) =
            (self.block_at(&path), self.block_at(&next))
        else {
            return false;
        };
        /* Issue #862 — nor when text would cross the edge of a control. */
        let cut = envelope::Cut {
            keeps_first: !head.text.is_empty(),
            from_the_start: lost_text && head.text.is_empty(),
            ..Default::default()
        };
        let Some((siblings, k)) = self.blocks_around(&path) else {
            return false;
        };
        let joined = match envelope::seam(siblings, k, k + 1, cut) {
            Some(envelope::Seam::Two { .. }) => return false,
            Some(envelope::Seam::One(joined)) => Some(joined),
            None => None,
        };
        let last_went = joined.as_ref().is_some_and(|j| j.last_went);
        let dropped = head
            .section_end
            .as_deref()
            .filter(|_| !last_went)
            .map(|s| (s.header_refs.clone(), s.footer_refs.clone()));
        let head_len = head.text.len() as u32;
        if vanishes_whole(head) {
            /* The whole paragraph was the change (a deleted paragraph, a
            rejected inserted one): the next one survives untouched —
            clean source bytes included. */
            let _ = delete_block_at_path(&mut self.blocks, &path);
            self.remap_block_splice(container, i, 1, 0);
        } else {
            let mut merged = if last_went {
                /* One mark is left, with what is pending on the other one. */
                Paragraph {
                    mark_revisions: tail.mark_revisions.clone(),
                    ..head.with_line_behind(tail)
                }
            } else {
                merge_pair(head, tail)
            };
            if let Some(joined) = &joined {
                merged.body_xml = joined.body_xml.clone();
            }
            merged.back_into_line();
            let _ = delete_block_at_path(&mut self.blocks, &next);
            let _ = replace_block_in_top(&mut self.blocks, &path, Block::Paragraph(merged));
            if let Some(joined) = &joined {
                joined.hand_over(&mut self.blocks, container, i as usize);
            }
            self.remap_paragraph_merge(&path, head_len, i + 1, 0);
        }
        if let Some((headers, footers)) = dropped
            && container.is_empty()
        {
            self.backfill_dropped_refs(i, &headers, &footers);
        }
        true
    }

    /// Issue #367 — a section break at body block `from` (or before it)
    /// was removed: fold the dropped section's header / footer refs into
    /// the empty slots of the section that now covers that text — the
    /// first terminal (`section_end`) at or after `from`, else the body's
    /// final section. The `delete_range` backfill (issue #70), for one
    /// dropped terminal.
    pub(crate) fn backfill_dropped_refs(
        &mut self,
        from: u32,
        headers: &crate::HeaderFooterRefs,
        footers: &crate::HeaderFooterRefs,
    ) {
        self.change_section_at(from, |section| {
            section.header_refs.inherit_missing_from(headers);
            section.footer_refs.inherit_missing_from(footers);
        });
    }
}

/// A paragraph of `blocks` (table cells included) or a table row in them
/// carries a tracked change.
fn blocks_have_revisions(blocks: &[&Block]) -> bool {
    let mut any = false;
    for_each_paragraph_nested(blocks.iter().copied(), &mut |_, p| {
        any |= !p.revisions.is_empty()
            || !p.mark_revisions.is_empty()
            || p.props_change().is_some()
            || p.section_change().is_some();
    });
    any || blocks.iter().any(|b| block_has_table_revisions(b))
}

/// How many paragraphs, rows or tables `block` is that carry a tracked change
/// ([`crate::ChangeTally`]): a body has one where one of its blocks has.
pub(crate) fn changes_in(block: &Block) -> u32 {
    let Block::Table(t) = block else {
        return u32::from(block_has_revisions(block));
    };
    let changed = t.rows.iter_shared().filter(|row| {
        let mut rows = crate::Vector::new();
        rows.push_shared(Arc::clone(row));
        block_has_revisions(&Block::Table(Table {
            rows,
            ..Table::default()
        }))
    });
    changed.count() as u32 + u32::from(t.props.change.is_some())
}

/// Whether `block`, or a text box in it, carries a tracked change.
pub(crate) fn block_has_revisions(block: &Block) -> bool {
    let mut stories = Vec::new();
    push_story(StoryRef::body(), vec![block], &mut stories);
    stories
        .iter()
        .any(|(_, blocks)| blocks_have_revisions(blocks))
}

/// Issues #365 / #660 — `block` is (or holds, down to [`MAX_TABLE_NESTING`]
/// levels — issue #440) a table with a tracked change of its own, of a row
/// or of a cell.
fn block_has_table_revisions(block: &Block) -> bool {
    fn at(block: &Block, depth: u32) -> bool {
        match block {
            Block::Table(t) if depth < MAX_TABLE_NESTING => {
                t.has_props_change()
                    || t.rows.iter().any(|r| {
                        !r.props.revisions.is_empty()
                            || r.cells
                                .iter()
                                .any(|c| c.blocks.iter().any(|b| at(b, depth + 1)))
                    })
            }
            _ => false,
        }
    }
    at(block, 0)
}

/// Issue #440 — how many tables deep `container` (the steps leading into
/// a block list) is: one per `Cell` step.
pub(crate) fn table_depth(steps: &[PathStep]) -> u32 {
    steps
        .iter()
        .filter(|s| matches!(s, PathStep::Cell { .. }))
        .count() as u32
}

/// `container` + `Block(i)`.
fn child(container: &[PathStep], i: u32) -> BlockPath {
    let mut steps = container.to_vec();
    steps.push(PathStep::Block(i));
    BlockPath { steps }
}

/// Whether a rejection leaves nothing of `p` but its mark: what stands in it
/// is new.
pub(crate) fn holds_only_new_text(p: &Paragraph) -> bool {
    let mut left = p.clone();
    resolve_text_revisions(&mut left, false, |_| true);
    vanishes_whole(&left)
}

/// An empty paragraph with nothing positioned in it (an end of a field over
/// several paragraphs is something) but runs without a letter, as they are
/// written into an empty paragraph: merging it away leaves the next paragraph
/// exactly as it was.
fn vanishes_whole(p: &Paragraph) -> bool {
    p.text.is_empty()
        && p.inline_objects.is_empty()
        && p.fields.is_empty()
        && p.bookmarks.is_empty()
        && p.body_xml.is_none()
        && p.source_markup
            .as_deref()
            .is_none_or(|m| m.markers.iter().all(|mk| is_blank_run(&mk.xml)))
}

/// `<w:r>` with nothing but its properties and `<w:t>`s without text.
fn is_blank_run(xml: &[u8]) -> bool {
    let Ok(mut rest) = std::str::from_utf8(xml) else {
        return false;
    };
    let mut in_properties = false;
    while let Some((tag, behind)) = rest.strip_prefix('<').and_then(|t| t.split_once('>')) {
        let (closes, empty) = (tag.starts_with('/'), tag.ends_with('/'));
        let name = tag.trim_matches('/').split_ascii_whitespace().next();
        match name {
            Some("w:rPr") => in_properties = !closes && !empty,
            Some("w:r" | "w:t") => {}
            _ if in_properties => {}
            _ => return false,
        }
        rest = behind;
    }
    rest.is_empty()
}

/// `head` + `tail` for a resolved paragraph-mark revision: the head's
/// mark is gone. Issue #292 — exactly [`Paragraph::concat`] now: it
/// carries both sides' hyperlinks and revisions (shifted) and the head's
/// paragraph style — or, when the head's text was removed whole, the
/// tail's paragraph properties (the surviving paragraph is the tail's).
fn merge_pair(head: &Paragraph, tail: &Paragraph) -> Paragraph {
    let mut joined = head.concat(tail);
    /* Issue #1133 — a field the mark went through is the one it was. */
    joined.corrected_in_review(&head.fields);
    joined
}

/// Resolve the text revisions of `para` whose index `pick` selects (see
/// [`DocumentTree::resolve_all_revisions`] step 1); the others stay
/// pending and shift with the removed text. Returns the text edits
/// performed, in order, for the caller's anchor remap.
pub(crate) fn resolve_text_revisions(
    para: &mut Paragraph,
    accept: bool,
    pick: impl Fn(usize) -> bool,
) -> Vec<TextEdit> {
    let mut revs = Vec::new();
    for (i, r) in std::mem::take(&mut para.revisions).into_iter().enumerate() {
        if pick(i) {
            revs.push(r);
        } else {
            para.revisions.push(r);
        }
    }
    if accept {
        para.note_accepted(&revs);
    }
    for r in revs.iter().filter(|r| r.kind == RevisionKind::FormatChange) {
        if !accept {
            /* Equal neighbours join again: a run is cut as it was. */
            if let Some(prev) = &r.prev_attrs {
                *para = para.set_style(r.start, r.end, prev.clone());
            }
        } else {
            drop_format_change_records(para, r.start, r.end);
        }
    }
    let revs: Vec<&Revision> = revs.iter().collect();
    cuts(para, &revs, accept)
        .into_iter()
        .rev()
        .map(|(s, e)| remove_text(para, s, e))
        .collect()
}

/// The stretches of text the decided changes `revs` take out of `para`, in
/// order and apart from each other.
fn cuts(para: &Paragraph, revs: &[&Revision], accept: bool) -> Vec<(u32, u32)> {
    let mut cuts: Vec<(u32, u32)> = revs
        .iter()
        .filter(|r| r.kind.removes_text(accept))
        .map(|r| (para.snap_offset(r.start), para.snap_offset(r.end)))
        .filter(|(s, e)| s < e)
        .collect();
    cuts.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::with_capacity(cuts.len());
    for (s, e) in cuts {
        match merged.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => merged.push((s, e)),
        }
    }
    merged
}

/// Issue #305 — THE way a resolved revision (and a reviewer's own
/// removed insertion, `tracked_delete_range`) takes bytes `[s, e)` out of
/// `para`: one [`Paragraph::splice_text`] (text + source markup) and one
/// overlay-shift rule ([`shift_overlays_after_removal`]) for everything
/// else, so the single-revision path and accept-all cannot disagree. The
/// returned edit is what the caller hands to
/// [`DocumentTree::remap_text_edit_record`].
pub(crate) fn remove_text(para: &mut Paragraph, s: u32, e: u32) -> TextEdit {
    let edit = para.splice_text(s, e.saturating_sub(s), "");
    shift_overlays_after_removal(para, edit.at, edit.removed);
    para.dirty = true;
    edit
}

/// Shift every byte-offset-bearing overlay of `para` across the removal
/// of `removed_len` bytes at `from` (the text and the source markup were
/// already spliced by [`Paragraph::splice_text`]): offsets at or past the
/// gap's end move left; a range boundary inside the gap clamps to its
/// start and a range left empty is dropped (spans, hyperlinks, fields but
/// the one that goes on in the next paragraph, pending revisions); an
/// inline object — a single U+FFFC sentinel byte,
/// nothing to clamp onto — whose sentinel lay inside the gap is dropped
/// with it (issue #265, the `Paragraph::delete_text` rule), so no object
/// is left pointing at removed text (issue #305).
pub(crate) fn shift_overlays_after_removal(para: &mut Paragraph, from: u32, removed_len: u32) {
    let to = from + removed_len;
    let shift = |v: &mut u32| {
        if *v >= to {
            *v -= removed_len;
        } else if *v > from {
            *v = from;
        }
    };
    for s in &mut para.spans {
        shift(&mut s.start);
        shift(&mut s.end);
    }
    para.spans.retain(|s| s.start < s.end);
    para.inline_objects.retain_mut(|io| {
        if io.at >= to {
            io.at -= removed_len;
            true
        } else {
            io.at < from
        }
    });
    for h in &mut para.hyperlinks {
        shift(&mut h.start);
        shift(&mut h.end);
    }
    para.hyperlinks.retain(|h| h.start < h.end);
    /* Issue #283 — the one revision range rule. */
    para.shift_revisions(TextEdit {
        at: from,
        removed: removed_len,
        inserted: 0,
    });
    for f in &mut para.fields {
        shift(&mut f.start);
        shift(&mut f.end);
    }
    /* Issue #984 - an end of a field over several paragraphs is a POINT, not
    a range: it stays (as in `Paragraph::delete_text`), or a table of contents
    loses its `end` mark and is never updated again. */
    para.fields.retain(|f| !f.is_local() || f.start < f.end);
}

/// Issue #295 — an accepted formatting change keeps the new formatting
/// but drops its record: the `<w:rPrChange>` a source run carries in its
/// grab bag over `[s, e)` (`SpanStyle::for_typing` — the element a split
/// run carries on both halves goes from both). An engine-made change has
/// no such record. Issue #1300 — so does one whose record says something
/// else from now on: the writer spells it from the model then.
pub(crate) fn drop_format_change_records(para: &mut Paragraph, s: u32, e: u32) {
    let (s, e) = (para.snap_offset(s), para.snap_offset(e));
    let recorded = para
        .spans
        .iter()
        .any(|r| r.start < e && s < r.end && r.style.for_typing() != r.style);
    if s < e && recorded {
        *para = para.restyle_with(s, e, |style| style.for_typing());
    }
}

/// The moves one resolution pass resolved: whether any, and their
/// `move_name`s (a single resolution resolves whole moves — both halves —
/// so its names are complete).
#[derive(Default)]
struct ResolvedMoves {
    any: bool,
    names: HashSet<String>,
}

impl ResolvedMoves {
    fn note(&mut self, r: &Revision) {
        if matches!(r.kind, RevisionKind::MoveFrom | RevisionKind::MoveTo) {
            self.any = true;
            if let Some(n) = &r.move_name {
                self.names.insert(n.clone());
            }
        }
    }
}

/// A positioned move-range marker: `(is moveFrom, is the range start)`.
fn move_range_role(xml: &[u8]) -> Option<(bool, bool)> {
    let tag = xml.strip_prefix(b"<w:move")?;
    let (from, rest) = if let Some(r) = tag.strip_prefix(b"FromRange") {
        (true, r)
    } else {
        (false, tag.strip_prefix(b"ToRange")?)
    };
    if rest.starts_with(b"Start") {
        Some((from, true))
    } else if rest.starts_with(b"End") {
        Some((from, false))
    } else {
        None
    }
}

/// The (entity-decoded) value of attribute `name` on the start tag `xml`
/// opens with.
fn xml_attr(xml: &[u8], name: &[u8]) -> Option<String> {
    let tag_end = xml.iter().position(|&b| b == b'>').unwrap_or(xml.len());
    let tag = &xml[..tag_end];
    let mut i = 0;
    while let Some(at) = tag[i..].windows(name.len()).position(|w| w == name) {
        let start = i + at;
        i = start + name.len();
        /* A whole attribute name: preceded by whitespace, followed by `=`. */
        if !tag[..start].last().is_some_and(u8::is_ascii_whitespace) {
            continue;
        }
        let rest = &tag[i..];
        let rest = rest.strip_prefix(b"=")?;
        let quote = *rest.first()?;
        if quote != b'"' && quote != b'\'' {
            return None;
        }
        let value = &rest[1..];
        let close = value.iter().position(|&b| b == quote)?;
        let raw = String::from_utf8_lossy(&value[..close]);
        return Some(
            raw.replace("&quot;", "\"")
                .replace("&apos;", "'")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&"),
        );
    }
    None
}
