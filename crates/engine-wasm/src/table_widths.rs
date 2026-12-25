//! Issues #864 / #625 — the widths an author STATED, as Word's autofit
//! reads them: `<w:tblW>` on the table, `<w:tcW>` on the cells.
//!
//! An autofit table that states nothing keeps the older solve
//! (`autofit_distribute_uncached`: the grid as a floor, stretched to the
//! band). A table that states a width anywhere is laid out from what it
//! states:
//!
//! - A column is as wide as its cells ask (the widest of them), never
//!   narrower than its longest word. A cell that says `auto` leaves its
//!   column to its content; a column nobody says anything about keeps its
//!   `<w:tblGrid>` width.
//! - The table is as wide as `<w:tblW>` asks (a percentage is of the band),
//!   else as wide as its columns together when each of them asks for a
//!   width. Then the columns share a surplus or a shortage: first the ones
//!   that asked for nothing, then all in proportion; last the ones whose
//!   text may not wrap (issue #1061, [`crate::cell_flow`]).
//! - With no width for the table and a column of its own free, the table is
//!   as wide as its content and is not stretched to the margins.
//!
//! The longest word is read off the paragraph laid out with its own
//! formatting ([`content_widths`]): a small font must not hold a column
//! above the width Word gave it. It is laid out on a line wider than any
//! page, so what takes the room a line has left (a display formula, a
//! horizontal line, a positional tab) must not count
//! ([`asked_line_width`]).

use engine::AskedWidth;

use super::*;

/// Wider than any page (22 in): nothing wraps.
pub(crate) const UNWRAPPED_TWIPS: i32 = 8 * 1584 * 20;

/// The column widths of an autofit `table` that states any
/// (module docs), once per (table, width, role) per top-level layout.
/// `None`: it states none.
pub(crate) fn stated_columns(
    tl: &mut TableLayout<'_, '_>,
    table: &engine::Table,
    available_width_px: f32,
    grid: &[f32],
    depth: u32,
    role: GridRole,
) -> Option<Vec<f32>> {
    let states = |w: Option<engine::CellWidth>| w.is_some_and(|w| w != engine::CellWidth::Nil);
    let any = matches!(
        table.props.width,
        Some(engine::CellWidth::Dxa(1..) | engine::CellWidth::Pct(1..))
    ) || table
        .rows
        .iter()
        .flat_map(|r| &r.cells)
        .any(|c| states(c.props.width));
    if !any {
        return None;
    }
    let key = (node_addr(table), available_width_px.to_bits(), role);
    if let Some(hit) = tl.stated.get(&key)
        && hit.len() == table.laid_out_columns()
    {
        return Some(hit.clone());
    }
    let widths = solve(tl, table, available_width_px, grid, depth, role);
    tl.stated.insert(key, widths.clone());
    Some(widths)
}

fn solve(
    tl: &mut TableLayout<'_, '_>,
    table: &engine::Table,
    band: f32,
    grid: &[f32],
    depth: u32,
    role: GridRole,
) -> Vec<f32> {
    let scale = tl.scale;
    let n = table.laid_out_columns();
    let hint = |i: usize| grid.get(i).copied().unwrap_or(0.0).max(0.0);
    let target = match table.props.width {
        Some(engine::CellWidth::Dxa(w)) if w > 0 => Some(twips_to_layout_px(w, scale)),
        Some(engine::CellWidth::Pct(p)) if p > 0 => Some(band * f32::from(p) / 5000.0),
        _ => None,
    };
    let to_px = |w: i32| twips_to_layout_px(w, scale);
    let asked = table.asked_widths(n, target.unwrap_or(band), to_px, hint);
    let Contents {
        mut floor,
        lines: content,
        whole,
        kept,
    } = content_columns(tl, table, n, band, depth);
    /* Issue #1061 — a column grows with a line that may not wrap while the
    table has the room. */
    let grown: Vec<f32> = floor.iter().zip(&whole).map(|(f, l)| f.max(*l)).collect();
    if whole.iter().any(|w| *w > 0.0) && grown.iter().sum::<f32>() <= target.unwrap_or(band) {
        floor = grown;
    }

    let mut natural: Vec<f32> = (0..n)
        .map(|i| match asked[i] {
            AskedWidth::Width(w) => w.max(floor[i]),
            AskedWidth::Content => content[i].max(floor[i]),
            AskedWidth::Nothing if hint(i) > 0.0 => hint(i).max(floor[i]),
            AskedWidth::Nothing => content[i].max(floor[i]),
        })
        .collect();
    let fixed: Vec<bool> = asked
        .iter()
        .map(|a| matches!(a, AskedWidth::Width(_)))
        .collect();
    let sum = |v: &[f32]| v.iter().sum::<f32>();
    let stated: f32 = asked
        .iter()
        .map(|a| {
            if let AskedWidth::Width(w) = a {
                *w
            } else {
                0.0
            }
        })
        .sum();
    let target = target.or_else(|| fixed.iter().all(|f| *f).then_some(stated));
    /* A nested table stays in its host cell as long as its words let it
    (issue #607). */
    let room = |w: f32| {
        if role == GridRole::Yields {
            w.min(band)
        } else {
            w
        }
    };
    let total = sum(&natural);
    let goal = match target {
        Some(t) => room(t),
        /* Free columns grow with their text up to the margin; the ones that
        asked for a width have it anyway. */
        None => room(total.min(band.max(stated))),
    }
    .max(sum(&floor));
    if total < goal {
        let free: f32 = (0..n).filter(|&i| !fixed[i]).map(|i| natural[i]).sum();
        let everyone = free <= 0.0;
        let base = if everyone { total } else { free };
        let factor = if base > 0.0 {
            (goal - (total - base)) / base
        } else {
            1.0
        };
        for i in 0..n {
            if everyone || !fixed[i] {
                natural[i] *= factor;
            }
        }
    } else if total > goal {
        shrink(&mut natural, &floor, goal, |i| !fixed[i]);
        if sum(&natural) > goal && kept.iter().any(|k| *k) {
            shrink(&mut natural, &floor, goal, |i| !kept[i]);
        }
        if sum(&natural) > goal {
            shrink(&mut natural, &floor, goal, |_| true);
        }
    }
    natural
}

