//! Issue #864 — what Word's Table Properties dialog and the table menus
//! set: the table's place and preferred width, the header / page-break /
//! height properties of its rows, the preferred width of its columns, the
//! vertical alignment of its cells.
//!
//! ONE entry point, [`DocumentTree::try_edit_table_props`]: a
//! [`TablePropsEdit`] holds everything one OK changes, so the caller pushes
//! one undo step; `None` when nothing changed (#642). Columns are GRID
//! columns, ranges are inclusive and unordered, and whatever lies past the
//! table's end is ignored.
//!
//! ## Two records of a column's width
//!
//! `<w:tblGrid>` holds the widths the columns were last laid out with,
//! `<w:tcW>` on every cell the width the author asked for. Word lays a table
//! out from the second and rewrites the first; an application that reads
//! only one of them must find the same answer. So every edit here moves both:
//! a cell states the sum of the grid columns it spans
//! ([`states_grid_width`]), and a table whose cells stated nothing (an older
//! document of ours, a pasted table) states its grid from its first width
//! edit on, so the columns nobody touched stay where they are.

use crate::cell_look;
use crate::table_style::{cell_style_text, cell_style_v_align, row_style};
use crate::text_ground::NO_COLOR;
use crate::{
    Alignment, BlockPath, CellBorders, CellMargins, CellTextDirection, CellWidth, DocumentTree,
    GridRect, MAX_POINT_FIELD_TWIPS, RowFormat, RowHeight, RowProperties, StyledRowProps, Table,
    TableFormat, TableLayout, TableLook, TableRow, TextTurn, VMergeRole, VerticalAlign,
    row_extents,
};

/// One change of a table's properties; `None` leaves a property alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TablePropsEdit {
    /// `<w:bidiVisual>` ([`DocumentTree::try_set_table_bidi_visual`]).
    pub bidi_visual: Option<bool>,
    /// `<w:jc>`: `Start`, `Center` or `End` (reading direction).
    pub alignment: Option<Alignment>,
    /// `<w:tblInd>`.
    pub indent_twips: Option<i32>,
    /// `<w:tblW>`. A width in twips or percent scales the columns to it.
    pub width: Option<CellWidth>,
    /// `<w:tblLook>`: which parts of the table style apply.
    pub look: Option<TableLook>,
    pub rows: Option<RowPropsEdit>,
    pub columns: Option<ColumnPropsEdit>,
    pub cells: Option<CellPropsEdit>,
    /// `<w:tblCellMar>`: the sides given are the table's from now on.
    pub cell_margins: Option<CellMargins>,
}

/// The rows `rows.0 ..= rows.1`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowPropsEdit {
    pub rows: (u32, u32),
    /// `<w:tblHeader>`.
    pub header: Option<bool>,
    /// `<w:cantSplit>`.
    pub cant_split: Option<bool>,
    /// `<w:trHeight>`; [`RowHeight::Auto`] removes the element.
    pub height: Option<RowHeight>,
}

/// The preferred width of grid columns `cols.0 ..= cols.1`, each.
#[derive(Clone, Debug, PartialEq)]
pub struct ColumnPropsEdit {
    pub cols: (u32, u32),
    pub width: CellWidth,
}

/// The cells of `rect`, merged cells through their visible one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CellPropsEdit {
    pub rect: GridRect,
    pub v_align: Option<VerticalAlign>,
    /// Issue #1061 — `<w:textDirection>`.
    pub text_direction: Option<CellTextDirection>,
    /// `<w:shd>`; `Some(None)` is "No Color": the cells show none, whatever
    /// their table style paints (issue #955).
    pub fill: Option<Option<[u8; 4]>>,
    /// A line that is `None` stays as it is, one of style
    /// `BorderStyle::None` is taken away; the cells around the rectangle
    /// follow on their facing side (issue #954).
    pub borders: Option<CellBorders>,
    /// `<w:tcMar>`: the sides given become the cells' own; `Some(None)`
    /// leaves the cells none of their own.
    pub margins: Option<Option<CellMargins>>,
}

