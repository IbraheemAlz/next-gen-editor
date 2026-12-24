//! Issue #1071 — the last layout of each long table of the body, and what the
//! layout of its next version takes over from it.
//!
//! A table is ONE block of the body, so every key typed in it lays it out
//! again. Its rows stand behind an `Arc` each (`engine::Table::rows`): which
//! of them a key changed is a question of pointers, and a row that is still
//! the same one comes out as it did when nothing around it changed. What is
//! around a row is:
//!
//! - everything that is not a block ([`incremental_layout`]'s `Inputs`): the
//!   tables live in the layout memory and go with it;
//! - the width of the column of text: part of what a kept table is found by;
//! - the columns: a row whose lines fit the new ones too is moved into them
//!   ([`TablePlan::take_in`]), any other laid out again;
//! - the formatting the table gives the row: compared here (where a row
//!   stands is not kept, [`TablePlan::table_box`] says it anew);
//! - the rows it is merged with, and whether it is the last one:
//!   [`KeptTable::renew`] lays out such rows with the changed ones.
//!
//! One row that is taken over is laid out all the same and compared (issue
//! #87): when it differs, something is missing from this list, and the table
//! is laid out in full.

use super::table_cache::{row_box_bytes, with_captured_notes};
use super::*;
use std::collections::VecDeque;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

/// A table with fewer rows is laid out as a whole, through the caches.
const KEPT_ROWS: usize = 32;
/// Past so many versions of tables, or past so much that they weigh together
/// (issue #1411), those go that a command has left behind: one that changes
/// every row finds nothing to take over in the last version.
const KEPT_TABLES: usize = 16;
const KEPT_BYTES: usize = 128 * 1024 * 1024;

pub(crate) struct KeptTables {
    /// The one laid out last comes first.
    tables: VecDeque<KeptTable>,
    /// What is being laid out ([`Self::next_layout`]), until it was asked for
    /// its tables ([`Self::find_left`]).
    doc: Option<DocumentTree>,
    /// See [`KEPT_BYTES`].
    most_bytes: usize,
}

impl Default for KeptTables {
    fn default() -> Self {
        Self::weighing(KEPT_BYTES)
    }
}

struct KeptTable {
    table: engine::Table,
    available_width_px: f32,
    styled: Rc<StyledTable>,
    asks: RowAsks,
    columns: Vec<f32>,
    width: f32,
    /// Its rows, settled ([`TablePlan::settle`]), their paragraphs numbered
    /// row by row.
    rows: Vec<TableRowBox>,
    /// How many paragraphs each of them has.
    paragraphs: Vec<u32>,
    /// What each of them weighs, and all together ([`row_box_bytes`]).
    weights: Vec<usize>,
    bytes: usize,
    /// No table of the document takes its rows from it any more.
    left: bool,
}

/// What the cells of each row ask of their columns (issue #62), so that an
/// autofit table measures only what changed.
#[derive(Default)]
pub(crate) struct RowAsks {
    /// [`node_addr`] of the table.
    table: usize,
    /// How they were measured: by which solve, in how much room.
    at: Option<(Asking, u32)>,
    rows: Vec<Option<Rc<[CellAsk]>>>,
}

/// `[longest word, widest line, widest line that may not wrap]` of a cell, its
/// paddings aside; the last is 0 where all may (issue #1061).
pub(crate) type CellAsk = [f32; 3];

/// The two solves measure the widest line each in its own way.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asking {
    Content,
    Stated,
}

impl RowAsks {
    fn of(table: &engine::Table) -> Self {
        Self {
            table: node_addr(table),
            at: None,
            rows: vec![None; table.rows.len()],
        }
    }

    /// The same for `table`, which has other rows in the place of `old`.
    fn moved_to(mut self, table: &engine::Table, old: Range<usize>, new: usize) -> Self {
        self.table = node_addr(table);
        self.rows.splice(old, std::iter::repeat_n(None, new));
        self
    }
}

/// What the cells of row `ri` of `table` ask of their columns, measured by
/// `measure` (cell index → its ask) unless it is known.
pub(crate) fn row_asks(
    tl: &mut TableLayout<'_, '_>,
    table: &engine::Table,
    ri: usize,
    at: (Asking, f32),
    mut measure: impl FnMut(&mut TableLayout<'_, '_>, usize) -> CellAsk,
) -> Rc<[CellAsk]> {
    let at = Some((at.0, at.1.to_bits()));
    let addr = node_addr(table);
    if let Some(asks) = tl.asks.as_mut().filter(|a| a.table == addr) {
        if asks.at != at {
            asks.rows.fill(None);
            asks.at = at;
        }
        if let Some(Some(known)) = asks.rows.get(ri) {
            return Rc::clone(known);
        }
    }
    let cells = 0..table.rows[ri].cells.len();
    let asked: Rc<[CellAsk]> = cells.map(|ci| measure(tl, ci)).collect();
    if let Some(asks) = tl.asks.as_mut().filter(|a| a.table == addr)
        && let Some(slot) = asks.rows.get_mut(ri)
    {
        *slot = Some(Rc::clone(&asked));
    }
    asked
}

