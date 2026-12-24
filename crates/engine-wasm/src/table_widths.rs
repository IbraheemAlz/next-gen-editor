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
//!   that asked for nothing, then all in proportion.
//! - With no width for the table and a column of its own free, the table is
//!   as wide as its content and is not stretched to the margins.
//!
//! The longest word is read off the paragraph laid out with its own
//! formatting ([`content_widths`]): a small font must not hold a column
//! above the width Word gave it. It is laid out on a line wider than any
//! page, so what takes the room a line has left (a display formula, a
//! horizontal line, a positional tab) must not count
//! ([`asked_line_width`]).

use super::*;

/// What the cells of one grid column ask for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    /// No `<w:tcW>` at all.
    Nothing,
    /// `w:type="auto"`: as wide as the content.
    Content,
    Width(f32),
}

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
        && hit.len() == autofit_column_count(table, grid.len())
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
    let n = autofit_column_count(table, grid.len());
    let hint = |i: usize| grid.get(i).copied().unwrap_or(0.0).max(0.0);
    let target = match table.props.width {
        Some(engine::CellWidth::Dxa(w)) if w > 0 => Some(twips_to_layout_px(w, scale)),
        Some(engine::CellWidth::Pct(p)) if p > 0 => Some(band * f32::from(p) / 5000.0),
        _ => None,
    };
    let asked = asked_widths(table, n, target.unwrap_or(band), scale, &hint);
    let (floor, content) = content_columns(tl, table, n, band, depth);

    let mut natural: Vec<f32> = (0..n)
        .map(|i| match asked[i] {
            Asked::Width(w) => w.max(floor[i]),
            Asked::Content => content[i].max(floor[i]),
            Asked::Nothing if hint(i) > 0.0 => hint(i).max(floor[i]),
            Asked::Nothing => content[i].max(floor[i]),
        })
        .collect();
    let fixed: Vec<bool> = asked.iter().map(|a| matches!(a, Asked::Width(_))).collect();
    let sum = |v: &[f32]| v.iter().sum::<f32>();
    let stated: f32 = asked
        .iter()
        .map(|a| if let Asked::Width(w) = a { *w } else { 0.0 })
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