/// What the rows, columns and cells of a rectangle have in common; `None`
/// where they do not agree.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SharedTableProps {
    pub header: Option<bool>,
    pub cant_split: Option<bool>,
    /// [`RowHeight::Auto`] for rows without a height.
    pub height: Option<RowHeight>,
    /// [`CellWidth::Auto`] for columns that state none.
    pub column_width: Option<CellWidth>,
    pub v_align: Option<VerticalAlign>,
    /// Issue #1061 — `Some(None)`: their text stands upright.
    pub text_turn: Option<Option<TextTurn>>,
    /// Side by side.
    pub margins: CellMargins,
    /// Whether they have margins of their own.
    pub own_margins: Option<bool>,
}

/// The narrowest a column gets when a percent-wide table shares what an
/// explicit column width leaves: Word's 0.15 in, a cell's two stock side
/// margins.
pub(crate) const MIN_SHARED_COLUMN_TWIPS: i32 = 216;

/// `total` divided by `weights`, summing to exactly `total`: each boundary
/// is rounded down on its own, so the rounding never piles up (three equal
/// shares of 9350 are 3116, 3117, 3117, as Word writes them). Weights below
/// zero count as zero; all zero shares evenly.
pub(crate) fn split_twips(total: i32, weights: &[i32]) -> Vec<i32> {
    let weigh = |w: i32| i64::from(w.max(0));
    let sum: i64 = weights.iter().copied().map(weigh).sum();
    let even = sum == 0;
    let whole = if even { weights.len() as i64 } else { sum };
    let mut seen = 0_i64;
    let mut before = 0_i64;
    weights
        .iter()
        .map(|&w| {
            seen += if even { 1 } else { weigh(w) };
            let edge = i64::from(total) * seen / whole;
            let part = edge - before;
            before = edge;
            part as i32
        })
        .collect()
}

/// `total` in `n` even columns ([`split_twips`]), each inside the measure
/// bound (issue #679).
pub(crate) fn even_columns(total: i32, n: usize) -> Vec<i32> {
    split_twips(total, &vec![1; n])
        .into_iter()
        .map(|w| w.clamp(1, MAX_POINT_FIELD_TWIPS))
        .collect()
}

/// The width in twips of grid columns `start .. start + span`.
pub(crate) fn grid_sum(grid: &[i32], start: usize, span: usize) -> i32 {
    grid.iter()
        .skip(start)
        .take(span)
        .fold(0_i32, |sum, &w| sum.saturating_add(w.max(0)))
        .min(MAX_POINT_FIELD_TWIPS)
}

/// The preferred width a cell over grid columns `start .. start + span`
/// states: their sum. A percentage or an explicit "auto" is the author's
/// own and stays.
pub(crate) fn states_grid_width(
    width: Option<CellWidth>,
    grid: &[i32],
    start: usize,
    span: usize,
) -> bool {
    matches!(width, None | Some(CellWidth::Dxa(_) | CellWidth::Nil))
        && grid_sum(grid, start, span) > 0
}

/// Issues #625 / #864 — bring the preferred width of cell `i` of `row` in
/// step with the grid columns it spans. Called for the cells a structure
/// command minted, widened or narrowed; a cell the command did not touch
/// keeps the bytes it was read with.
pub(crate) fn restate_cell_width(grid: &[i32], row: &mut TableRow, i: usize) {
    let Some((_, start, span)) = row_extents(row).nth(i) else {
        return;
    };
    let props = &mut row.cells[i].props;
    if states_grid_width(props.width, grid, start, span) {
        props.width = Some(CellWidth::Dxa(grid_sum(grid, start, span)));
    }
}

/// Whether `row` states a width on some cell: only then does a cell minted
/// into it need one (in a table that states none, the grid is the only
/// record and stays so).
pub(crate) fn row_states_widths(row: &TableRow) -> bool {
    row.cells
        .iter()
        .any(|c| matches!(c.props.width, Some(CellWidth::Dxa(_))))
}

/// Issue #986 — the widths `row` states for the columns it skips follow the
/// grid ([`TableRow::restate_gap_widths`]); `true` when one of them moved.
pub(crate) fn restate_gaps(grid: &[i32], row: &mut TableRow) -> bool {
    let was = (row.props.width_before, row.props.width_after);
    row.restate_gap_widths(grid);
    was != (row.props.width_before, row.props.width_after)
}

