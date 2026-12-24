//! Issue #915 — rows nothing of which shows.
//!
//! A row of hidden text takes no room, no line and no border. The table is
//! laid out WITHOUT it ([`engine::HiddenText::shown_table`]), so it looks
//! like a table that never had the row: its lines, its bands, its repeated
//! head and the places where a page may cut it. Which row of the document a
//! laid-out row is says [`TableRowBox::source_row`]; nothing may find a row
//! by the place of its box. Whether it is the first one says
//! [`TableRowBox::opens_table`], not its number (#1429).

use super::*;
use std::rc::Rc;

/// A table without its rows that take no room, and which row of the table
/// each of its rows is.
pub(super) type ShownTable = (engine::Table, Vec<u32>);

impl TableLayout<'_, '_> {
    /// `table` as it is laid out, where that is not all of it. Kept as long
    /// as the layout runs: the memos know its nodes by their addresses.
    pub(super) fn shown(&mut self, table: &engine::Table) -> Option<Rc<ShownTable>> {
        let hidden = self.sctx.hidden;
        self.shown
            .entry(node_addr(table))
            .or_insert_with(|| hidden.shown_table(table).map(Rc::new))
            .clone()
    }
}

/// One grid layout of `table` (nesting level `depth`), reached through the
/// memo for inner tables.
pub(super) fn layout_table_box_uncached(
    tl: &mut TableLayout<'_, '_>,
    table: &engine::Table,
    available_width_px: f32,
    depth: u32,
) -> TableBox {
    let Some(shown) = tl.shown(table) else {
        return layout_shown_table(tl, table, available_width_px, depth);
    };
    let (seen, rows) = &*shown;
    let mut out = layout_shown_table(tl, seen, available_width_px, depth);
    number_as_in_document(&mut out, rows);
    out
}

/// The rows of `out` are rows `rows` of the table in the document.
pub(super) fn number_as_in_document(out: &mut TableBox, rows: &[u32]) {
    for row in &mut out.rows {
        row.first_shown = row.source_row == 0;
        row.source_row = rows[row.source_row as usize];
    }
}
