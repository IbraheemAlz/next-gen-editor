//! Where Up and Down lead (epic #555, issue #1072).
//!
//! They follow the text of a story: the next line is the nearest one on the way
//! in the caret's own column; at its end the first (last) line of the column
//! the text goes on in, so all columns of a page come before any other page
//! ([`LineColumn::order`](line_columns::LineColumn)). Which place in that line
//! says [`Standing`](line_columns::Standing): a table that goes on in the next
//! column, or on a page with mirrored margins, is left in the column of cells it
//! was entered in.
//!
//! Word for the web goes the same way (measured on 25 December 2026; Google
//! Docs goes by the page alone, past the columns beside), Word with its option
//! "Use reading order for arrow key navigation"
//! (<https://techcommunity.microsoft.com/t5/microsoft-365-insider-blog/more-logical-navigation-through-word-documents-for-screen/ba-p/4471937>).
//!
//! The copies of a table's heading rows are no lines here
//! ([`layout::TableBox::own_rows`]), and no key goes to a line that is cut away
//! (`cut_lines`).

use super::*;
use core::cmp::Ordering;
use line_columns::{Standing, TablesBeside};

/// The steps down to a table.
type TableKey = Vec<(u32, u32, u32)>;

/// One of the cells a line stands in, and how far that cell is from the
/// column the step goes along.
struct Stand {
    table: TableKey,
    row: u32,
    cell: HitRect,
    off: f32,
}

/// How far `x` is from the span between two others.
fn beside(x: f32, from: f32, to: f32) -> f32 {
    (from - x).max(x - to).max(0.0)
}

/// The cells `line` stands in, outermost first.
fn stands_of(line: &LineGeom, x: f32) -> Vec<Stand> {
    let mut steps = TableKey::new();
    let mut cells = line.cells.iter();
    let mut out = Vec::with_capacity(line.cells.len());
    for step in &line.path.steps {
        steps.push(match *step {
            BridgePathStep::Block { idx } => (0, idx, 0),
            BridgePathStep::Cell { row, col } => {
                if let Some(cell) = cells.next() {
                    out.push(Stand {
                        table: steps.clone(),
                        row,
                        cell: *cell,
                        off: beside(x, cell.x0, cell.x1),
                    });
                }
                (1, row, col)
            }
        });
    }
    out
}

/// A row of the document: the table's path and the row in it.
type RowOf<'a> = (&'a [(u32, u32, u32)], u32);

/// Epic #555 (cursor memo §4) — which lines a vertical step can land on. The
/// step re-runs the click hit-test at the sticky column (`x` of a line, see
/// [`next_line`]), and inside a table that resolves the cell under it
/// (the nearest one when it is over none), never a neighbour that merely has a
/// line at that height (a taller cell of the same row). So a line inside a
/// table cell is reachable only when its cell is, among those beside it, the
/// nearest — at every nesting level; lines outside tables always are, and none
/// that is cut away.
///
/// Beside a cell are the cells of its row, on whichever page a cut row has
/// them (a cell can end before the cut), and the merged cells that reach over
/// its row, with text there or without ([`LineGeom::blanks`]): below one of
/// those is the row behind the merge.
pub(super) fn reachable_at_x(geom: &[LineGeom], x: impl Fn(&LineGeom) -> f32) -> Vec<bool> {
    if geom.iter().all(|l| l.cells.is_empty()) {
        return vec![true; geom.len()];
    }
    let stands: Vec<Vec<Stand>> = geom.iter().map(|l| stands_of(l, x(l))).collect();
    let mut rows = Vec::new();
    for (line, cells) in geom.iter().zip(&stands) {
        for s in cells {
            rows.push((line.column.order, s.table.as_slice(), s.cell.y0, s.row));
        }
    }
    engine::sort::by(&mut rows, |a, b| {
        (a.0, a.1)
            .cmp(&(b.0, b.1))
            .then(a.2.total_cmp(&b.2))
            .then(a.3.cmp(&b.3))
    });
    rows.dedup();
    let mut nearest: HashMap<RowOf<'_>, f32> = HashMap::new();
    let mut offer = |table, row, off: f32| {
        let least = nearest.entry((table, row)).or_insert(f32::INFINITY);
        *least = least.min(off);
    };
    for (line, cells) in geom.iter().zip(&stands) {
        for blank in &line.blanks {
            if let Some(s) = cells.get(blank.level) {
                offer(&s.table, s.row, beside(x(line), blank.x0, blank.x1));
            }
        }
        for s in cells {
            let table = s.table.as_slice();
            offer(table, s.row, s.off);
            let here = (line.column.order, table);
            let from = rows.partition_point(|r| {
                (r.0, r.1)
                    .cmp(&here)
                    .then(r.2.total_cmp(&(s.cell.y0 - 0.5)))
                    .is_lt()
            });
            for r in &rows[from..] {
                if (r.0, r.1) != here || r.2 >= s.cell.y1 - 0.5 {
                    break;
                }
                offer(table, r.3, s.off);
            }
        }
    }
    let is_nearest = |s: &Stand| {
        let least = nearest.get(&(s.table.as_slice(), s.row));
        least.is_none_or(|least| s.off <= least + 0.5)
    };
    geom.iter()
        .zip(&stands)
        .map(|(line, cells)| line.cut_by.is_none() && cells.iter().all(is_nearest))
        .collect()
}