pub(crate) fn set<T: PartialEq>(slot: &mut T, value: T, changed: &mut bool) {
    if *slot != value {
        *slot = value;
        *changed = true;
    }
}

impl Table {
    /// Every cell that states points or nothing states its grid columns,
    /// and so do the columns a row skips.
    fn state_grid_widths(&mut self, changed: &mut bool) {
        let grid = &self.grid;
        for row in &mut self.rows {
            for i in 0..row.cells.len() {
                let was = row.cells[i].props.width;
                restate_cell_width(grid, row, i);
                *changed |= row.cells[i].props.width != was;
            }
            *changed |= restate_gaps(grid, row);
        }
    }

    /// Give the table a usable grid: one positive width per grid column. A
    /// table without one (a pasted table, a reader-synthesised one) shares
    /// `room` twips evenly.
    fn ensure_grid(&mut self, room: i32, changed: &mut bool) {
        let n = self.grid_width();
        if self.grid.len() != n || self.grid.iter().all(|&w| w <= 0) {
            set(&mut self.grid, even_columns(room, n), changed);
        }
    }

    /// The table's preferred width in twips, a percentage of `room`
    /// resolved; `None` when it states none.
    pub(crate) fn preferred_twips(&self, room: i32) -> Option<i32> {
        match self.props.width {
            Some(CellWidth::Dxa(w)) if w > 0 => Some(w),
            Some(CellWidth::Pct(p)) if p > 0 => Some(percent_of(room, p)),
            _ => None,
        }
    }

    /// `<w:tblW>` and the columns scaled to it.
    fn set_preferred_width(&mut self, width: CellWidth, room: i32, changed: &mut bool) {
        let stated = match width {
            CellWidth::Auto | CellWidth::Nil => None,
            stated => Some(stated),
        };
        /* No element and `auto` are the same preference. */
        if stated.is_none() {
            if matches!(
                self.props.width,
                Some(CellWidth::Dxa(_) | CellWidth::Pct(_))
            ) {
                set(&mut self.props.width, Some(CellWidth::Auto), changed);
            }
            return;
        }
        set(&mut self.props.width, stated, changed);
        let Some(target) = self.preferred_twips(room) else {
            return;
        };
        self.ensure_grid(room, changed);
        let grid: Vec<i32> = split_twips(target, &self.grid)
            .into_iter()
            .map(|w| w.clamp(1, MAX_POINT_FIELD_TWIPS))
            .collect();
        set(&mut self.grid, grid, changed);
        self.state_grid_widths(changed);
    }