fn continues_merge(row: Option<&engine::TableRow>) -> bool {
    row.is_some_and(|r| {
        let mut cells = r.cells.iter();
        cells.any(|c| c.props.v_merge == engine::VMergeRole::Continue)
    })
}

/// Whether `a` and `b` are versions of one table: their first row is the very
/// same one, or their last.
fn same_table(a: &engine::Table, b: &engine::Table) -> bool {
    let same = |(a, b): (&Arc<engine::TableRow>, &Arc<engine::TableRow>)| Arc::ptr_eq(a, b);
    let (mut a, mut b) = (a.rows.iter_shared(), b.rows.iter_shared());
    a.next().zip(b.next()).is_some_and(same) || a.next_back().zip(b.next_back()).is_some_and(same)
}

/// Whether the table's formatting has the same to say about two versions of a
/// row.
pub(crate) fn same_shape(a: &engine::TableRow, b: &engine::TableRow) -> bool {
    let cells = a.cells.iter().zip(&b.cells);
    a.props == b.props
        && a.cells.len() == b.cells.len()
        && cells.into_iter().all(|(a, b)| a.props == b.props)
}

/// Number the paragraphs of a row's cells from 0 on, in document order
/// ([`TableRowBox::first_paragraph`]), and count them.
fn number_row(row: &mut TableRowBox) -> u32 {
    let mut next = 0;
    for cell in &mut row.cells {
        if !matches!(cell.v_merge, engine::VMergeRole::Continue) {
            assign_source_ids_blocks(&mut cell.content, &mut next);
        }
    }
    next
}

/// Number the paragraphs of a table of the body, row by row.
pub(crate) fn number_rows(table: &mut TableBox, next_id: &mut u32) {
    for row in &mut table.rows {
        row.first_paragraph = *next_id;
        *next_id += number_row(row);
    }
}

impl KeptTables {
    /// None so far. Past `most_bytes` those go that are left behind.
    pub(crate) fn weighing(most_bytes: usize) -> Self {
        Self {
            tables: VecDeque::new(),
            doc: None,
            most_bytes,
        }
    }

    /// The same tables, for a layout of `doc`.
    pub(crate) fn next_layout(mut self, doc: &DocumentTree) -> Self {
        self.doc = Some(doc.clone());
        self
    }

    /// What they weigh. What two of them share counts twice.
    pub(crate) fn bytes(&self) -> usize {
        self.tables.iter().map(|t| t.bytes).sum()
    }

    /// Whether there are more versions than there is room for.
    fn is_full(&self) -> bool {
        self.tables.len() > KEPT_TABLES || self.bytes() > self.most_bytes
    }

    /// Keep `table`, the first version of its rows in a column so wide. While
    /// there are too many, those that were left behind go, the oldest first.
    /// The last version of a table the document has stays, however many it has
    /// and whatever they weigh: their cells are those on the pages, so little
    /// would be won, and a line typed in front of them would lay each of them
    /// out as a whole.
    fn keep_new(&mut self, tl: &mut TableLayout<'_, '_>, table: KeptTable) {
        for other in &mut self.tables {
            let width = other.available_width_px.to_bits();
            let moved = width != table.available_width_px.to_bits();
            other.left |= moved && same_table(&other.table, &table.table);
        }
        self.tables.push_front(table);
        if self.is_full()
            && let Some(doc) = self.doc.take()
        {
            self.find_left(tl, &doc);
        }
        while self.is_full()
            && let Some(oldest) = self.tables.iter().rposition(|t| t.left)
        {
            self.tables.remove(oldest);
        }
    }

    /// Mark what no table of `doc` takes its rows from. This walks over all
    /// blocks: once a layout, and only when a table was laid out as a whole.
    fn find_left(&mut self, tl: &mut TableLayout<'_, '_>, doc: &DocumentTree) {
        for kept in &mut self.tables {
            kept.left = true;
        }
        let tables = doc.blocks.iter().filter_map(engine::Block::as_table);
        for table in tables.filter(|t| Self::wants(t)) {
            let shown = tl.shown(table);
            let table = shown.as_deref().map_or(table, |(seen, _)| seen);
            let mut kept = self.tables.iter_mut();
            if let Some(last) = kept.find(|k| k.left && same_table(&k.table, table)) {
                last.left = false;
            }
        }
    }

