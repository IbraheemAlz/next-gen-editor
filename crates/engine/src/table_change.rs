//! Issue #660 — the tracked changes of how a table is set: its own
//! properties (`<w:tblPrChange>`), a row's (`<w:trPrChange>`), a cell's
//! (`<w:tcPrChange>`; ECMA-376 §17.13.5.34, .37, .36) and the widths its
//! columns had (`<w:tblGridChange>`, .33).
//!
//! A record is part of the properties it is about, as a paragraph's is
//! ([`crate::para_change`]): one record, of how they were at first, gone when
//! they are like that again. One that was read from a file also keeps riding
//! the grab bag, and the writer puts those bytes back.
//!
//! What a record does not say: that a row was put in or deleted
//! ([`RowProperties::revisions`]) and that cells came, went or were merged
//! (`<w:cellIns>`, `<w:cellDel>`, `<w:cellMerge>`, `<w:vMerge>`). A rejection
//! leaves those alone, and a command that gives a table other rows, columns
//! or cells never comes through here.

use serde::{Deserialize, Serialize};

use crate::clear_format::{element_end, element_name, tag_end};
use crate::revision_refs::{RevisionPick, RevisionSlot};
use crate::{
    Block, BlockPath, CellProperties, DocumentTree, GrabBag, MAX_TABLE_COLS, MAX_TABLE_NESTING,
    PathStep, ReviewStamp, Revision, RowProperties, SourceElement, Table, TableLayout,
    TableProperties, TableRow, replace_block_in_top,
};

/// The properties of a table, a row or a cell as they were (module docs).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PropsChange<T> {
    /// `w:author` / `w:date` / `w:id`, as a `FormatChange` revision
    /// (`start` / `end` unused).
    pub revision: Revision,
    /// They hold no change of their own ([`TrackedProps::to_record`]).
    #[serde(default)]
    pub before: T,
    /// Of a table: the widths its columns had, empty while they still have
    /// them. Always empty for a row and a cell.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grid: Vec<i32>,
}

/// What the properties of a table, a row and a cell have in common here.
pub trait TrackedProps: Clone + PartialEq {
    /// The element they are read from.
    const ELEMENT: &'static str;
    /// The child of it that holds the record.
    const RECORD: &'static str;
    /// The children of it that are changes of their own.
    const OTHER_CHANGES: &'static [&'static str] = &[];

    fn change(&self) -> Option<&PropsChange<Self>>;
    fn change_mut(&mut self) -> &mut Option<Box<PropsChange<Self>>>;
    fn grab_bag_mut(&mut self) -> &mut Option<Box<GrabBag>>;
    /// Take over from `live` what a record of these properties does not say
    /// (module docs) and what no child of the grab bag holds.
    fn keep_own(&mut self, _live: &Self) {}

    /// These properties without a record and without changes of their own.
    fn to_record(&self) -> Self {
        let mut out = self.clone();
        *out.change_mut() = None;
        out.leave_out(|name| {
            let is = |other: &&str| other.as_bytes() == name;
            is(&Self::RECORD) || Self::OTHER_CHANGES.iter().any(is)
        });
        out
    }

    /// Drop the children of the grab bag `goes` names; the first of them.
    fn leave_out(&mut self, goes: impl Fn(&[u8]) -> bool) -> Option<Vec<u8>> {
        let bag = self.grab_bag_mut();
        let fragments = &mut bag.as_deref_mut()?.fragments;
        let first = fragments.iter().find(|f| goes(element_name(f))).cloned();
        if first.is_some() {
            fragments.retain(|f| !goes(element_name(f)));
        }
        if fragments.is_empty() {
            *bag = None;
        }
        first
    }

    /// Whether a file brought the record.
    fn holds_record_xml(&self) -> bool;

    /// The record's own bytes in the file it came from, taken out of the bag.
    fn take_record_xml(&mut self) -> Option<Vec<u8>> {
        self.leave_out(|name| name == Self::RECORD.as_bytes())
    }

    /// Settle the record after a command made these properties of `was` and
    /// columns as wide as `now` of ones as wide as `then`. Whether it moved.
    fn settle(
        &mut self,
        was: &Self,
        (then, now): (&[i32], &[i32]),
        review: Option<ReviewStamp<'_>>,
    ) -> bool {
        let looks = self.to_record();
        let looked = was.to_record();
        if then == now && looks == looked {
            return false;
        }
        if let Some(change) = self.change_mut().as_deref_mut() {
            let first = match change.grid.is_empty() {
                true => then,
                false => &change.grid,
            };
            let grid = match first == now {
                true => Vec::new(),
                false => first.to_vec(),
            };
            let mut before = change.before.clone();
            before.keep_own(&looks);
            if grid.is_empty() && before == looks {
                *self.change_mut() = None;
                self.take_record_xml();
                return true;
            }
            let moved = change.grid != grid;
            change.grid = grid;
            return moved;
        }
        *self.change_mut() = review.map(|stamp| {
            let mut before = looked;
            before.forget_own();
            Box::new(PropsChange {
                revision: stamp.format_change(),
                before,
                grid: match then == now {
                    true => Vec::new(),
                    false => then.to_vec(),
                },
            })
        });
        self.change().is_some()
    }

    /// Take from `live` what a file says beside the element.
    fn keep_beside(&mut self, _live: &Self) {}

    /// Leave out of a new record what no record may hold.
    fn forget_own(&mut self) {}

    /// Accept or reject the change, in the properties and in `source`, the
    /// bytes they were read from.
    fn resolve(&mut self, source: Option<&mut Option<SourceElement<Self>>>, accept: bool) {
        let mut none = None;
        let source = source.unwrap_or(&mut none);
        let current = source.as_ref().is_some_and(|el| el.model == *self);
        let Some(change) = self.change_mut().take() else {
            return;
        };
        let record = self.take_record_xml();
        let mut edited = false;
        if accept {
            if let Some(el) = source.as_mut().filter(|_| current) {
                edited = true;
                cut_child(&mut el.xml, Self::RECORD);
                el.model = self.clone();
            }
        } else {
            let mut before = change.before.to_record();
            before.keep_own(self);
            for f in GrabBag::fragments_of(self.grab_bag_mut()) {
                let is = |other: &&str| other.as_bytes() == element_name(f);
                if Self::OTHER_CHANGES.iter().any(is) {
                    GrabBag::push_into(before.grab_bag_mut(), f.clone());
                }
            }
            *self = before;
            /* What a file records is, once it is rejected, the element. */
            let spelled = record.as_deref().and_then(|r| child(r, Self::ELEMENT));
            if let (Some(el), Some(xml)) = (source.as_mut(), spelled) {
                edited = true;
                el.xml = xml.to_vec();
                for name in Self::OTHER_CHANGES.iter().chain([&Self::RECORD]) {
                    cut_child(&mut el.xml, name);
                }
                el.model = change.before;
                el.model.keep_beside(self);
            }
        }
        /* A table has its element always (`CT_Tbl`), be it empty. */
        let may_go = Self::ELEMENT != "w:tblPr";
        let nothing = |el: &SourceElement<Self>| may_go && is_empty_element(&el.xml);
        if edited && source.as_ref().is_some_and(nothing) {
            *source = None;
        }
    }
}