    /// The preferred width of a run of grid columns. The other columns keep
    /// theirs: a table as wide as its columns grows or shrinks by the
    /// change, and one held to a share of the page hands the difference to
    /// the columns nobody named.
    fn set_column_widths(&mut self, edit: &ColumnPropsEdit, room: i32, changed: &mut bool) {
        let n = self.grid_width();
        let (from, to) = (
            edit.cols.0.min(edit.cols.1) as usize,
            edit.cols.0.max(edit.cols.1) as usize,
        );
        if from >= n {
            return;
        }
        let to = to.min(n - 1);
        self.ensure_grid(room, changed);
        let named = from..=to;
        let total = grid_sum(&self.grid, 0, n);
        let asked = match edit.width {
            CellWidth::Dxa(w) if w > 0 => Some(w.min(MAX_POINT_FIELD_TWIPS)),
            CellWidth::Pct(p) if p > 0 => Some(percent_of(total, p)),
            _ => None,
        };
        if let Some(w) = asked {
            let mut grid = self.grid.clone();
            grid[from..=to].fill(w);
            match self.props.width {
                Some(CellWidth::Pct(p)) if p > 0 => {
                    let left = i64::from(percent_of(room, p)) - i64::from(w) * named.count() as i64;
                    let others: Vec<usize> = (0..n).filter(|c| !(from..=to).contains(c)).collect();
                    let least = i64::from(MIN_SHARED_COLUMN_TWIPS) * others.len() as i64;
                    if !others.is_empty() && left >= least {
                        let weights: Vec<i32> = others.iter().map(|&c| self.grid[c]).collect();
                        for (&c, share) in others.iter().zip(split_twips(left as i32, &weights)) {
                            grid[c] = share.max(1);
                        }
                    } else {
                        /* The widths asked for do not fit the share: they
                        win, and the table is as wide as its columns. */
                        set(&mut self.props.width, Some(CellWidth::Auto), changed);
                    }
                }
                Some(CellWidth::Dxa(_)) => {
                    let sum = grid_sum(&grid, 0, n);
                    set(&mut self.props.width, Some(CellWidth::Dxa(sum)), changed);
                }
                _ => {}
            }
            set(&mut self.grid, grid, changed);
        }
        let grid = &self.grid;
        for row in &mut self.rows {
            let extents: Vec<(usize, usize, usize)> = row_extents(row).collect();
            *changed |= restate_gaps(grid, row);
            for (i, start, span) in extents {
                if start > to || start + span <= from {
                    let was = row.cells[i].props.width;
                    restate_cell_width(grid, row, i);
                    *changed |= row.cells[i].props.width != was;
                    continue;
                }
                let width = match edit.width {
                    CellWidth::Dxa(w) if w > 0 => CellWidth::Dxa(grid_sum(grid, start, span)),
                    CellWidth::Pct(p) if p > 0 && span == 1 => CellWidth::Pct(p),
                    /* No width in points or percent is right for a cell
                    that spans a column without one. */
                    _ => CellWidth::Auto,
                };
                let slot = &mut row.cells[i].props.width;
                if width == CellWidth::Auto && slot.is_none() {
                    /* The author's "auto" has to be written: a cell that
                    states nothing keeps its grid width. */
                    *slot = Some(CellWidth::Auto);
                    *changed = true;
                } else {
                    set(slot, Some(width), changed);
                }
            }
        }
    }

    /// The visible cells of `rect` — `(row, cell index)`, a merged cell once
    /// through the cell that holds its content, whichever of its rows the
    /// rectangle reaches.
    pub fn owners_in_rect(&self, rect: GridRect) -> Vec<(usize, usize)> {
        let rect = rect.normalized();
        let mut out = Vec::new();
        for r in rect.top as usize..self.rows.len().min(rect.bottom as usize + 1) {
            for (i, start, span) in row_extents(&self.rows[r]) {
                if start > rect.right as usize {
                    break;
                }
                if start + span <= rect.left as usize {
                    continue;
                }
                let continues = self.rows[r].cells[i].props.v_merge == VMergeRole::Continue
                    && r > 0
                    && self.in_vmerge_run_at(r - 1, start);
                if !continues {
                    out.push((r, i));
                } else if r == rect.top as usize {
                    /* The merge began above the rectangle. Below its first
                    row the run was already met. */
                    out.extend(
                        self.owner_at_grid(r as u32, start as u32)
                            .map(|(row, cell)| (row as usize, cell)),
                    );
                }
            }
        }
        out
    }

    /// What grid column `col` states about its width: the widest of its
    /// one-column cells, points before percentages.
    pub fn stated_column_width(&self, col: usize) -> CellWidth {
        let (mut points, mut percent) = (None, None);
        for row in &self.rows {
            let Some((i, _, _)) =
                row_extents(row).find(|&(_, start, span)| start == col && span == 1)
            else {
                continue;
            };
            match row.cells[i].props.width {
                Some(CellWidth::Dxa(w)) if w > 0 => points = points.max(Some(w)),
                Some(CellWidth::Pct(p)) if p > 0 => percent = percent.max(Some(p)),
                _ => {}
            }
        }
        points
            .map(CellWidth::Dxa)
            .or(percent.map(CellWidth::Pct))
            .unwrap_or(CellWidth::Auto)
    }

