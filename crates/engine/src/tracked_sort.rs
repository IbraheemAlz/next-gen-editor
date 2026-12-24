//! Issue #1095 — a table sorted with review mode on.
//!
//! A file has no mark for a row that moved (ECMA-376 `CT_TrPr`: a row is
//! inserted, deleted or its properties changed), so a row that changes its
//! place among the others is deleted where it stood, contents and all, and
//! inserted where it goes. As few rows as possible go that way
//! ([`rows_that_stay`]), or those the reviewer took (`block_move`); the others
//! are not touched. A row the reviewer inserted before is theirs to move, and a
//! row that is deleted already is no row of the table any more: it stays with
//! what it stood beside.
//!
//! What a document has once (a comment's anchor, a bookmark, a note, a
//! content control) cannot be in the row that goes AND in the one that comes.
//! A row that holds such a thing stays, the others move around it; where two
//! of them would have to pass each other the sort is refused
//! ([`SortRefusal::Untrackable`]).

use std::ops::Range;

use crate::table_sort::{SortedRows, shared_envelopes};
use crate::tracked::stamp_inserted;
use crate::{
    Block, BlockPath, BodyFragment, BodyPassthrough, DocumentTree, InlineKind, InlineObject,
    MAX_TABLE_NESTING, MarkerRole, Paragraph, PathStep, ReviewStamp, RevisionKind, RevisionPick,
    SortKey, SortRefusal, SourceMarker, SourceMarkup, Table, TableRow, mutate_block_in_top,
};

/// The row is deleted already.
pub(crate) fn gone(row: &TableRow) -> bool {
    let mut marks = row.props.revisions.iter();
    marks.any(|m| m.kind == RevisionKind::Delete)
}

/// Where a row of the sorted table comes from, by its index before the sort.
enum Place {
    /// It did not move.
    Same(usize),
    /// Its old place.
    Left(usize),
    /// Its new one.
    New(usize),
}

impl DocumentTree {
    /// [`Self::try_sort_rows`] with review mode on (module docs).
    pub fn tracked_sort_rows(
        &self,
        table_path: &BlockPath,
        rows: (u32, u32),
        keys: &[SortKey],
        header: bool,
        review: ReviewStamp<'_>,
    ) -> Result<Option<Self>, SortRefusal> {
        let sorted = self.sorted_rows(table_path, rows, keys, header, |r| !gone(r))?;
        let Some((_, sorted)) = sorted else {
            return Ok(None);
        };
        let (out, _) = self.tracked_rows_in_order(table_path, sorted, 0..0, review)?;
        Ok(Some(out))
    }

    /// The rows of the table at `table_path` in the order `sorted` says (it
    /// leaves out those that are deleted already), recorded as `review`'s, and
    /// where each row stands now: the new one of a row that went. The rows
    /// somebody `took` go, not those they are taken past.
    pub(crate) fn tracked_rows_in_order(
        &self,
        table_path: &BlockPath,
        SortedRows { range, order }: SortedRows,
        took: Range<usize>,
        review: ReviewStamp<'_>,
    ) -> Result<(Self, Vec<u32>), SortRefusal> {
        let t = self.table_at_path(table_path).ok_or(SortRefusal::NoTable)?;
        let own = |r: &TableRow| {
            let mut marks = r.props.revisions.iter();
            !gone(r) && marks.any(|m| m.kind == RevisionKind::Insert && m.author == review.author)
        };
        if !shared_envelopes(t.rows.iter()).is_empty() {
            return Err(SortRefusal::Untrackable);
        }
        let commented = self.rows_under_comments(table_path, t.rows.len());
        let once: Vec<bool> = t
            .rows
            .iter()
            .zip(&commented)
            .map(|(r, commented)| *commented || holds_what_exists_once(r))
            .collect();
        let recorded: Vec<usize> = order
            .iter()
            .copied()
            .filter(|r| !own(&t.rows[*r]))
            .collect();
        let stays = rows_that_stay(&recorded, &once, &took);
        if recorded.iter().any(|r| once[*r] && !stays[*r]) {
            return Err(SortRefusal::Untrackable);
        }

        /* Between two rows that stay: what left from there, then what came. */
        let mut left = range.clone().filter(|r| !own(&t.rows[*r])).peekable();
        let mut places = Vec::with_capacity(t.rows.len());
        let mut leave = |places: &mut Vec<Place>| {
            while let Some(r) = left.next_if(|r| !stays[*r]) {
                places.push(Place::Left(r));
            }
            left.next();
        };
        leave(&mut places);
        for &r in &order {
            if stays[r] {
                places.push(Place::Same(r));
                leave(&mut places);
            } else {
                places.push(Place::New(r));
            }
        }

        let mut moved: Vec<u32> = (0..t.rows.len() as u32).collect();
        let mut lands = moved.clone();
        let mut fresh = Vec::with_capacity(places.len());
        for (place, now) in places.iter().zip(*range.start() as u32..) {
            let (r, row) = match *place {
                Place::Same(r) => (r, Some(t.rows[r].clone())),
                Place::Left(r) if gone(&t.rows[r]) => (r, Some(t.rows[r].clone())),
                Place::Left(r) => (r, self.row_deleted(t, r, review)),
                Place::New(r) if own(&t.rows[r]) => (r, Some(t.rows[r].clone())),
                Place::New(r) => (r, self.row_inserted_again(t, r, review)),
            };
            let copy = matches!(place, Place::New(r) if !own(&t.rows[*r]));
            if !copy {
                moved[r] = now;
            }
            if !matches!(place, Place::Left(r) if !gone(&t.rows[*r])) {
                lands[r] = now;
            }
            fresh.push(row.ok_or(SortRefusal::Untrackable)?);
        }
        let more = (fresh.len() - range.clone().count()) as u32;
        for now in [&mut moved, &mut lands] {
            for now in &mut now[*range.end() + 1..] {
                *now += more;
            }
        }
        let mut blocks = self.blocks.clone();
        mutate_block_in_top(&mut blocks, table_path, |block| {
            let table = block.as_table_mut()?;
            table.rows.splice(range, fresh);
            table.dirty = true;
            table.source_xml = None;
            Some(())
        })
        .ok_or(SortRefusal::NoTable)?;
        let mut out = self.with_blocks(blocks);
        out.move_comments_with_rows(table_path, &moved);
        Ok((out.with_list_markers_refreshed(), lands))
    }