/// Narrow the columns `may` names, in proportion and never below their
/// floor, until all of them together are `goal` wide (or none can give any
/// more). Every round pins at least one column, so it ends; a file can ask
/// for very many columns, so a round looks at each of them once.
pub(crate) fn shrink(widths: &mut [f32], floor: &[f32], goal: f32, may: impl Fn(usize) -> bool) {
    let mut free: Vec<usize> = (0..widths.len()).filter(|&i| may(i)).collect();
    while !free.is_empty() {
        let give: f32 = free.iter().map(|&i| widths[i]).sum();
        let rest = widths.iter().sum::<f32>() - give;
        let factor = ((goal - rest) / give.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
        let (pinned, kept): (Vec<usize>, Vec<usize>) = free
            .into_iter()
            .partition(|&i| widths[i] * factor < floor[i]);
        if pinned.is_empty() {
            for i in kept {
                widths[i] *= factor;
            }
            return;
        }
        for i in pinned {
            widths[i] = floor[i].min(widths[i]);
        }
        free = kept;
    }
}

/// What the cells hold, per grid column, cell padding included.
struct Contents {
    /// The longest word.
    floor: Vec<f32>,
    /// The widest line.
    lines: Vec<f32>,
    /// The widest line that may not wrap, 0 for none.
    whole: Vec<f32>,
    /// Whether the width a cell states stands to the last.
    kept: Vec<bool>,
}

fn content_columns(
    tl: &mut TableLayout<'_, '_>,
    table: &engine::Table,
    n: usize,
    band: f32,
    depth: u32,
) -> Contents {
    let (mut floor, mut natural) = (vec![0.0_f32; n], vec![0.0_f32; n]);
    let (mut whole, mut kept) = (vec![0.0_f32; n], vec![false; n]);
    let styled = tl.styled(table, depth);
    let mut spanning: Vec<(usize, usize, f32, f32)> = Vec::new();
    for (ri, row) in table.rows.iter().enumerate() {
        let spot = |ri: usize, ci: usize| cell_flow::CellSpot {
            format: &styled.format,
            at: (ri, ci),
            cell: &row.cells[ci],
            depth,
        };
        let asking = (kept_table::Asking::Stated, band);
        let asks = kept_table::row_asks(tl, table, ri, asking, |tl, ci| {
            let cell = &row.cells[ci];
            if matches!(cell.props.v_merge, engine::VMergeRole::Continue) {
                return kept_table::CellAsk::default();
            }
            let spot = spot(ri, ci);
            let (word, line) = content_widths(tl, spot, band);
            [word, line, spot.unwrapped(line).unwrap_or(0.0)]
        });
        for (ci, start, span) in row.grid_extents() {
            let cell = &row.cells[ci];
            if matches!(cell.props.v_merge, engine::VMergeRole::Continue) {
                continue;
            }
            /* Issue #875 — what the layout takes from the cell's width: the
            margins, or the half of a border that is thicker. */
            let pad = styled.rooms.padding(&styled.format, (ri, ci), tl.scale);
            let pad = pad.start + pad.end;
            let [word, line, unwrapped] = asks[ci];
            for w in whole.iter_mut().skip(start).take(span) {
                if unwrapped > 0.0 {
                    *w = w.max((unwrapped + pad) / span as f32);
                }
            }
            if span == 1 && start < n {
                kept[start] |= spot(ri, ci).keeps_its_width();
            }
            if span == 1 {
                if start < n {
                    floor[start] = floor[start].max(word + pad);
                    natural[start] = natural[start].max(line + pad);
                }
            } else {
                spanning.push((start, span, word + pad, line + pad));
            }
        }
    }
    /* A cell over several columns only needs them to be wide enough
    together. */
    for (start, span, word, line) in spanning {
        let cols = start..(start + span).min(n);
        for (widths, need) in [(&mut floor, word), (&mut natural, line)] {
            let short = need - widths[cols.clone()].iter().sum::<f32>();
            if short > 0.0 && !cols.is_empty() {
                let each = short / cols.len() as f32;
                for w in &mut widths[cols.clone()] {
                    *w += each;
                }
            }
        }
    }
    Contents {
        floor,
        lines: natural,
        whole,
        kept,
    }
}

/// `(longest word, widest unbroken line)` of a cell, indents included, as
/// they are formatted.
fn content_widths(
    tl: &mut TableLayout<'_, '_>,
    spot: cell_flow::CellSpot<'_>,
    band: f32,
) -> (f32, f32) {
    let (word, mut line) = spot.widths(tl);
    let depth = spot.depth + 1;
    if depth < MAX_TABLE_LAYOUT_DEPTH && spot.turn().is_none() {
        for t in spot.cell.blocks.iter().filter_map(engine::Block::as_table) {
            let columns = table_columns(tl, t, band, depth, GridRole::Floor);
            let styled = tl.styled(t, depth);
            let grid = table_width_of(&columns, styled.rooms.inside(band));
            line = line
                .max(grid + styled.rooms.outside_width())
                .max(table_asked_width(tl, t, depth));
        }
    }
    (word, line.max(word))
}

/// `(longest word, widest unbroken line)` of paragraph `p`, indents
/// included, as it is formatted in a cell its table style gives `layer`: the
/// ONE measure of what the text of a column needs (issue #883).
///
/// A tab and a first-line indent do not count for the word: whether Word
/// keeps room for them in front of it was not measured, and a column its
/// author made just wide enough must not grow.
pub(crate) fn paragraph_widths(
    tl: &mut TableLayout<'_, '_>,
    p: &engine::Paragraph,
    layer: Option<&engine::TableCellLayer>,
) -> (f32, f32) {
    let sctx = tl.sctx.in_cell(layer).measuring();
    let p = sctx.cell_paragraph(p);
    let (start, end, first, hanging) = effective_layout_indents(&p, tl.scale);
    let indent = start.max(0.0) + end.max(0.0);
    let first = first.max(0.0) - hanging.max(0.0);
    let laid = layout_paragraph_cached(
        &p,
        tl.fonts,
        tl.cfg,
        tl.scale,
        twips_to_layout_px(UNWRAPPED_TWIPS, tl.scale),
        sctx,
        tl.cache,
    );
    let (word, line) = unwrapped_widths(&p, &sctx.hidden.visible(&p), &laid);
    let line = unwrapped_room(&p, line, sctx.alignment(&p, tl.cfg).fill());
    /* Issue #885 — a list item's number stands on its first line, where that
    line starts, and the text behind it. */
    let number = laid.marker.as_ref().map_or(0.0, |m| m.line.width);
    if line <= 0.0 && number <= 0.0 {
        return (0.0, 0.0);
    }
    let align = sctx.list_level(&p).map(|l| l.align).unwrap_or_default();
    let in_front = number * align.share_in_front();
    let text_at = first + laid.number_advance() - in_front;
    let number_end = if number > 0.0 {
        first + number - in_front
    } else {
        0.0
    };
    (
        word.max(number_end) + indent,
        line + indent + text_at.max(0.0),
    )
}

/// Issue #1271 — the room in which a `line` of `p` does not wrap: where the
/// letters are drawn out its words may take only the part `fill` of it. A
/// single word takes it all.
pub(crate) fn unwrapped_room(p: &engine::Paragraph, line: f32, fill: f32) -> f32 {
    if fill < 1.0 && p.text.trim().contains(char::is_whitespace) {
        line / fill
    } else {
        line
    }
}

/// How much of the advance of `run`'s glyph at byte `at` of `p` is room its
/// line had left, not room it needs: a horizontal line (issue #860) and a
/// positional tab are as wide as the line lets them be, a display formula
/// (issue #858) stands in the middle of it.
fn line_filling(p: &engine::Paragraph, run: &layout::VisualRun, at: u32, advance: f32) -> f32 {
    if let Some(math) = &run.math {
        return math.slack;
    }
    let fills = p.inline_objects.iter().any(|o| {
        o.at == at
            && matches!(
                o.kind,
                engine::InlineKind::HorizontalLine(_) | engine::InlineKind::PositionalTab { .. }
            )
    });
    if fills { advance } else { 0.0 }
}

/// How wide `line` of `p` asks to be: its width without the room it only
/// had left for something ([`line_filling`]).
pub(crate) fn asked_line_width(p: &engine::Paragraph, line: &layout::LineBox) -> f32 {
    if p.inline_objects.is_empty() {
        return line.width - formula::line_slack(line);
    }
    let filled: f32 = line
        .runs
        .iter()
        .flat_map(|r| r.glyphs.iter().map(move |g| (r, g)))
        .map(|(r, g)| line_filling(p, r, r.source_range.start + g.cluster, g.x_advance))
        .sum();
    line.width - filled
}

/// The numbers of notes among what shows of `p` (issue #857).
fn note_marks<'a>(
    p: &'a engine::Paragraph,
    seen: &'a engine::VisibleText<'_>,
) -> impl Iterator<Item = layout::NoteMark> + 'a {
    use engine::InlineKind::{EndnoteRef, FootnoteRef, NoteSelfRef};
    p.inline_objects.iter().filter_map(|o| {
        let own_mark_follows = match o.kind {
            FootnoteRef {
                custom_mark_follows,
                ..
            }
            | EndnoteRef {
                custom_mark_follows,
                ..
            } => custom_mark_follows,
            NoteSelfRef { .. } => false,
            _ => return None,
        };
        let at = seen.to_visible(o.at);
        (at != seen.to_visible(o.at + 1)).then_some(layout::NoteMark {
            at: at as usize,
            own_mark_follows,
        })
    })
}