    /// Issue #864 — the properties the selection `rect` shares, for the
    /// Table Properties dialog, as the table shows them: `format` is what it
    /// resolves to.
    pub fn shared_props(&self, format: &TableFormat, rect: GridRect) -> SharedTableProps {
        fn agree<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
            let first = values.next()?;
            values.all(|v| v == first).then_some(first)
        }
        let rect = rect.normalized();
        let rows = || {
            let last = self.rows.len().min(rect.bottom as usize + 1);
            (rect.top as usize..last).map(|r| format.row(r))
        };
        let owners = self.owners_in_rect(rect);
        let cells = || owners.iter().filter_map(|&(r, i)| format.cell(r, i));
        let own = |&(r, i): &(usize, usize)| self.rows[r].cells[i].props.cell_margins;
        SharedTableProps {
            header: agree(rows().map(|p| p.header)),
            cant_split: agree(rows().map(|p| p.cant_split)),
            height: agree(rows().map(|p| p.height.unwrap_or(RowHeight::Auto))),
            column_width: agree(
                (rect.left as usize..self.grid_width().min(rect.right as usize + 1))
                    .map(|c| self.stated_column_width(c)),
            ),
            v_align: agree(cells().map(|c| c.v_align)),
            text_turn: agree(cells().map(|c| c.text.turn())),
            margins: CellMargins {
                top_twips: agree(cells().map(|c| c.margins.top_twips)),
                left_twips: agree(cells().map(|c| c.margins.left_twips)),
                bottom_twips: agree(cells().map(|c| c.margins.bottom_twips)),
                right_twips: agree(cells().map(|c| c.margins.right_twips)),
            },
            own_margins: agree(
                owners
                    .iter()
                    .map(|at| own(at).is_some_and(|m| m != CellMargins::default())),
            ),
        }
    }
}

impl RowProperties {
    /// Make the row, which shows `shown` and whose table style gives it
    /// `styled`, show what `edit` asks for. What the style gives it already
    /// is not stated twice. `true` when that changed anything.
    fn show(&mut self, edit: &RowPropsEdit, shown: RowFormat, styled: StyledRowProps) -> bool {
        let mut changed = false;
        let inherits = styled.resolved();
        if let Some(on) = edit.header.filter(|&on| on != shown.header) {
            (self.header, self.header_off) = (on, !on && inherits.header);
            changed = true;
        }
        if let Some(on) = edit.cant_split.filter(|&on| on != shown.cant_split) {
            (self.cant_split, self.cant_split_off) = (on, !on && inherits.cant_split);
            changed = true;
        }
        /* No element is automatic. */
        let height = edit
            .height
            .map(|h| Some(h).filter(|h| *h != RowHeight::Auto));
        if let Some(height) = height.filter(|&h| h != shown.height) {
            self.height = height.or(inherits.height.map(|_| RowHeight::Auto));
            changed = true;
        }
        changed
    }
}

/// `p` fiftieths of a percent of `twips` (`<w:tblW w:type="pct">`).
fn percent_of(twips: i32, p: u16) -> i32 {
    (i64::from(twips) * i64::from(p) / 5000).clamp(1, i64::from(MAX_POINT_FIELD_TWIPS)) as i32
}