macro_rules! bag_and_change {
    ($element:literal, $record:literal) => {
        const ELEMENT: &'static str = $element;
        const RECORD: &'static str = $record;
        fn change(&self) -> Option<&PropsChange<Self>> {
            self.change.as_deref()
        }
        fn change_mut(&mut self) -> &mut Option<Box<PropsChange<Self>>> {
            &mut self.change
        }
        fn grab_bag_mut(&mut self) -> &mut Option<Box<GrabBag>> {
            &mut self.grab_bag
        }
        fn holds_record_xml(&self) -> bool {
            let fragments = GrabBag::fragments_of(&self.grab_bag);
            let is = |f: &Vec<u8>| element_name(f) == Self::RECORD.as_bytes();
            fragments.iter().any(is)
        }
    };
}

impl TrackedProps for TableProperties {
    bag_and_change!("w:tblPr", "w:tblPrChange");
}

impl TrackedProps for RowProperties {
    bag_and_change!("w:trPr", "w:trPrChange");

    fn keep_own(&mut self, live: &Self) {
        self.revisions.clone_from(&live.revisions);
        self.keep_beside(live);
    }

    fn keep_beside(&mut self, live: &Self) {
        self.exceptions.clone_from(&live.exceptions);
    }

    fn forget_own(&mut self) {
        self.revisions.clear();
        self.exceptions = None;
    }
}

impl TrackedProps for CellProperties {
    const OTHER_CHANGES: &'static [&'static str] = &["w:cellIns", "w:cellDel", "w:cellMerge"];
    bag_and_change!("w:tcPr", "w:tcPrChange");

    fn keep_own(&mut self, live: &Self) {
        self.v_merge = live.v_merge;
    }
}

/// Where the child `name` of the element `xml` is.
fn child_at(xml: &[u8], name: &str) -> Option<(usize, usize)> {
    let mut at = tag_end(xml, 0)?;
    if xml[..at].ends_with(b"/>") {
        return None;
    }
    loop {
        let lt = at + xml.get(at..)?.iter().position(|&b| b == b'<')?;
        if xml[lt..].starts_with(b"</") {
            return None;
        }
        let end = element_end(xml, lt)?;
        if element_name(&xml[lt..end]) == name.as_bytes() {
            return Some((lt, end));
        }
        at = end;
    }
}

