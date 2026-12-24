//! Where a table that does not fit its page is cut.
//!
//! [`Paginator::push_table_split`] fits whole rows. This module answers what
//! is left: how much of the first row that has no room stays here (issue
//! #155), the same for rows that vertical merges tie together (issue #168),
//! and which rows in front of the break move on because they ask to stay with
//! the next one (issue #156).

use std::ops::Range;

use super::*;
use crate::table_merge::begins_above;

/// What a table asks of the rest of its page.
pub(super) struct TableFit<'t> {
    pub(super) table: &'t TableBox,
    /// The heading rows it begins with.
    pub(super) headers: usize,
    /// Its [`row_units`], and what each asks for, down to the first one that
    /// has no room.
    pub(super) units: &'t [(usize, usize)],
    pub(super) items: &'t [FlowItem],
    pub(super) budget: f32,
    /// Nothing stands on the page yet.
    pub(super) fresh: bool,
}

/// A cut inside one unit.
pub(super) enum UnitCut {
    /// Row `.0` goes on inside its cells.
    Row(usize, RowSplit),
    /// So high a part of these rows stays ([`part_rows`]).
    Group(Range<usize>, f32),
}

impl TableFit<'_> {
    /// Whether the last row of unit `k` asks to stay with the one behind it.
    fn keeps(&self, k: usize) -> bool {
        self.table.rows[self.units[k].1 - 1].keep_next
    }

    fn height_of(&self, rows: Range<usize>) -> f32 {
        let rows = self.table.rows[rows].iter();
        rows.fold(0.0, |h, r| h + r.size.height)
    }
}

/// The heading rows that `rows`, a table or what is left of one, begin with:
/// copies of them, or its own first rows. A row further down that is marked as
/// one (two tables that became one) is none, also where a page begins with it.
pub(super) fn heading_rows(rows: &[TableRowBox]) -> usize {
    let copies = rows.iter().take_while(|r| r.repeated).count();
    if copies > 0 || rows.first().is_some_and(|r| r.source_row > 0) {
        return copies;
    }
    rows.iter().take_while(|r| r.header).count()
}

/// How many of the rows `group` can lie above a cut in the next `avail`, with
/// the one behind them: a merge can tie a whole long table together.
pub(super) fn rows_near(group: &[TableRowBox], avail: f32) -> usize {
    let mut deep = 0.0_f32;
    let reach = group.iter().take_while(|r| {
        let begins_above = deep <= avail;
        deep += r.size.height;
        begins_above
    });
    (reach.count() + 1).min(group.len())
}

/// The parts of `table` on both sides of a page break in front of row `cut`;
/// nothing goes on when that is its end. The table's own lines close the upper
/// one. The lower one stands under `repeat`, copies of the heading rows, or is
/// opened by those lines. `in_group`: the caller has parted the cells merged
/// over the cut ([`part_merged_cells`]), whose heights follow from their part.
///
/// Issue #666 — the rows move into the parts, none is copied.
pub(super) fn page_parts(
    table: TableBox,
    cut: usize,
    repeat: Vec<TableRowBox>,
    in_group: bool,
    scale: f32,
) -> (TableBox, Option<TableBox>) {
    let TableBox {
        size,
        columns,
        rows: mut above,
        outer_borders,
        placement_dx,
        origin,
    } = table;
    let rest = above.split_off(cut.min(above.len()));
    let part = |mut rows: Vec<TableRowBox>, origin: Point| TableBox {
        origin,
        size: Size {
            width: size.width,
            height: restack_rows(&mut rows),
        },
        columns: columns.clone(),
        rows,
        outer_borders: outer_borders.clone(),
        placement_dx,
    };
    if in_group {
        recompute_vmerge_spans(&mut above);
    }
    close_last_row(&mut above, &outer_borders);
    let above = part(above, origin);
    if rest.is_empty() {
        return (above, None);
    }
    let copies = repeat.len();
    let mut below = repeat;
    for row in &mut below {
        row.repeated = true;
    }
    below.extend(rest);
    let (headings, body) = below.split_at_mut(copies);
    if let Some(first) = body.first_mut() {
        match headings.last() {
            Some(heading) => first.stand_under(heading, scale),
            None => first.open(&outer_borders),
        }
    }
    if in_group {
        recompute_vmerge_spans(&mut below);
    }
    (above, Some(part(below, Point::default())))
}