impl DocumentTree {
    /// Issue #864 — apply `edit` to the table at `table_path` (any depth).
    /// `None` when the path addresses no table or nothing changed.
    pub fn try_edit_table_props(
        &self,
        table_path: &BlockPath,
        edit: &TablePropsEdit,
    ) -> Option<Self> {
        let room = self.table_room(table_path);
        self.try_mutate_table(table_path.clone(), |t| {
            let mut changed = false;
            /* Issue #726 — what the table shows, its style included. */
            let shown = self.table_format(t);
            if let Some(on) = edit.bidi_visual {
                changed |= self.set_bidi_visual_of(t, on);
            }
            /* Issue #1062 — a row that says otherwise goes with its table.
            Only those are touched: a row handed out to be changed is a copy,
            for the undo step and for the layout (#1405). */
            let place = edit.alignment.is_some() || edit.indent_twips.is_some();
            let margins = edit.cell_margins.is_some();
            for r in 0..t.rows.len() {
                if place && t.rows[r].props.says_place() {
                    changed |= t.rows[r].props.stand_with_table();
                }
                if margins && t.rows[r].props.says_margins() {
                    changed |= t.rows[r].props.take_table_margins();
                }
            }
            let props = &mut t.props;
            if let Some(align) = edit.alignment {
                /* No `<w:jc>` is start-aligned. */
                if align != shown.props.alignment.unwrap_or(Alignment::Start) {
                    set(&mut props.alignment, Some(align), &mut changed);
                }
            }
            if let Some(indent) = edit.indent_twips
                && indent != shown.props.indent_twips.unwrap_or(0)
            {
                props.indent_twips = indent;
                /* The table had one, or its style has: say 0. */
                props.indent_stated = indent == 0;
                changed = true;
            }
            if let Some(look) = edit.look {
                changed |= props.set_look(look);
            }
            if let Some(margins) = edit.cell_margins {
                let has = CellMargins::from(shown.props.cell_margins.resolved());
                let next = margins.without(has).over(props.cell_margins);
                set(&mut props.cell_margins, next, &mut changed);
            }
            if let Some(width) = edit.width {
                t.set_preferred_width(width, room, &mut changed);
            }
            if let Some(columns) = &edit.columns {
                t.set_column_widths(columns, room, &mut changed);
            }
            if let Some(rows) = &edit.rows {
                let (from, to) = (rows.rows.0.min(rows.rows.1), rows.rows.0.max(rows.rows.1));
                for r in from as usize..t.rows.len().min((to as usize).saturating_add(1)) {
                    let styled = row_style(t, r, &self.table_styles);
                    changed |= t.rows[r].props.show(rows, shown.row(r), styled);
                }
            }
            if let Some(cells) = &edit.cells {
                let owners = t.owners_in_rect(cells.rect);
                if let Some(fill) = cells.fill {
                    let color = fill.unwrap_or(NO_COLOR);
                    let edits = cell_look::fill_edits(self, t, &owners, color);
                    changed |= t.set_fills(edits);
                }
                if let Some(borders) = &cells.borders {
                    let edits = cell_look::line_edits(self, t, &owners, borders);
                    changed |= t.set_lines(edits);
                }
                for at in owners {
                    changed |= self.edit_cell_of(t, at, cells, &shown);
                }
            }
            changed
        })
    }

    /// What `edit` changes on cell `rows[r].cells[i]` of `t` beside its look,
    /// when it shows `shown`; `true` when that changed anything.
    fn edit_cell_of(
        &self,
        t: &mut Table,
        (r, i): (usize, usize),
        edit: &CellPropsEdit,
        shown: &TableFormat,
    ) -> bool {
        let mut changed = false;
        if let Some(v_align) = edit.v_align
            && shown.cell(r, i).is_none_or(|c| c.v_align != v_align)
        {
            let styled = cell_style_v_align(t, r, i, &self.table_styles);
            let props = &mut t.rows[r].cells[i].props;
            set(&mut props.v_align, v_align, &mut changed);
            props.v_align_top =
                v_align == VerticalAlign::Top && styled.is_some_and(|s| s != v_align);
            changed = true;
        }
        /* A cell whose text already runs so is left as it is; another says
        only what its style does not. */
        if let Some(direction) = edit.text_direction
            && shown
                .cell(r, i)
                .is_none_or(|c| c.text.turn() != direction.turn())
        {
            let styled = cell_style_text(t, r, i, &self.table_styles);
            t.rows[r].cells[i].props.text.direction =
                (styled.turn() != direction.turn()).then_some(direction);
            changed = true;
        }
        if let Some(margins) = edit.margins {
            let props = &mut t.rows[r].cells[i].props;
            let own = margins
                .map(|m| m.over(props.cell_margins.unwrap_or_default()))
                .filter(|m| *m != CellMargins::default());
            set(&mut props.cell_margins, own, &mut changed);
        }
        changed
    }

    /// `<w:bidiVisual>` of `t`: `true` when that changed how the table
    /// reads. Issue #786 — turning it off a table whose STYLE turns it on
    /// is an explicit OFF.
    pub(crate) fn set_bidi_visual_of(&self, t: &mut Table, on: bool) -> bool {
        if self.table_is_bidi_visual(t) == on {
            return false;
        }
        let inherited = crate::table_style::fold_table_style(
            &self.table_styles,
            t.props.table_style_id.as_deref(),
        )
        .and_then(|s| s.bidi_visual)
        .unwrap_or(false);
        t.props.bidi_visual = on;
        t.props.bidi_visual_off = !on && inherited;
        true
    }
}

