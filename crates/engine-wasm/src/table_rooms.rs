//! Issue #875 — the room a table's borders take in its layout, resolved
//! once per table from the strokes its cells paint
//! (`engine::resolve_table_format`). What a border takes and where it
//! stands is `layout::table_border`'s; this module finds, for every edge,
//! the strokes of the two cells it separates and keeps the thicker one, as
//! the painter does. Cells that stand apart (issue #877) share no edge: each
//! has the room of its own four lines and the space around its box.
//!
//! It also says where the table's grid stands beside the text around it: by
//! the outer side of its lines or by its text (issue #183).

use engine::{Alignment, BorderStroke, CellBorders, CellFormat, TableFormat, VMergeRole};
use layout::CellGap;

use crate::{StyleContext, twips_to_layout_px};

/// A table's resolved cell formatting and the room of its borders.
pub(crate) struct StyledTable {
    pub format: TableFormat,
    pub rooms: TableRooms,
}

/// What stands between a cell's edges (the grid lines at its sides, the top
/// and bottom of its row) and its content, in layout units: its margins and
/// its borders' room. `start` / `end` are logical.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CellPadding {
    pub top: f32,
    pub bottom: f32,
    pub start: f32,
    pub end: f32,
    /// The part of them outside the cell's own box, `left` the start.
    pub gap: CellGap,
}

#[derive(Default, PartialEq)]
struct RowRooms {
    /// The room of the line above the row.
    above: f32,
    /// The thickness of its bottom border where another row follows.
    below: f32,
    /// The room above it where it opens a part of the table and below it
    /// where it closes one (issue #923).
    part: [f32; 2],
    /// Per cell, the thickness of the lines at its start and its end.
    sides: Vec<[f32; 2]>,
    /// Issue #877 — per cell of a row whose cells stand apart.
    apart: Vec<Apart>,
}

/// What a cell that stands apart has around its content besides its margins
/// and side lines.
#[derive(Default, PartialEq)]
struct Apart {
    /// The thickness of its top and its bottom line.
    lines: [f32; 2],
    gap: CellGap,
}

/// The room every border of one table takes. All zero for a table without
/// borders.
#[derive(Default)]
pub(crate) struct TableRooms {
    rows: Vec<RowRooms>,
    outside: [f32; 2],
    /// Issue #183 — of a table that stands by its text: how far its grid
    /// reaches past the text area, at the start and at the end.
    reach: Option<[f32; 2]>,
    /// Issue #184 — how far in a table in a cell stands from the cell's
    /// leading edge: room it takes there besides its own.
    indent: f32,
}

impl StyledTable {
    /// `table` at nesting level `depth`. Only a table of the page itself can
    /// stand by its text (measured: one in a cell stands by its lines in
    /// every mode).
    pub(crate) fn new(
        table: &engine::Table,
        sctx: &StyleContext,
        depth: u32,
        scale: f32,
    ) -> StyledTable {
        let format = engine::resolve_table_format(table, sctx.table_styles());
        let mut rooms = TableRooms::new(table, &format, scale);
        if depth == 0 && stands_by_text(sctx) {
            let reach = format.text_reach();
            rooms.reach = Some(reach.map(|twips| twips_to_layout_px(twips, scale)));
        }
        let by_edge = !matches!(
            format.props.alignment,
            Some(Alignment::Center | Alignment::End)
        );
        if depth > 0 && by_edge {
            /* One that hangs out of the cell still asks for its width. */
            let twips = format.props.indent_twips.unwrap_or(0).max(0);
            rooms.indent = twips_to_layout_px(twips, scale);
        }
        StyledTable { format, rooms }
    }

    /// Issue #1071 — whether the two tables have the same beside their rows.
    pub(crate) fn same_table(&self, other: &Self) -> bool {
        let of_rooms = |r: &TableRooms| (r.outside, r.reach);
        self.format.same_table(&other.format) && of_rooms(&self.rooms) == of_rooms(&other.rooms)
    }

    /// Whether row `row` gets the same from its table as row `at` of `other`.
    pub(crate) fn same_row(&self, row: usize, other: &Self, at: usize) -> bool {
        self.format.same_row(row, &other.format, at)
            && self.rooms.rows.get(row) == other.rooms.rows.get(at)
    }
}

/// Issue #183 — whether the tables of the document lay out as before Word
/// 2013. A layout outside a document has none and is a new one's.
pub(crate) fn stands_by_text(sctx: &StyleContext) -> bool {
    sctx.settings.is_some_and(|s| s.tables_stand_by_text())
}