fn child<'a>(xml: &'a [u8], name: &str) -> Option<&'a [u8]> {
    child_at(xml, name).map(|(start, end)| &xml[start..end])
}

pub(crate) fn cut_child(xml: &mut Vec<u8>, name: &str) {
    while let Some((start, end)) = child_at(xml, name) {
        xml.drain(start..end);
    }
}

fn is_empty_element(xml: &[u8]) -> bool {
    tag_end(xml, 0).is_some_and(|head| {
        xml[..head].ends_with(b"/>") || xml[head..].trim_ascii_start().starts_with(b"</")
    })
}

impl TableRow {
    /// The row or one of its cells was set another way.
    pub fn has_props_change(&self) -> bool {
        self.props.change.is_some() || self.cells.iter().any(|c| c.props.change.is_some())
    }

    /// The same cells with other properties.
    fn set_otherwise_than(&self, was: &TableRow) -> bool {
        let mut cells = self.cells.iter().zip(&was.cells);
        self.cells.len() == was.cells.len()
            && (self.props != was.props || cells.any(|(now, was)| now.props != was.props))
    }
}

impl Table {
    /// The table, one of its rows or one of its cells was set another way.
    pub fn has_props_change(&self) -> bool {
        self.props.change.is_some() || self.rows.iter().any(TableRow::has_props_change)
    }

    /// Settle the records after a command set `was` as this table is set.
    fn settle_changes(&mut self, was: &Table, review: Option<ReviewStamp<'_>>) {
        let columns = (&was.grid[..], &self.grid[..]);
        let from_file = self.props.holds_record_xml();
        self.props.settle(&was.props, columns, review);
        if from_file && self.props.change.is_none() {
            self.cut_recorded_grid();
        }
        for (r, was) in was.rows.iter().enumerate() {
            let set = |now: &TableRow| now.set_otherwise_than(was);
            if !self.rows.get(r).is_some_and(set) {
                continue;
            }
            let Some(row) = self.rows.get_mut(r) else {
                continue;
            };
            row.props.settle(&was.props, (&[], &[]), review);
            for (cell, was) in row.cells.iter_mut().zip(&was.cells) {
                cell.props.settle(&was.props, (&[], &[]), review);
            }
        }
    }

    /// The half of the table's record that stands in the bytes of its grid
    /// goes with the other one.
    fn cut_recorded_grid(&mut self) {
        let source = self.source_markup.as_deref_mut();
        if let Some(grid) = source.and_then(|m| m.grid.as_mut()) {
            cut_child(&mut grid.xml, "w:tblGridChange");
        }
    }

    /// This table, which stands at `at`, with the changes `pick` selects
    /// accepted or rejected; `None` when it has none of them.
    fn with_changes_resolved(
        &self,
        at: &BlockPath,
        accept: bool,
        pick: &RevisionPick,
    ) -> Option<Self> {
        let mut out = self.clone();
        let mut any = false;
        if self.props.change.is_some() && pick.of_table(at, RevisionSlot::Table) {
            any = true;
            out.resolve_own_change(accept);
        }
        for (r, was) in self.rows.iter().enumerate() {
            let row = r as u32;
            let of_row =
                was.props.change.is_some() && pick.of_table(at, RevisionSlot::RowProps { row });
            let picked = |col: u32| pick.of_table(at, RevisionSlot::CellProps { row, col });
            let cells: Vec<usize> = (was.cells.iter().zip(0u32..))
                .filter(|(c, col)| c.props.change.is_some() && picked(*col))
                .map(|(_, col)| col as usize)
                .collect();
            if !of_row && cells.is_empty() {
                continue;
            }
            let Some(row) = out.rows.get_mut(r) else {
                continue;
            };
            any = true;
            if of_row {
                let source = row.source_markup.as_deref_mut().map(|m| &mut m.tr_pr);
                row.props.resolve(source, accept);
            }
            for c in cells {
                let cell = &mut row.cells[c];
                let source = cell.source_markup.as_deref_mut().map(|m| &mut m.tc_pr);
                cell.props.resolve(source, accept);
            }
        }
        if !any {
            return None;
        }
        out.keep_shape_of(self);
        out.dirty = true;
        out.source_xml = None;
        Some(out)
    }

    fn resolve_own_change(&mut self, accept: bool) {
        let columns = self.props.change().map(|c| c.grid.clone());
        let from_file = self.props.holds_record_xml();
        let mut source = self.source_markup.as_deref_mut();
        self.props
            .resolve(source.as_deref_mut().map(|m| &mut m.tbl_pr), accept);
        let Some(columns) = columns.filter(|c| !accept && !c.is_empty()) else {
            if from_file {
                self.cut_recorded_grid();
            }
            return;
        };
        let source = source.and_then(|m| m.grid.as_mut());
        let recorded = source.and_then(|grid| {
            let change = child(&grid.xml, "w:tblGridChange")?;
            let xml = child(change, "w:tblGrid")?.to_vec();
            Some((grid, xml))
        });
        if let Some((grid, xml)) = recorded {
            (grid.xml, grid.model) = (xml, columns.clone());
        }
        self.grid = columns;
    }