    /// Whether `table` is long enough to be kept.
    pub(crate) fn wants(table: &engine::Table) -> bool {
        table.rows.len() >= kept_rows()
    }

    /// Lay out `table`, a block of the body, in a column
    /// `available_width_px` wide. Its paragraphs are numbered from `next_id`.
    pub(crate) fn lay_out(
        &mut self,
        tl: &mut TableLayout<'_, '_>,
        table: &engine::Table,
        available_width_px: f32,
        next_id: &mut u32,
    ) -> TableBox {
        /* Issue #915 — the rows that take room, the very ones of `table`. */
        let shown = tl.shown(table);
        let table = shown.as_deref().map_or(table, |(seen, _)| seen);
        let last = self.take(table, available_width_px);
        let is_new = last.is_none();
        let ((kept, mut laid), notes) = with_captured_notes(|| {
            let renewed = last.and_then(|last| last.renew(tl, table));
            renewed.unwrap_or_else(|| KeptTable::new(tl, table, available_width_px))
        });
        for (row, count) in laid.rows.iter_mut().zip(&kept.paragraphs) {
            row.first_paragraph = *next_id;
            *next_id += count;
        }
        if let Some((_, rows)) = shown.as_deref() {
            shown_rows::number_as_in_document(&mut laid, rows);
        }
        if tl.nesting_capped {
            note_layout_degradation(LayoutDegradeReason::NestingCapped);
        } else if notes.is_empty() {
            /* What a layout has to say is said by every one of them: such a
            table is laid out in full. */
            if is_new {
                self.keep_new(tl, kept);
            } else {
                self.tables.push_front(kept);
            }
        }
        laid
    }

    /// The last version of `table`. The flow comes to the tables in the order
    /// it came to them last time, so it is one of the oldest.
    fn take(&mut self, table: &engine::Table, available_width_px: f32) -> Option<KeptTable> {
        let at = self.tables.iter().rposition(|k| {
            k.available_width_px.to_bits() == available_width_px.to_bits()
                && same_table(&k.table, table)
        })?;
        self.tables.remove(at)
    }
}

impl KeptTable {
    fn new(
        tl: &mut TableLayout<'_, '_>,
        table: &engine::Table,
        available_width_px: f32,
    ) -> (Self, TableBox) {
        tl.asks = Some(RowAsks::of(table));
        let plan = TablePlan::new(tl, table, available_width_px, 0);
        let asks = tl.asks.take().unwrap_or_default();
        let mut rows = plan.lay_out(tl, 0..table.rows.len());
        plan.settle(tl, &mut rows, 0);
        let weights: Vec<usize> = rows.iter().map(row_box_bytes).collect();
        let kept = Self {
            table: table.clone(),
            available_width_px,
            styled: Rc::clone(&plan.styled),
            asks,
            columns: plan.columns.clone(),
            width: plan.width,
            paragraphs: rows.iter_mut().map(number_row).collect(),
            rows,
            bytes: weights.iter().sum(),
            weights,
            left: false,
        };
        let laid = plan.table_box(kept.rows.clone());
        (kept, laid)
    }