/// Issue #864 / #46 — Word's AutoFit behaviours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoFit {
    /// Each column as wide as its text.
    Contents,
    /// The table as wide as the text area it stands in.
    Window,
    /// The columns keep the widths they have, whatever is typed.
    Fixed,
}

impl Table {
    /// Take `measured` — the widths the columns are laid out with, in twips
    /// — for the grid; a list that does not fit the grid is ignored (the
    /// grid is then the best there is).
    pub(crate) fn adopt_measured(&mut self, measured: &[i32], room: i32, changed: &mut bool) {
        self.ensure_grid(room, changed);
        if measured.len() == self.grid.len() && measured.iter().all(|&w| w > 0) {
            self.grid = measured
                .iter()
                .map(|&w| w.min(MAX_POINT_FIELD_TWIPS))
                .collect();
        }
    }
}

impl DocumentTree {
    /// Issue #864 — "Distribute Columns": grid columns `from ..= to` share
    /// the width they have together evenly. `measured`: the laid-out widths
    /// of every column in twips. `None` when they are even already.
    pub fn try_distribute_columns(
        &self,
        table_path: &BlockPath,
        (from, to): (u32, u32),
        measured: &[i32],
    ) -> Option<Self> {
        let room = self.table_room(table_path);
        self.try_mutate_table(table_path.clone(), |t| {
            let was = (t.grid.clone(), t.rows.clone());
            let n = t.grid_width();
            let (from, to) = (from.min(to) as usize, from.max(to) as usize);
            if from >= n {
                return false;
            }
            let to = to.min(n - 1);
            t.adopt_measured(measured, room, &mut false);
            let total = grid_sum(&t.grid, from, to + 1 - from);
            let even = even_columns(total, to + 1 - from);
            t.grid[from..=to].copy_from_slice(&even);
            let grid = &t.grid;
            for row in &mut t.rows {
                restate_gaps(grid, row);
                let extents: Vec<(usize, usize, usize)> = row_extents(row).collect();
                for (i, start, span) in extents {
                    if start <= to && start + span > from {
                        /* A percentage or "auto" on a column made even is
                        what it was made even against. */
                        row.cells[i].props.width =
                            Some(CellWidth::Dxa(grid_sum(grid, start, span)));
                    } else {
                        restate_cell_width(grid, row, i);
                    }
                }
            }
            /* The two records are compared, not each write: rounding a
            measured width is no change of its own. */
            t.grid != was.0
                || t.rows.iter().zip(&was.1).any(|(a, b)| {
                    a.props != b.props
                        || a.cells
                            .iter()
                            .zip(&b.cells)
                            .any(|(a, b)| a.props != b.props)
                })
        })
    }

    /// Issue #864 — "Distribute Rows": rows `from ..= to` get one height,
    /// the average of `measured` (one height in twips for every row of the
    /// table; the caller sees to it that the fullest row fits).
    pub fn try_distribute_rows(
        &self,
        table_path: &BlockPath,
        (from, to): (u32, u32),
        measured: &[i32],
    ) -> Option<Self> {
        let format = self.table_format(self.table_at_path(table_path)?);
        self.try_mutate_table(table_path.clone(), |t| {
            let (from, to) = (from.min(to) as usize, from.max(to) as usize);
            let Some(heights) = measured
                .get(from..=to.min(t.rows.len().saturating_sub(1)))
                .filter(|h| !h.is_empty() && measured.len() == t.rows.len())
            else {
                return false;
            };
            let sum: i64 = heights.iter().map(|&h| i64::from(h.max(0))).sum();
            let even = i32::try_from(sum / heights.len() as i64)
                .unwrap_or(MAX_POINT_FIELD_TWIPS)
                .clamp(1, MAX_POINT_FIELD_TWIPS);
            let mut changed = false;
            for r in from..t.rows.len().min(to.saturating_add(1)) {
                /* A row held to an exact height stays held to one. */
                let height = match format.row(r).height {
                    Some(RowHeight::Exact { .. }) => RowHeight::Exact { twips: even },
                    _ => RowHeight::AtLeast { twips: even },
                };
                set(&mut t.rows[r].props.height, Some(height), &mut changed);
            }
            changed
        })
    }