/// How `line` lies to `of` on the way through the text: `Greater` is further
/// on. Lines less than half a pixel apart stand side by side.
fn on_the_way(line: &LineGeom, of: &LineGeom, going_up: bool) -> Ordering {
    let depth = line.top() - of.top();
    let by_depth = if depth.abs() <= 0.5 {
        Ordering::Equal
    } else {
        depth.total_cmp(&0.0)
    };
    let way = line.column.order.cmp(&of.column.order).then(by_depth);
    if going_up { way.reverse() } else { way }
}

/// Epic #555 (cursor memo §4) — the line an Up (`going_up`) / Down press lands
/// on from `cur`, where the caret stands at `from`: the next one on the way
/// (NOT by `geom` order — a table interleaves its cells in document order, so
/// cell(0,1) follows cell(0,0) although it sits beside it) among the ones the
/// step can reach ([`reachable_at_x`]) at the caret's place in the line's
/// column ([`Standing::x_in`]); of lines side by side (a band cut by a float)
/// the nearest to that place. Falls back to the unrestricted scan when the
/// caret's own line is not reachable (the reachability model does not describe
/// this layout).
pub(super) fn next_line<'a>(
    geom: &'a [LineGeom],
    cur: &LineGeom,
    from: &Standing,
    going_up: bool,
) -> Option<&'a LineGeom> {
    let x = |l: &LineGeom| from.x_in(&l.column);
    let reachable = reachable_at_x(geom, x);
    let is_cur = |l: &LineGeom| std::ptr::eq(l, cur);
    let cur_reachable = geom.iter().zip(&reachable).any(|(l, r)| *r && is_cur(l));
    let is_ahead =
        |l: &LineGeom| l.cut_by.is_none() && on_the_way(l, cur, going_up) == Ordering::Greater;
    /* Issue #185 — a table beside the text is walked through to its end; the
    lines beside it are no way out of it before. */
    let own = |l: &LineGeom| {
        cur.column.beside.is_some()
            && (l.column.page(), l.column.beside) == (cur.column.page(), cur.column.beside)
    };
    let stays = (geom.iter().zip(&reachable))
        .any(|(l, ok)| (!cur_reachable || *ok) && own(l) && is_ahead(l));
    let tables = TablesBeside::of(geom);
    let nearest = |all: bool| {
        let mut best: Option<&LineGeom> = None;
        for (line, ok) in geom.iter().zip(&reachable) {
            if (cur_reachable && !ok) || !is_ahead(line) {
                continue;
            }
            if (stays && !own(line)) || !line.column.opens_at(x(line), &cur.column) {
                continue;
            }
            if !all && tables.part_from(line, x(line)) {
                continue;
            }
            let nearer = best.is_none_or(|b| match on_the_way(line, b, going_up) {
                Ordering::Less => true,
                Ordering::Equal => x_distance_to_line(line, x(line)) < x_distance_to_line(b, x(b)),
                Ordering::Greater => false,
            });
            if nearer {
                best = Some(line);
            }
        }
        best
    };
    nearest(false).or_else(|| nearest(true))
}

/// [`next_line`], and the way out of a table when nothing is found from
/// inside one of its cells ([`table_exit_line`]). Issue #1061 — from a line of
/// turned text the step, and the place, are of its own space
/// ([`turned_lines::line_beside`]).
pub(super) fn vertical_target<'a>(
    geom: &'a [LineGeom],
    cur: &LineGeom,
    from: &Standing,
    going_up: bool,
) -> Option<&'a LineGeom> {
    if cur.turn.is_some() {
        return turned_lines::line_beside(geom, cur, from.x_in(&cur.column), going_up);
    }
    next_line(geom, cur, from, going_up).or_else(|| table_exit_line(geom, cur, going_up))
}

/// Boundary escape — when the vertical scan finds nothing AND the caret
/// sits inside a table cell, hop out to the body paragraph adjacent to
/// the table. Without this, a table with no line on the way behind it (one
/// that floats lower than the text around it) would hold the caret for ever.
fn table_exit_line<'a>(
    geom: &'a [LineGeom],
    cur_line: &LineGeom,
    going_up: bool,
) -> Option<&'a LineGeom> {
    let block_idx = |l: &LineGeom| match l.path.steps.first() {
        Some(BridgePathStep::Block { idx }) => Some(*idx),
        _ => None,
    };
    let in_cell = |l: &LineGeom| matches!(l.path.steps.get(1), Some(BridgePathStep::Cell { .. }));
    let t_idx = block_idx(cur_line)?;
    /* Issue #185 — behind a table beside the text comes the text above it:
    the caret would go round and round. */
    if !in_cell(cur_line) || cur_line.column.beside.is_some() {
        return None;
    }
    geom.iter()
        .filter(|l| {
            /* Body lines (no Cell step) whose top-level block index sits
            on the correct side of the current table. */
            !in_cell(l)
                && match block_idx(l) {
                    Some(i) if going_up => i < t_idx,
                    Some(i) => i > t_idx,
                    None => false,
                }
        })
        /* Going up → the last line above the table; going down → the
        first line below it. */
        .min_by(|a, b| on_the_way(a, b, going_up))
}