impl TableRooms {
    fn new(table: &engine::Table, format: &TableFormat, scale: f32) -> TableRooms {
        if format.is_spaced() {
            return TableRooms::apart(table, format, scale);
        }
        let plain = |b: &CellBorders| {
            b.top.is_none() && b.left.is_none() && b.bottom.is_none() && b.right.is_none()
        };
        if plain(&format.frame) && format.rows.iter().flatten().all(|c| plain(&c.borders)) {
            return TableRooms::default();
        }
        let none = CellFormat::default();
        let room = |edge| layout::border_room(edge, scale);
        let outer = [room(&format.frame.top), room(&format.frame.bottom)];
        let mut out = TableRooms::default();
        let last_col = table.rows.iter().map(|r| r.cells_end()).max();
        /* The row above, per grid column: the look of the cell there (a
        vertical merge has that of the cell that starts it). */
        let mut above: Vec<&CellFormat> = Vec::new();
        for (ri, row) in table.rows.iter().enumerate() {
            let mut rooms = RowRooms::default();
            /* Issue #986 — nothing stands on the columns a row skips. */
            let mut here: Vec<&CellFormat> = vec![&none; usize::from(row.props.grid_before)];
            let mut owners: Vec<&CellBorders> = Vec::with_capacity(row.cells.len());
            for (ci, cell) in row.cells.iter().enumerate() {
                let col = here.len();
                let continues = matches!(cell.props.v_merge, VMergeRole::Continue);
                let look = if continues {
                    above.get(col).copied().unwrap_or(&none)
                } else {
                    format.cell(ri, ci).unwrap_or(&none)
                };
                let own = &look.borders;
                here.resize(col + usize::from(cell.props.grid_span.max(1)), look);
                if !continues {
                    rooms.above = rooms.above.max(room(&own.top));
                    for up in above.iter().take(here.len()).skip(col) {
                        rooms.above = rooms.above.max(room(&up.borders.bottom));
                    }
                }
                rooms.below = rooms.below.max(room(&own.bottom));
                owners.push(own);
                for (side, edge) in [&own.top, &own.bottom].into_iter().enumerate() {
                    let line = if look.table_lines[side] {
                        outer[side]
                    } else {
                        room(edge)
                    };
                    rooms.part[side] = rooms.part[side].max(line);
                }
            }
            for (ci, own) in owners.iter().enumerate() {
                let before = ci.checked_sub(1).map_or(0.0, |p| room(&owners[p].right));
                let after = owners.get(ci + 1).map_or(0.0, |n| room(&n.left));
                rooms
                    .sides
                    .push([room(&own.left).max(before), room(&own.right).max(after)]);
            }
            /* Only a row that begins with the table has its first line at
            the table's side. */
            if let Some(first) = rooms.sides.first().filter(|_| row.props.grid_before == 0) {
                out.outside[0] = out.outside[0].max(first[0] / 2.0);
            }
            if let Some(last) = rooms.sides.last().filter(|_| last_col == Some(here.len())) {
                out.outside[1] = out.outside[1].max(last[1] / 2.0);
            }
            out.rows.push(rooms);
            above = here;
        }
        out
    }

    /// Issue #877 — [`Self::new`] for cells that stand apart (measured in
    /// Word): a cell's box keeps the row's spacing from every edge of its
    /// place in the grid, and twice that from the table's frame, whose side
    /// lines are centred on the outer grid lines.
    fn apart(table: &engine::Table, format: &TableFormat, scale: f32) -> TableRooms {
        let room = |edge| layout::border_room(edge, scale);
        let frame = &format.frame;
        let outside = [room(&frame.left) / 2.0, room(&frame.right) / 2.0];
        let last_col = table.rows.iter().map(|r| r.cells_end()).max();
        let rows = table.rows.iter().enumerate().map(|(ri, row)| {
            let space = twips_to_layout_px(format.spacing(ri), scale);
            let part = [room(&frame.top) + space, room(&frame.bottom) + space];
            let mut out = RowRooms {
                above: if ri == 0 { part[0] } else { 0.0 },
                part,
                ..RowRooms::default()
            };
            for (ci, col, span) in row.grid_extents() {
                let own = format.cell(ri, ci).map(|c| &c.borders);
                let line = |edge: fn(&CellBorders) -> &Option<BorderStroke>| {
                    own.map_or(0.0, |b| room(edge(b)))
                };
                let beside = |at_side: bool, outside: f32| {
                    if at_side {
                        outside + 2.0 * space
                    } else {
                        space
                    }
                };
                out.sides.push([line(|b| &b.left), line(|b| &b.right)]);
                out.apart.push(Apart {
                    lines: [line(|b| &b.top), line(|b| &b.bottom)],
                    gap: CellGap {
                        left: beside(col == 0, outside[0]),
                        top: out.above + space,
                        right: beside(last_col == Some(col + span), outside[1]),
                        bottom: space,
                    },
                });
            }
            out
        });
        TableRooms {
            rows: rows.collect(),
            outside,
            ..TableRooms::default()
        }
    }