    /// Per row of the table at `table`: a comment that starts or ends in the
    /// table covers it.
    fn rows_under_comments(&self, table: &BlockPath, rows: usize) -> Vec<bool> {
        let depth = table.steps.len();
        let mut under = vec![false; rows];
        for range in &self.comment_ranges {
            let row_of = |path: &BlockPath| match path.steps.get(depth) {
                Some(PathStep::Cell { row, .. }) if path.steps[..depth] == table.steps[..] => {
                    Some(*row as usize)
                }
                _ => None,
            };
            let (from, to) = (row_of(&range.start.path), row_of(&range.end.path));
            if from.is_some() || to.is_some() {
                let covered = from.unwrap_or(0)..to.map_or(rows, |to| to + 1);
                for row in under.get_mut(covered).into_iter().flatten() {
                    *row = true;
                }
            }
        }
        under
    }

    /// Row `r` of `t` after `edit` worked on it as the only row of the only
    /// table of a document like this one; `None` when `edit` took it away.
    fn row_after(&self, t: &Table, r: usize, edit: impl FnOnce(Self) -> Self) -> Option<TableRow> {
        let mut one = Table {
            rows: Default::default(),
            ..t.clone()
        };
        one.rows.extend([t.rows[r].clone()]);
        let mut alone = self.with_blocks([Block::Table(one)].into_iter().collect());
        alone.comment_ranges.clear();
        let done = edit(alone);
        done.blocks.get(0)?.as_table()?.rows.first().cloned()
    }

    /// Row `r` of `t` recorded as deleted, contents and all.
    fn row_deleted(&self, t: &Table, r: usize, review: ReviewStamp<'_>) -> Option<TableRow> {
        self.row_after(t, r, |mut doc| {
            doc.mark_rows_deleted(&BlockPath::top(0), 0, 0, review.author, review.date);
            doc
        })
    }

    /// Row `r` of `t` as a new row of `review`'s: what it reads now (a
    /// change somebody else recorded in it stays with the old row), without
    /// what names one paragraph of the file.
    fn row_inserted_again(&self, t: &Table, r: usize, review: ReviewStamp<'_>) -> Option<TableRow> {
        self.row_after(t, r, |doc| {
            let (mut doc, _) = doc.resolve_own_revisions(true, &RevisionPick::All);
            if let Some(row) = doc.blocks.get(0) {
                let mut row = row.clone();
                for_each_paragraph_of(&mut row, 0, &mut |p| {
                    let markup = p.source_markup.as_deref().map(SourceMarkup::of_copy);
                    p.source_markup = markup.map(Box::new);
                });
                let row = stamp_inserted(&row, review.author, review.date);
                doc.blocks = [row].into_iter().collect();
            }
            doc
        })
    }
}

/// `edit` over every paragraph of `block`, nested tables included.
fn for_each_paragraph_of(block: &mut Block, depth: u32, edit: &mut impl FnMut(&mut Paragraph)) {
    match block {
        Block::Paragraph(p) => edit(p),
        Block::Table(t) if depth < MAX_TABLE_NESTING => {
            for row in t.rows.iter_mut() {
                for block in row.cells.iter_mut().flat_map(|c| c.blocks.iter_mut()) {
                    for_each_paragraph_of(block, depth + 1, edit);
                }
            }
        }
        Block::Table(_) => {}
    }
}