/// The longest stretch between two break opportunities (its trailing white
/// space hangs, issue #702; a space in it, before which no line ends, does not)
/// and the widest line of paragraph `p` laid out without wrapping. `seen` is
/// what shows of its text (issue #857).
fn unwrapped_widths(
    p: &engine::Paragraph,
    seen: &engine::VisibleText<'_>,
    laid: &ParagraphBox,
) -> (f32, f32) {
    let mut stops = layout::line_opportunities(&seen.text, note_marks(p, seen));
    /* Issue #1189 — no line ends inside a word with small text over it. */
    let guided = p.guided_words();
    let seen_at = |at: u32| seen.to_visible(at) as usize;
    let words = guided.iter();
    let words: Vec<_> = words
        .map(|(word, _)| seen_at(word.start)..seen_at(word.end))
        .collect();
    stops.retain(|&at| {
        let word = words.get(words.partition_point(|word| word.end <= at));
        word.is_none_or(|word| at <= word.start)
    });
    /* Where the letters of each stretch end. */
    let mut from = 0;
    let ends = stops.iter().copied().chain([seen.text.len()]);
    let ends: Vec<usize> = ends
        .map(|to| {
            let stretch = seen.text.get(from..to).unwrap_or_default();
            let end = from + stretch.trim_end().len();
            from = to;
            end
        })
        .collect();
    let mut segments = vec![0.0_f32; stops.len() + 1];
    let mut line_width = 0.0_f32;
    for line in &laid.lines {
        let mut ink = 0.0_f32;
        for run in &line.runs {
            for g in &run.glyphs {
                let at = run.source_range.start + g.cluster;
                let c = p.text.get(at as usize..).and_then(|t| t.chars().next());
                let shown_at = seen_at(at);
                let segment = stops.partition_point(|&s| s <= shown_at);
                if c.is_some_and(char::is_whitespace) {
                    if c != Some('\t') && shown_at < ends[segment] {
                        segments[segment] += g.x_advance;
                    }
                    continue;
                }
                let mut asked = g.x_advance;
                if c == Some('\u{FFFC}') || run.math.is_some() {
                    asked -= line_filling(p, run, at, g.x_advance);
                }
                segments[segment] += asked;
                ink += asked;
            }
        }
        line_width = line_width.max(ink).max(asked_line_width(p, line));
    }
    (segments.into_iter().fold(0.0, f32::max), line_width)
}

#[cfg(test)]
#[path = "table_widths_tests.rs"]
mod tests;