    /// The room of the line above row `row`: its top border, or the frame
    /// above the first of cells that stand apart.
    pub(crate) fn above(&self, row: usize) -> f32 {
        self.rows.get(row).map_or(0.0, |r| r.above)
    }

    /// The room of row `row`'s bottom border where another row follows.
    pub(crate) fn below(&self, row: usize) -> f32 {
        self.rows.get(row).map_or(0.0, |r| r.below)
    }

    /// Issue #923 — the room above row `row` where it opens a part of the
    /// table, and below it where it closes one.
    pub(crate) fn part(&self, row: usize) -> [f32; 2] {
        self.rows.get(row).map_or([0.0; 2], |r| r.part)
    }

    /// How much taller row `row` is than its `<w:trHeight>` says, the room
    /// that closes the table aside (issue #875, measured): `atLeast` counts
    /// the row without its borders, `exact` with them. Not measured for
    /// cells that stand apart (issue #877): an exact height is taken from
    /// row to row, any other leaves the spacing out too.
    pub(crate) fn beside_height(&self, row: usize, exact: bool) -> f32 {
        let Some(r) = self.rows.get(row) else {
            return 0.0;
        };
        if r.apart.is_empty() {
            return if exact { 0.0 } else { r.above };
        }
        if exact {
            return r.above;
        }
        let around = |c: &Apart| c.lines[0] + c.lines[1] + c.gap.top + c.gap.bottom;
        r.apart.iter().map(around).fold(0.0, f32::max)
    }

    /// How far the grid of a table aligned `alignment` stays off the edges
    /// of its band, at the start and at the end: half the borders there, or
    /// (negative) the cell margins it reaches past them by. A centred table
    /// stands in the middle by its lines either way (measured).
    pub(crate) fn outside(&self, alignment: Option<Alignment>) -> [f32; 2] {
        match self.reach {
            Some([start, end]) if alignment != Some(Alignment::Center) => [-start, -end],
            _ => self.outside,
        }
    }

    /// How much more room than its grid a table in a cell takes: its outer
    /// lines and its indent.
    pub(crate) fn outside_width(&self) -> f32 {
        self.outside[0] + self.outside[1] + self.indent
    }

    /// How wide the grid of a table that fills `band` is: from outer edge to
    /// outer edge it is as wide as the band, or its text is.
    pub(crate) fn inside(&self, band: f32) -> f32 {
        let room = match self.reach {
            Some([start, end]) => band + start + end,
            None => band - self.outside_width(),
        };
        room.max(0.0)
    }

    /// The padding of the cell `(row, cell)` of the table `format` is of:
    /// the margins it has, with the room of its borders.
    pub(crate) fn padding(
        &self,
        format: &TableFormat,
        (row, cell): (usize, usize),
        scale: f32,
    ) -> CellPadding {
        let eff = format
            .cell(row, cell)
            .map(|c| c.margins)
            .unwrap_or_default();
        let px = |twips| twips_to_layout_px(twips, scale);
        let [start, end] = self
            .rows
            .get(row)
            .and_then(|r| r.sides.get(cell))
            .copied()
            .unwrap_or_default();
        if let Some(own) = self.rows.get(row).and_then(|r| r.apart.get(cell)) {
            /* The lines stand inside the cell's box at their full
            thickness. */
            let gap = own.gap;
            return CellPadding {
                top: gap.top + own.lines[0] + px(eff.top_twips),
                bottom: gap.bottom + own.lines[1] + px(eff.bottom_twips),
                start: gap.left + px(eff.left_twips).max(start),
                end: gap.right + px(eff.right_twips).max(end),
                gap,
            };
        }
        CellPadding {
            top: self.above(row) + px(eff.top_twips),
            bottom: px(eff.bottom_twips),
            start: layout::cell_inset(px(eff.left_twips), start),
            end: layout::cell_inset(px(eff.right_twips), end),
            gap: CellGap::default(),
        }
    }
}