/// What each grid column's cells ask for. A cell over several columns
/// speaks for the ones none of whose own cells do.
fn asked_widths(
    table: &engine::Table,
    n: usize,
    percent_of: f32,
    scale: f32,
    hint: &dyn Fn(usize) -> f32,
) -> Vec<Asked> {
    let mut asked = vec![Asked::Nothing; n];
    let mut spanning: Vec<(usize, usize, f32)> = Vec::new();
    for row in &table.rows {
        let mut at = 0usize;
        for cell in &row.cells {
            let span = cell.props.grid_span.max(1) as usize;
            let start = at;
            at += span;
            let width = match cell.props.width {
                Some(engine::CellWidth::Dxa(w)) if w > 0 => twips_to_layout_px(w, scale),
                Some(engine::CellWidth::Pct(p)) if p > 0 => percent_of * f32::from(p) / 5000.0,
                Some(engine::CellWidth::Auto) => {
                    for a in asked.iter_mut().skip(start).take(span) {
                        if *a == Asked::Nothing {
                            *a = Asked::Content;
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            if span == 1 {
                if let Some(a) = asked.get_mut(start) {
                    *a = Asked::Width(match *a {
                        Asked::Width(w) => w.max(width),
                        _ => width,
                    });
                }
            } else {
                spanning.push((start, span, width));
            }
        }
    }
    for (start, span, width) in spanning {
        let cols = start..(start + span).min(n);
        let known: f32 = asked[cols.clone()]
            .iter()
            .map(|a| if let Asked::Width(w) = a { *w } else { 0.0 })
            .sum();
        let open: Vec<usize> = cols
            .filter(|&i| !matches!(asked[i], Asked::Width(_)))
            .collect();
        let rest = width - known;
        if open.is_empty() || rest <= 0.0 {
            continue;
        }
        let hints: f32 = open.iter().map(|&i| hint(i)).sum();
        for &i in &open {
            let share = if hints > 0.0 {
                hint(i) / hints
            } else {
                1.0 / open.len() as f32
            };
            if share > 0.0 {
                asked[i] = Asked::Width(rest * share);
            }
        }
    }
    asked
}

/// `(longest word, widest line)` per grid column, cell padding included.
fn content_columns(
    tl: &mut TableLayout<'_, '_>,
    table: &engine::Table,
    n: usize,
    band: f32,
    depth: u32,
) -> (Vec<f32>, Vec<f32>) {
    let (mut floor, mut natural) = (vec![0.0_f32; n], vec![0.0_f32; n]);
    let styled = tl.styled(table);
    let mut spanning: Vec<(usize, usize, f32, f32)> = Vec::new();
    for (ri, row) in table.rows.iter().enumerate() {
        let mut at = 0usize;
        for (ci, cell) in row.cells.iter().enumerate() {
            let span = cell.props.grid_span.max(1) as usize;
            let start = at;
            at += span;
            if matches!(cell.props.v_merge, engine::VMergeRole::Continue) {
                continue;
            }
            /* Issue #875 — what the layout takes from the cell's width: the
            margins, or the half of a border that is thicker. */
            let pad = styled.rooms.padding(table, (ri, ci), tl.scale);
            let pad = pad.start + pad.end;
            let layer = styled.format.layer(ri, ci);
            let (word, line) = content_widths(tl, &cell.blocks, band, depth + 1, layer);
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
    (floor, natural)
}

/// `(longest word, widest unbroken line)` of a cell's `blocks`, indents
/// included, as they are formatted.
fn content_widths(
    tl: &mut TableLayout<'_, '_>,
    blocks: &[engine::Block],
    band: f32,
    depth: u32,
    layer: Option<&engine::TableCellLayer>,
) -> (f32, f32) {
    /// Wider than any page (22 in): nothing wraps.
    const UNWRAPPED_TWIPS: i32 = 8 * 1584 * 20;
    let (mut word, mut line) = (0.0_f32, 0.0_f32);
    for block in blocks {
        match block {
            engine::Block::Paragraph(p) => {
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
                let (w, l) = unwrapped_widths(&p, &sctx.hidden.visible(&p), &laid);
                /* Issue #885 — a list item's number stands on its first line,
                where that line starts, and the text behind it. */
                let number = laid.marker.as_ref().map_or(0.0, |m| m.line.width);
                let align = sctx.list_level(&p).map(|l| l.align).unwrap_or_default();
                let in_front = number * align.share_in_front();
                let text_at = first + laid.number_advance() - in_front;
                if l > 0.0 || number > 0.0 {
                    word = word.max(w + indent).max(first + number - in_front + indent);
                    line = line.max(l + indent + text_at.max(0.0));
                }
            }
            engine::Block::Table(t) => {
                word = word
                    .max(measure_unbreakable_width_at(tl, std::slice::from_ref(block), depth).0);
                if depth < MAX_TABLE_LAYOUT_DEPTH {
                    let columns = table_columns(tl, t, band, depth, GridRole::Floor);
                    let styled = tl.styled(t);
                    let grid = table_width_of(&columns, styled.rooms.inside(band));
                    line = line
                        .max(grid + styled.rooms.outside_width())
                        .max(table_asked_width(tl, t, depth));
                }
                line = line.max(word);
            }
        }
    }
    (word, line)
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

/// The longest stretch between two break opportunities (its trailing white
/// space hangs, issue #702) and the widest line of paragraph `p` laid out
/// without wrapping. `seen` is what shows of its text (issue #857).
fn unwrapped_widths(
    p: &engine::Paragraph,
    seen: &engine::VisibleText<'_>,
    laid: &ParagraphBox,
) -> (f32, f32) {
    let stops = text_pipeline::break_opportunities(&seen.text);
    let mut segments = vec![0.0_f32; stops.len() + 1];
    let mut line_width = 0.0_f32;
    for line in &laid.lines {
        let mut ink = 0.0_f32;
        for run in &line.runs {
            for g in &run.glyphs {
                let at = run.source_range.start + g.cluster;
                let c = p.text.get(at as usize..).and_then(|t| t.chars().next());
                if c.is_some_and(char::is_whitespace) {
                    continue;
                }
                let mut asked = g.x_advance;
                if c == Some('\u{FFFC}') || run.math.is_some() {
                    asked -= line_filling(p, run, at, g.x_advance);
                }
                let segment = stops.partition_point(|&s| s <= seen.to_visible(at) as usize);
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