/// Per row of the table: whether it stays, of the rows in `order` (their new
/// order, by their index now). They are the longest run of rows that is in
/// order already, one with the most of the rows that exist `once`, then of
/// those nobody `took`.
fn rows_that_stay(order: &[usize], once: &[bool], took: &Range<usize>) -> Vec<bool> {
    const NONE: usize = usize::MAX;
    /* One of these is worth more than all of the next kind. */
    let all = order.len() as u64 + 1;
    let weight = |r: usize| match once[r] {
        true => all * all,
        false if took.contains(&r) => 1,
        false => all,
    };
    /* A Fenwick tree over the rows: the heaviest chain that ends in one of
    the first k rows, and where in `order` its last row is. */
    let mut best = vec![(0u64, NONE); once.len() + 1];
    let mut before = vec![NONE; order.len()];
    for (i, &r) in order.iter().enumerate() {
        let mut chain = (0, NONE);
        let mut k = r;
        while k > 0 {
            chain = chain.max(best[k]);
            k &= k - 1;
        }
        before[i] = chain.1;
        let chain = (chain.0 + weight(r), i);
        let mut k = r + 1;
        while let Some(slot) = best.get_mut(k) {
            if slot.0 < chain.0 {
                *slot = chain;
            }
            k += k & k.wrapping_neg();
        }
    }
    let mut stays = vec![false; once.len()];
    let mut at = best
        .iter()
        .max_by_key(|(weight, _)| *weight)
        .map_or(NONE, |b| b.1);
    while let Some(&r) = order.get(at) {
        stays[r] = true;
        at = before[at];
    }
    stays
}

/// `row` holds something a document has once (module docs).
fn holds_what_exists_once(row: &TableRow) -> bool {
    let around = |b: Option<&BodyPassthrough>| {
        b.is_some_and(|b| b.before.iter().chain(&b.after).any(|f| !is_copyable(f)))
    };
    let row_markup = row.source_markup.as_deref();
    around(row_markup.and_then(|m| m.body_xml.as_deref()))
        || row.cells.iter().any(|cell| {
            let markup = cell.source_markup.as_deref();
            around(markup.and_then(|m| m.body_xml.as_deref())) || blocks_hold_it(&cell.blocks, 1)
        })
}

fn blocks_hold_it(blocks: &[Block], depth: u32) -> bool {
    blocks.iter().any(|block| match block {
        Block::Paragraph(p) => paragraph_holds_it(p, depth),
        Block::Table(t) => {
            let around = t.body_xml.as_deref();
            depth >= MAX_TABLE_NESTING
                || around.is_some_and(|b| b.before.iter().chain(&b.after).any(|f| !is_copyable(f)))
                || t.rows.iter().any(|row| {
                    let markup = row
                        .source_markup
                        .as_deref()
                        .and_then(|m| m.body_xml.as_deref());
                    markup.is_some_and(|b| b.before.iter().chain(&b.after).any(|f| !is_copyable(f)))
                        || row
                            .cells
                            .iter()
                            .any(|c| blocks_hold_it(&c.blocks, depth + 1))
                })
        }
    })
}

fn paragraph_holds_it(p: &Paragraph, depth: u32) -> bool {
    let around = p.body_xml.as_deref();
    let markers = p.source_markup.as_deref().map(|m| m.of_copy().markers);
    !p.bookmarks.is_empty()
        || p.fields.iter().any(|f| !f.is_local())
        || around.is_some_and(|b| b.before.iter().chain(&b.after).any(|f| !is_copyable(f)))
        || markers.unwrap_or_default().iter().any(|m| !m.is_copyable())
        || p.inline_objects.iter().any(|o| exists_once(o, depth))
}

/// `o` cannot stand in a document twice (module docs).
pub(crate) fn exists_once(o: &InlineObject, depth: u32) -> bool {
    match &o.kind {
        InlineKind::FootnoteRef { .. }
        | InlineKind::EndnoteRef { .. }
        | InlineKind::NoteSelfRef { .. }
        | InlineKind::FormField { .. } => true,
        InlineKind::TextBox { story, .. } => {
            depth >= MAX_TABLE_NESTING || blocks_hold_it(&story.body, depth + 1)
        }
        _ => false,
    }
}

/// Markup that names nothing: white space, a proofing mark.
fn is_copyable(f: &BodyFragment) -> bool {
    matches!(f, BodyFragment::Verbatim { xml } if names_nothing(xml))
}

fn names_nothing(xml: &[u8]) -> bool {
    let has = |what: &[u8]| xml.windows(what.len()).any(|w| w == what);
    !has(b"w:id=") && !has(b"<w:id ") && !has(b"<w:ffData")
}

impl SourceMarker {
    fn is_copyable(&self) -> bool {
        let plain = !matches!(
            self.role,
            MarkerRole::Open { .. } | MarkerRole::Close { .. }
        );
        plain && self.comment.is_none() && self.toc_bookmark.is_none() && names_nothing(&self.xml)
    }
}