    /// A rejection gives the cells the columns they covered and the table the
    /// ones it had. When those do not fit together, because columns came or
    /// went since or only one of the changes was decided, the shape stays the
    /// one `now` has.
    fn keep_shape_of(&mut self, now: &Table) {
        let fits = |t: &Table| t.rows.iter().all(|r| r.grid_columns() == t.grid.len());
        let too_wide = |r: &TableRow| r.grid_columns() > MAX_TABLE_COLS as usize;
        if fits(self) || !(fits(now) || self.rows.iter().any(too_wide)) {
            return;
        }
        if self.grid.len() != now.grid.len() {
            self.grid.clone_from(&now.grid);
        }
        for (r, was) in now.rows.iter().enumerate() {
            let Some(row) = self.rows.get_mut(r) else {
                continue;
            };
            row.props.grid_before = was.props.grid_before;
            row.props.grid_after = was.props.grid_after;
            for (cell, was) in row.cells.iter_mut().zip(&was.cells) {
                cell.props.grid_span = was.props.grid_span;
            }
        }
    }
}

/// Every table of `blocks`, whose container is at `steps`, that has a record.
fn changed_tables<'a>(
    blocks: impl Iterator<Item = &'a Block>,
    steps: &mut Vec<PathStep>,
    depth: u32,
    out: &mut Vec<BlockPath>,
) {
    if depth >= MAX_TABLE_NESTING {
        return;
    }
    for (block, i) in blocks.zip(0u32..) {
        let Block::Table(table) = block else { continue };
        steps.push(PathStep::Block(i));
        if table.has_props_change() {
            let steps = steps.clone();
            out.push(BlockPath { steps });
        }
        for (cells, row) in table.rows.iter().map(|r| &r.cells).zip(0u32..) {
            for (cell, col) in cells.iter().zip(0u32..) {
                steps.push(PathStep::Cell { row, col });
                changed_tables(cell.blocks.iter(), steps, depth + 1, out);
                steps.pop();
            }
        }
        steps.pop();
    }
}

impl DocumentTree {
    /// The ONE recorder of changes to how a table is set. `self` is what a
    /// command made of `before` by setting the table at `path` another way:
    /// its rows, columns and cells are the same. With `review` the table, each
    /// row and each cell that changed records what it was, unless a record is
    /// there already; one that is as recorded again loses the record, whoever
    /// made it so. `None`: with `review`, what a row says over its table
    /// (`<w:tblPrEx>`) would change, and no record here says how it was.
    pub fn settle_table_changes(
        mut self,
        before: &Self,
        path: &BlockPath,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<Self> {
        let tables = self.table_at_path(path).zip(before.table_at_path(path));
        let Some((now, was)) = tables else {
            return Some(self);
        };
        let mut rows = now.rows.iter().zip(was.rows.iter());
        let beside =
            |(now, was): (&TableRow, &TableRow)| now.props.exceptions != was.props.exceptions;
        if review.is_some() && rows.any(beside) {
            return None;
        }
        /* A command finds the columns a table of fixed widths shows; when it
        did not change them, the grid stays as the file has it. */
        let shown = (now.grid != was.grid
            && was.props.layout_in(&before.table_styles) == TableLayout::Fixed)
            .then(|| {
                let mut shown = was.clone();
                shown.adopt_fixed_columns();
                shown.grid
            });
        let left_alone = shown.is_some_and(|columns| columns == now.grid);
        if !left_alone && review.is_none() && !was.has_props_change() {
            return Some(self);
        }
        let mut table = now.clone();
        if left_alone {
            table.grid.clone_from(&was.grid);
        }
        table.settle_changes(was, review);
        let _ = replace_block_in_top(&mut self.blocks, path, Block::Table(table));
        Some(self)
    }

    /// Accept or reject the changes of tables, rows and cells `pick` selects.
    pub(crate) fn resolve_table_changes(&mut self, accept: bool, pick: &RevisionPick) {
        let mut paths = Vec::new();
        changed_tables(self.blocks.iter(), &mut Vec::new(), 0, &mut paths);
        for path in paths {
            let table = self.table_at_path(&path);
            if let Some(next) = table.and_then(|t| t.with_changes_resolved(&path, accept, pick)) {
                let _ = replace_block_in_top(&mut self.blocks, &path, Block::Table(next));
            }
        }
    }
}

#[cfg(test)]
#[path = "table_change_tests.rs"]
mod tests;