impl Paginator<'_> {
    /// Issue #156 — the unit in front of which the table breaks when unit `k`
    /// is the first that does not land whole and rows there ask to stay with
    /// the next one ("Keep with next" on a row's first paragraph). `None`: no
    /// row asks, or they break like all others because no page has room for
    /// them together (the release rule of issue #87).
    pub(super) fn kept_from(&self, fit: &TableFit<'_>, k: usize) -> Option<usize> {
        let first = fit.units.iter().position(|&(s, _)| s >= fit.headers)?;
        if k < first || self.watchdog.stage() >= DegradeStage::DropOptional {
            return None;
        }
        let above = (first..k).rev().take_while(|&i| fit.keeps(i));
        let start = above.last().unwrap_or(k);
        let below = (k..fit.units.len()).take_while(|&i| fit.keeps(i));
        let end = k + below.count();
        if start == end || (fit.fresh && start == first) {
            return None;
        }
        self.holds(fit, fit.units[start].0..fit.units[end - 1].1)
            .then_some(start)
    }

    /// Whether a page has room for the heading rows of a table, `rows`, and
    /// something behind them.
    fn holds(&self, fit: &TableFit<'_>, rows: Range<usize>) -> bool {
        fit.height_of(0..fit.headers) + fit.height_of(rows) < self.geometry.content_height()
    }

    /// The part of unit `k`, the first that does not land whole, which stays
    /// here, with the note plan to commit. `None`: the unit moves on whole.
    pub(super) fn cut_unit(
        &self,
        fit: &TableFit<'_>,
        plan: &FitPlan,
        k: usize,
    ) -> Option<(UnitCut, FitPlan)> {
        let (s, e) = fit.units[k];
        if e == s + 1 {
            let (split, plan) = self.negotiate_row_split(fit, plan, k)?;
            Some((UnitCut::Row(s, split), plan))
        } else {
            let (high, plan) = self.negotiate_group_split(fit, plan, k)?;
            Some((UnitCut::Group(s..e, high), plan))
        }
    }

    /// Cut `table` there: what stands above the cut is placed, the rest comes
    /// back for the next page, with `repeat` on top.
    pub(super) fn place_cut(
        &mut self,
        mut table: TableBox,
        repeat: Vec<TableRowBox>,
        (cut, plan): (UnitCut, FitPlan),
        after: f32,
    ) -> Option<Repush> {
        self.commit_plan(plan);
        match cut {
            UnitCut::Row(s, split) => {
                let parts = Some((split.head, split.tail));
                self.emit_table_fragments(table, s + 1, parts, repeat, false, after)
            }
            UnitCut::Group(rows, high) => {
                let whole = rows.start;
                let cut = part_rows(&mut table.rows, rows, high, self.gap_rule, true);
                self.emit_table_fragments(table, cut.unwrap_or(whole), None, repeat, true, after)
            }
        }
    }

    /// What stands above a part of unit `k`, and how much room is left for it.
    fn room_for_part(&self, fit: &TableFit<'_>, plan: &FitPlan, k: usize) -> Option<(f32, f32)> {
        /* A note split above closed the band: nothing more lands here. */
        if plan.count == k && plan.cuts_a_note() {
            return None;
        }
        let used = k.checked_sub(1).map_or(0.0, |i| {
            fit.items[i].bottom - fit.table.rows[fit.units[i].1 - 1].closing_room()
        });
        /* Start from the room the notes already reserved above leave. */
        let reserved = if plan.count == k {
            self.reserved_by(plan)
        } else {
            0.0
        };
        let avail = fit.budget - used - reserved;
        (avail > 0.0).then_some((used, avail))
    }

    /// The plan for the units above unit `k` and `part` of it. The waiver of a
    /// fresh page may cover a unit above the part, never the part.
    fn plan_with_part(&self, fit: &TableFit<'_>, k: usize, part: FlowItem) -> FitPlan {
        let mut items = fit.items[..k].to_vec();
        items.push(part);
        self.fit_items(&items, fit.budget, fit.fresh && k > 0)
    }

    /// Issue #155 — Word's default "allow row to break across pages": the
    /// first unit that does not land whole (`units[k]`) is, when it is a
    /// single splittable body row (not `<w:cantSplit>`, no heading row), cut at
    /// a line boundary so its first lines stay on this page. Returns its two
    /// parts (every row before it stays whole) and the note plan to commit —
    /// or `None` for "move the row whole" (the caller's pre-#155 paths).
    ///
    /// The part left here is negotiated against the footnote band before
    /// the cut is chosen (#160): [`cut_with_notes`] takes the deepest cut
    /// whose notes, with those of every unit above it, stand here whole. The
    /// lines below a note give way to it, as those of a paragraph do.
    ///
    /// The cut is only taken when every cell with content keeps at least
    /// one line here ([`SplitRule::EveryCell`]) and something really
    /// continues (a row that overruns only by its `<w:trHeight>` floor
    /// moves whole). The fresh-page waiver is never used for the part
    /// itself: a part that cannot fit with its notes falls back to the
    /// existing paths ([`Self::push_table_split_fresh`] owns the waiver).
    ///
    /// Termination: a binary search over the line ends of the row; finding
    /// nothing is the nominal "move the row whole" outcome, not a
    /// degradation — the paths it falls back to report their own.
    fn negotiate_row_split(
        &self,
        fit: &TableFit<'_>,
        plan: &FitPlan,
        k: usize,
    ) -> Option<(RowSplit, FitPlan)> {
        let (s, _) = fit.units[k];
        let row = &fit.table.rows[s];
        if s < fit.headers || row.cant_split {
            return None;
        }
        let (used, avail) = self.room_for_part(fit, plan, k)?;
        let part = |avail: f32| {
            let split = split_row_in_cells(row, avail, SplitRule::EveryCell, self.gap_rule);
            let Some(split) = split.filter(|s| s.head.size.height > 0.0) else {
                return CutNotes::TooHigh;
            };
            let item = FlowItem {
                bottom: used + split.head.size.height,
                spare: 0.0,
                anchors: anchors_in_row(&split.head),
            };
            self.plan_with_part(fit, k, item).of_cut(k + 1, split)
        };
        let goes_on = |cut: &(RowSplit, FitPlan)| cut.0.tail.is_some();
        match part(avail) {
            CutNotes::TooHigh => None,
            CutNotes::Whole(cut) => goes_on(&cut).then_some(cut),
            /* The notes ask for a shorter part. */
            CutNotes::LastGoesOn(_) | CutNotes::TooDeep => cut_with_notes(
                &cut_depths(std::slice::from_ref(row), avail),
                |depth| match part(depth) {
                    CutNotes::Whole(cut) | CutNotes::LastGoesOn(cut) if !goes_on(&cut) => {
                        CutNotes::TooDeep
                    }
                    cut => cut,
                },
                |next, whole| next.1.notes.len() > whole.1.notes.len(),
            ),
        }
    }

    /// Issue #168 — [`Self::negotiate_row_split`] for the rows `units[k]`,
    /// which vertical merges tie together: Word breaks between them, and
    /// inside one, as anywhere else in a table, and a merged cell goes on
    /// below the break. How high the part is that stays, for [`part_rows`].
    ///
    /// It is as high as it can be while everything in it keeps a line above
    /// the break ([`begins_above`]), no row that asks to stay with the next
    /// one ends it (issue #156; unless no page holds the rows together), and
    /// its notes have their room.
    ///
    /// Termination: one look at each line end the page can reach.
    fn negotiate_group_split(
        &self,
        fit: &TableFit<'_>,
        plan: &FitPlan,
        k: usize,
    ) -> Option<(f32, FitPlan)> {
        let (s, e) = fit.units[k];
        let group = &fit.table.rows[s..e];
        if s < fit.headers {
            return None;
        }
        let (used, avail) = self.room_for_part(fit, plan, k)?;
        let rows = &group[..rows_near(group, avail)];
        let together = self.holds(fit, s..e);
        let part = |high: f32| {
            let mut rows = rows.to_vec();
            let all = 0..rows.len();
            let cut = part_rows(&mut rows, all, high, self.gap_rule, true)
                .filter(|&cut| begins_above(&rows, cut) && !(together && rows[cut - 1].keep_next));
            let Some(cut) = cut else {
                return CutNotes::TooHigh;
            };
            let mut item = FlowItem {
                bottom: used + rows[cut - 1].closing_room(),
                spare: 0.0,
                anchors: Vec::new(),
            };
            for row in &rows[..cut] {
                item.bottom += row.size.height;
                item.anchors.extend(anchors_in_row(row));
            }
            self.plan_with_part(fit, k, item).of_cut(k + 1, high)
        };
        let depths = cut_depths(rows, avail);
        if rows.iter().all(|r| anchors_in_row(r).is_empty()) {
            return depths.iter().rev().find_map(|&high| match part(high) {
                CutNotes::Whole(cut) => Some(cut),
                _ => None,
            });
        }
        let more = |next: &(f32, FitPlan), whole: &(f32, FitPlan)| {
            next.1.notes.len() > whole.1.notes.len()
        };
        cut_with_notes(&depths, part, more)
    }
}