    /// The layout of `table`, the next version of this one. `None`: nothing of
    /// this one holds.
    fn renew(
        self,
        tl: &mut TableLayout<'_, '_>,
        table: &engine::Table,
    ) -> Option<(Self, TableBox)> {
        let (old, new) = (&self.table.rows, &table.rows);
        let same = |(a, b): &(&Arc<_>, &Arc<_>)| Arc::ptr_eq(a, b);
        let mut head = old.iter_shared().zip(new.iter_shared());
        let mut head = head.by_ref().take_while(same).count();
        let most = old.len().min(new.len()) - head;
        let tail = old.iter_shared().rev().zip(new.iter_shared().rev());
        let mut tail = tail.take(most).take_while(same).count();

        /* Every field of a table is named: a new one is compared here, or says
        why the layout does not read it. */
        let engine::Table {
            grid,
            props,
            rows: _,
            /* What the writer keeps of the file. */
            dirty: _,
            source_xml: _,
            body_xml: _,
            source_markup: _,
        } = &self.table;
        if *grid != table.grid || *props != table.props {
            return None;
        }
        let changed = old.range(head..old.len() - tail);
        let changed = changed.zip(new.range(head..new.len() - tail));
        let shape = old.len() == new.len() && changed.into_iter().all(|(a, b)| same_shape(a, b));
        let addr = node_addr(table);
        if shape {
            tl.styled.insert(addr, Rc::clone(&self.styled));
        }
        let styled = tl.styled(table, 0);
        if !shape {
            if !styled.same_table(&self.styled) {
                return None;
            }
            let same = |a: usize, b: usize| styled.same_row(b, &self.styled, a);
            head = (0..head).take_while(|&i| same(i, i)).count();
            let (a, b) = (old.len() - 1, new.len() - 1);
            tail = (0..tail).take_while(|&i| same(a - i, b - i)).count();
        }

        let gone = head..old.len() - tail;
        let more = new.len() - tail - head;
        tl.asks = Some(self.asks.moved_to(table, gone, more));
        let plan = TablePlan::new(tl, table, self.available_width_px, 0);
        let asks = tl.asks.take().unwrap_or_default();
        let (mut rows, mut paragraphs) = (self.rows, self.paragraphs);
        let mut weights = self.weights;
        let (changed, any) = (head..old.len() - tail, rows[0].clone());
        rows.splice(changed.clone(), std::iter::repeat_n(any, more));
        weights.splice(changed.clone(), std::iter::repeat_n(0, more));
        paragraphs.splice(changed, std::iter::repeat_n(0, more));

        /* The rows to lay out: the changed ones, a last row that was not the
        last one or is it no more, … */
        let mut stale = vec![false; new.len()];
        stale[head..head + more].fill(true);
        if tail == 0 {
            stale[old.len().min(new.len()) - 1] = true;
        }
        if head > 0 && continues_merge(old.get(head)) {
            stale[head - 1] = true;
        }
        /* … those that come out otherwise in the new columns … */
        let bits = |c: &[f32]| c.iter().map(|w| w.to_bits()).collect::<Vec<_>>();
        if bits(&plan.columns) != bits(&self.columns) || plan.width != self.width {
            for (i, row) in rows.iter_mut().enumerate() {
                stale[i] = stale[i] || !plan.take_in(i, row);
            }
        }
        /* … and what merges tie to them. */
        let tied: Vec<bool> = new.iter().map(|r| continues_merge(Some(r))).collect();
        for i in 1..new.len() {
            stale[i] |= tied[i] && stale[i - 1];
        }
        for i in (1..new.len()).rev() {
            stale[i - 1] |= tied[i] && stale[i];
        }
        /* A row that is taken over, by itself. */
        let first = stale.iter().position(|&s| s).unwrap_or(new.len());
        if let Some(i) = first.checked_sub(1).filter(|&i| !tied[i]) {
            let mut again = plan.lay_out(tl, i..i + 1);
            plan.settle(tl, &mut again, i);
            again.iter_mut().for_each(|row| _ = number_row(row));
            let known = &rows[i];
            let same = again.iter().all(|row| {
                row.cells == known.cells
                    && row.size == known.size
                    && row.border_above.to_bits() == known.border_above.to_bits()
                    && row.border_closing.to_bits() == known.border_closing.to_bits()
            });
            if !same {
                note_layout_degradation(LayoutDegradeReason::TableCacheMismatch);
                return None;
            }
        }

        let mut from = first;
        while from < new.len() {
            let run = from + stale[from..].iter().take_while(|&&s| s).count();
            let mut fresh = plan.lay_out(tl, from..run);
            plan.settle(tl, &mut fresh, from);
            for (i, mut row) in (from..run).zip(fresh) {
                paragraphs[i] = number_row(&mut row);
                weights[i] = row_box_bytes(&row);
                rows[i] = row;
            }
            let next = stale[run..].iter().position(|&s| s);
            from = next.map_or(new.len(), |n| run + n);
        }
        for (i, row) in rows.iter_mut().enumerate() {
            row.source_row = i as u32;
        }
        let kept = Self {
            table: table.clone(),
            available_width_px: self.available_width_px,
            styled,
            asks,
            columns: plan.columns.clone(),
            width: plan.width,
            rows,
            paragraphs,
            bytes: weights.iter().sum(),
            weights,
            left: false,
        };
        let laid = plan.table_box(kept.rows.clone());
        Some((kept, laid))
    }
}

#[cfg(not(test))]
fn kept_rows() -> usize {
    KEPT_ROWS
}

#[cfg(test)]
fn kept_rows() -> usize {
    SHORTEST.with(std::cell::Cell::get)
}

#[cfg(test)]
thread_local! {
    /// Test-only: [`KEPT_ROWS`] of this thread, so that small tables are
    /// kept too.
    pub(crate) static SHORTEST: std::cell::Cell<usize> = const { std::cell::Cell::new(KEPT_ROWS) };
}