    /// Issues #864 / #46 — Word's AutoFit behaviours, as Word spells them:
    /// Contents clears every preferred width, Window makes the table 100 %
    /// of the text area, Fixed freezes the columns (`<w:tblLayout>`).
    /// `measured`: the laid-out column widths in twips — for Contents those
    /// the table has AFTER the change, since they are what its grid says.
    pub fn try_autofit_table(
        &self,
        table_path: &BlockPath,
        mode: AutoFit,
        measured: &[i32],
    ) -> Option<Self> {
        let room = self.table_room(table_path);
        self.try_mutate_table(table_path.clone(), |t| {
            let mut changed = false;
            match mode {
                AutoFit::Contents => {
                    changed |= self.set_layout_of(t, TableLayout::Autofit);
                    set(&mut t.props.width, Some(CellWidth::Auto), &mut changed);
                    for cell in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                        set(&mut cell.props.width, Some(CellWidth::Auto), &mut changed);
                    }
                    let was = t.grid.clone();
                    t.adopt_measured(measured, room, &mut changed);
                    changed |= t.grid != was;
                    let grid = &t.grid;
                    for row in &mut t.rows {
                        changed |= restate_gaps(grid, row);
                    }
                }
                AutoFit::Window => {
                    changed |= self.set_layout_of(t, TableLayout::Autofit);
                    if t.props.width != Some(CellWidth::Pct(5000)) {
                        t.adopt_measured(measured, room, &mut changed);
                        t.set_preferred_width(CellWidth::Pct(5000), room, &mut changed);
                    }
                    /* Columns that were to follow their text share the
                    width again. */
                    let grid = &t.grid;
                    for row in &mut t.rows {
                        changed |= restate_gaps(grid, row);
                        let extents: Vec<(usize, usize, usize)> = row_extents(row).collect();
                        for (i, start, span) in extents {
                            let slot = &mut row.cells[i].props.width;
                            if matches!(slot, None | Some(CellWidth::Auto | CellWidth::Nil)) {
                                let w = CellWidth::Dxa(grid_sum(grid, start, span));
                                set(slot, Some(w), &mut changed);
                            }
                        }
                    }
                }
                AutoFit::Fixed => {
                    if self.set_layout_of(t, TableLayout::Fixed) {
                        t.adopt_measured(measured, room, &mut changed);
                        let grid = &t.grid;
                        for row in &mut t.rows {
                            restate_gaps(grid, row);
                            let extents: Vec<(usize, usize, usize)> = row_extents(row).collect();
                            for (i, start, span) in extents {
                                row.cells[i].props.width =
                                    Some(CellWidth::Dxa(grid_sum(grid, start, span)));
                            }
                        }
                        changed = true;
                    }
                }
            }
            changed
        })
    }

    /// `<w:tblLayout>` of `t`: `true` when that changed how the table is
    /// laid out. Issue #726 — an autofit one is only spelled over a style
    /// that says otherwise.
    fn set_layout_of(&self, t: &mut Table, layout: TableLayout) -> bool {
        if t.props.layout_in(&self.table_styles) == layout {
            return false;
        }
        t.props.layout = layout;
        t.props.autofit_stated = false;
        t.props.autofit_stated = t.props.layout_in(&self.table_styles) != layout;
        true
    }

    /// How wide, in twips, the grid of the table at `table_path` is where the
    /// table fills the place it stands in.
    pub(crate) fn table_room(&self, table_path: &BlockPath) -> i32 {
        let nested = table_path.steps.len() > 1;
        let band = self
            .text_area_at(table_path)
            .width_twips()
            .unwrap_or(crate::DEFAULT_A4_CONTENT_TWIPS);
        self.table_at_path(table_path)
            .map_or(band, |t| self.filling_grid(t, band, nested))
    }
}
