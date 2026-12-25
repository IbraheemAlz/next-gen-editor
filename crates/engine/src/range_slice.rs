//! Issue #617 — a selection as standalone blocks: what the rich clipboard
//! flavours (`text/html`, the `.docx` fragment) are written from.
//!
//! ONE walk, over the same [`RangeTarget`]s the plain text
//! ([`DocumentTree::targets_plain_text`]) and character formatting read
//! ([`DocumentTree::range_targets`], [`DocumentTree::cell_rect_targets`]),
//! so the three flavours cannot disagree on what is covered. The rules:
//!
//! - The fragment is the block list of the innermost container (the body,
//!   a cell) that holds the whole range; inside one cell it is that cell's
//!   content, never the cell.
//! - A paragraph is clipped to its covered bytes.
//! - A table the range runs into, out of or past contributes its reached
//!   rows WHOLE (issue #615: the selection snapped to them): every grid
//!   column, cells the range does not reach left empty.
//! - A range INSIDE one table — a `TABLE_CELLS` rectangle, a range between
//!   two of its cells — contributes the rows by the grid columns it
//!   reaches.
//! - Hidden text stays behind (issue #857, [`crate::HiddenText`]), and so
//!   does a paragraph nothing of which shows. What a move within the editor
//!   must not lose is asked for by name
//!   ([`DocumentTree::slice_with_hidden`]).
//! - A merged cell counts once, by its first cell. A merge the cut
//!   shortens spans the rows that are left; a covered cell whose merge
//!   starts above the cut is an empty cell of its own.
//! - A field over several paragraphs (a table of contents) is one when all
//!   of it is covered, else its text (issue #1002).
//! - A bookmark goes along when all it marks is covered (issue #1035).
//! - A content control goes along where a cut would take it away, else its
//!   text does (issue #1088, [`control_copy`]).
//!
//! - A section break goes along with the mark it hangs on: when the text behind
//!   it is reached too (issue #1207, [`crate::section_copy`]).
//!
//! The fragment is new content wherever it lands: no structural revision or
//! other source markup travels ([`strip_section_marker`]).

use crate::bookmarks::Covered;
use crate::html_note::CopiedNote;
use crate::{
    Block, BlockPath, CellWidth, DocumentTree, HiddenText, InlineKind, InlineObject, LogicalPos,
    Paragraph, PathStep, RangeTarget, SectionProps, SpanStyle, Table, TableCell, TableRow,
    TrackedProps, VMergeRole, VisibleText, comment_copy, control_copy, for_each_image_mut,
    row_extents, strip_section_marker, whole_fields,
};
use std::collections::HashMap;

/// What a slice takes of the paragraphs it reaches: the text this shows, the
/// bookmarks it covers whole.
struct Takes<'a> {
    hidden: HiddenText<'a>,
    marks: Covered,
    /// The paragraph it ends in, whose mark stays behind.
    last: &'a BlockPath,
}

impl Takes<'_> {
    /// The section break on the mark of `p`, at `path`.
    fn break_on(&self, p: &Paragraph, path: &BlockPath) -> Option<Box<SectionProps>> {
        let goes = path.steps.len() == 1 && path != self.last;
        p.section_end.clone().filter(|_| goes)
    }
}

/// Push the covered part of `p`, as a paragraph of its own, without what
/// it hides (issue #857). Out of line, like every helper here that holds a
/// block, cell or table by value: the walk recurses once per nesting level,
/// and the wasm worker's stack is 1 MiB for [`crate::MAX_TABLE_NESTING`] of
/// them.
#[inline(never)]
fn push_clipped(
    doc: &DocumentTree,
    takes: &Takes<'_>,
    p: &Paragraph,
    target: &RangeTarget,
    out: &mut Vec<Block>,
) {
    let hidden = &takes.hidden;
    let len = p.text.len() as u32;
    let section_end = takes.break_on(p, &target.path);
    let mut clip = match hidden.clip(doc, target, p) {
        Some(None) if section_end.is_none() => return,
        Some(None) => doc.new_paragraph(),
        Some(Some(clip)) => strip_section_marker(clip),
        None => {
            let mut clip = if hidden.is_shown() {
                saying_what_is_hidden(doc, hidden.shown(false), p, target)
            } else {
                p.clone()
            };
            if target.hi < len {
                clip = clip.split_at(target.hi).0;
            }
            if target.lo > 0 {
                clip = clip.split_at(target.lo).1;
            }
            let mut clip = strip_section_marker(clip);
            clip.source_markup = control_copy::of_the_line(p, (target.lo, target.hi.min(len)));
            clip
        }
    };
    clip.body_xml = control_copy::ends_at(&p.body_xml, (target.lo == 0, target.hi >= len));
    /* Issue #1452 — the file it goes to has it. */
    if clip.is_added() {
        control_copy::written_anew(&mut clip);
    }
    if takes.marks.any_in(&target.path) {
        let ranges = match hidden.is_shown() {
            true => Vec::new(),
            false => hidden.at(doc, &target.path, |h| h.ranges(p)),
        };
        let text = VisibleText::new(&p.text, ranges);
        let shown = |at| text.to_visible(p.snap_offset(at));
        takes.marks.put_into(&mut clip, target, &shown);
    }
    clip.section_end = section_end;
    out.push(Block::Paragraph(clip));
}

/// `p` with what a style hides of it hidden by its own formatting: where it
/// is pasted, text that does not say it is hidden shows.
fn saying_what_is_hidden(
    doc: &DocumentTree,
    rules: HiddenText<'_>,
    p: &Paragraph,
    target: &RangeTarget,
) -> Paragraph {
    let hide = || SpanStyle {
        vanish: Some(true),
        ..SpanStyle::default()
    };
    rules.at(doc, &target.path, |h| {
        let styled = |p: Paragraph, (lo, hi): (u32, u32)| p.apply_style(lo, hi, hide());
        let mut out = h.ranges(p).into_iter().fold(p.clone(), styled);
        if h.mark(p) {
            let mark = out.mark_style.take().map(|m| *m).unwrap_or_default();
            out.mark_style = Some(Box::new(mark.merged_with(hide())));
        }
        out
    })
}

/// How many paragraphs `blocks` hold, at any depth, and how many bytes of
/// text.
pub(crate) fn amount(blocks: &[Block]) -> (usize, usize) {
    let sum = |a: (usize, usize), b: (usize, usize)| (a.0 + b.0, a.1 + b.1);
    let one = |b: &Block| match b {
        Block::Paragraph(p) => {
            let stories = p.inline_objects.iter().flat_map(InlineObject::stories);
            let inside = stories.map(|s| amount(&s.body));
            inside.fold((1, p.text.len()), sum)
        }
        Block::Table(t) => {
            let cells = t.rows.iter().flat_map(|r| &r.cells);
            cells.map(|c| amount(&c.blocks)).fold((0, 0), sum)
        }
    };
    blocks.iter().map(one).fold((0, 0), sum)
}

/// The part of a table a range reaches: rows `r0..=r1` by grid columns
/// `g0..=g1`, and the targets in each reached cell (by row and cell index).
struct TableCutout<'t> {
    reached: HashMap<(u32, u32), &'t [RangeTarget]>,
    r0: usize,
    r1: usize,
    g0: usize,
    g1: usize,
}

impl<'t> TableCutout<'t> {
    /// Of `t`, for `targets` whose step `d` is its `Cell` step: whole rows,
    /// or — `inside_table`, the whole range lies in `t` — the reached rows
    /// by the reached grid columns.
    #[inline(never)]
    fn new(t: &Table, targets: &'t [RangeTarget], d: usize, inside_table: bool) -> Option<Self> {
        let reached: HashMap<(u32, u32), &[RangeTarget]> = targets
            .chunk_by(|a, b| a.path.steps.get(d) == b.path.steps.get(d))
            .filter_map(|group| match group.first()?.path.steps.get(d)? {
                PathStep::Cell { row, col } => Some(((*row, *col), group)),
                PathStep::Block(_) => None,
            })
            .collect();
        let r0 = reached.keys().map(|&(r, _)| r).min()? as usize;
        let r1 = reached.keys().map(|&(r, _)| r).max()? as usize;
        let mut cut = Self {
            reached,
            r0,
            r1,
            g0: 0,
            g1: usize::MAX,
        };
        if inside_table {
            (cut.g0, cut.g1) = (usize::MAX, 0);
            for (r, row) in t.rows.iter().enumerate().take(r1 + 1).skip(r0) {
                for (c, start, span) in row_extents(row) {
                    if cut.reached.contains_key(&(r as u32, c as u32)) {
                        cut.g0 = cut.g0.min(start);
                        cut.g1 = cut.g1.max(start + span - 1);
                    }
                }
            }
        }
        /* Rows holding nothing but continuations of the merges above have
        no paragraph the range could reach: they go with those merges, as
        in a deletion (issue #638). */
        while t.rows.get(cut.r1 + 1).is_some_and(|row| {
            let mut in_band = row_extents(row)
                .filter(|&(_, start, span)| cut.kept(start, span) > 0)
                .peekable();
            in_band.peek().is_some()
                && in_band.all(|(c, ..)| row.cells[c].props.v_merge == VMergeRole::Continue)
        }) {
            cut.r1 += 1;
        }
        Some(cut)
    }

    /// How many of the `span` grid columns from `start` are in the cutout.
    fn kept(&self, start: usize, span: usize) -> usize {
        let end = (start + span).min(self.g1.saturating_add(1));
        end.saturating_sub(start.max(self.g0))
    }
}

/// Push `row`'s formatting over `cells`; a tracked change of the row stays
/// behind (issue #660: of a table and a cell too, `TrackedProps::to_record`).
/// Of the columns it skips (issue #986) those in the cutout are skipped there
/// too.
#[inline(never)]
fn push_row(row: &TableRow, cut: &TableCutout<'_>, cells: Vec<TableCell>, out: &mut Vec<TableRow>) {
    let mut props = row.props.to_record();
    props.revisions.clear();
    props.grid_before = cut.kept(0, usize::from(props.grid_before)) as u8;
    props.grid_after = cut.kept(row.cells_end(), usize::from(props.grid_after)) as u8;
    out.push(TableRow {
        props,
        cells,
        source_markup: None,
    });
}

/// Push the table `cut` takes out of `t`, its `rows` built: the grid
/// columns that are left, its own formatting, its merges settled.
#[inline(never)]
fn push_table(t: &Table, cut: &TableCutout<'_>, rows: Vec<TableRow>, out: &mut Vec<Block>) {
    let columns_cut = cut.g0 > 0 || cut.g1 < t.grid_width().saturating_sub(1);
    let grid: Vec<i32> = t
        .grid
        .iter()
        .enumerate()
        .filter(|&(g, _)| cut.kept(g, 1) > 0)
        .map(|(_, w)| *w)
        .collect();
    let mut props = t.props.to_record();
    if columns_cut && props.width.is_some() {
        /* The table's own width was for all its columns. */
        let width = grid.iter().fold(0i32, |sum, w| sum.saturating_add(*w));
        props.width = (width > 0).then_some(CellWidth::Dxa(width));
    }
    let mut rows = rows;
    if columns_cut {
        for row in &mut rows {
            if row.props.grid_before == 0 {
                row.props.width_before = None;
            }
            if row.props.grid_after == 0 {
                row.props.width_after = None;
            }
            row.restate_gap_widths(&grid);
        }
    }
    let mut table = Table {
        grid,
        props,
        rows: rows.into(),
        dirty: true,
        source_xml: None,
        body_xml: control_copy::ends_at(&t.body_xml, (cut.r0 == 0, cut.r1 + 1 >= t.rows.len())),
        source_markup: None,
    };
    if columns_cut || cut.r0 > 0 || cut.r1 + 1 < t.rows.len() {
        table.settle_cut_merges();
    }
    out.push(Block::Table(table));
}

impl Table {
    /// Settle the vertical merges of a table cut out of another one: a
    /// continuation whose first cell stayed behind stands on its own, a
    /// merged cell whose continuations did is an ordinary cell.
    fn settle_cut_merges(&mut self) {
        self.heal_orphan_continuations();
        for r in 0..self.rows.len() {
            let alone: Vec<usize> = row_extents(&self.rows[r])
                .filter(|&(i, start, _)| {
                    self.rows[r].cells[i].props.v_merge == VMergeRole::Restart
                        && self.vmerge_run_rows(r, start).1 == r
                })
                .map(|(i, ..)| i)
                .collect();
            for i in alone {
                self.rows[r].cells[i].props.v_merge = VMergeRole::None;
            }
        }
    }
}

impl DocumentTree {
    /// Issue #617 — the logical range between `start` and `end` as blocks:
    /// [`Self::slice_targets`] over [`Self::range_targets`].
    pub fn slice_blocks(&self, start: LogicalPos, end: LogicalPos) -> Vec<Block> {
        self.slice_targets(&self.range_targets(&start, &end))
    }

    /// Issue #617 — the covered sub-tree of `targets` (what
    /// [`Self::range_targets`] or [`Self::cell_rect_targets`] resolved, in
    /// document order) as standalone blocks. Rules: the module docs.
    pub fn slice_targets(&self, targets: &[RangeTarget]) -> Vec<Block> {
        let mut out = self.slice(targets, self.hidden_text());
        control_copy::drop_controls_around_all(&mut out);
        out
    }

    /// Issue #914 — [`Self::slice_targets`] with the hidden text among it,
    /// for this editor alone: a cut takes it out, so the paste of that cut
    /// brings it back. `None` when `slice`, the ordinary one, is all of it.
    pub fn slice_with_hidden(
        &self,
        targets: &[RangeTarget],
        slice: &[Block],
    ) -> Option<Vec<Block>> {
        let mut whole = self.slice(targets, self.hidden_text().shown(true));
        control_copy::drop_controls_around_all(&mut whole);
        (amount(&whole) != amount(slice)).then_some(whole)
    }

    pub(crate) fn slice(&self, targets: &[RangeTarget], hidden: HiddenText<'_>) -> Vec<Block> {
        let mut out = Vec::new();
        let (Some(first), Some(last)) = (targets.first(), targets.last()) else {
            return out;
        };
        let marks = Covered::by(self, targets);
        let takes = Takes {
            hidden,
            marks,
            last: &last.path,
        };
        let (fs, ls) = (&first.path.steps, &last.path.steps);
        /* The innermost container both ends live in: their common steps up
        to the last one that leads into a block list. */
        let common = fs.iter().zip(ls).take_while(|(a, b)| a == b).count();
        let d = fs[..common]
            .iter()
            .rposition(|s| matches!(s, PathStep::Cell { .. }))
            .map_or(0, |i| i + 1);
        /* Both ends under one block of it, in different cells: the range
        lies inside that table. */
        let inside_table = fs.get(d) == ls.get(d);
        match fs[..d].split_last() {
            None => {
                let block = |i: usize| self.blocks.get(i);
                self.slice_into(&takes, &block, targets, 0, inside_table, &mut out);
                self.settle_copied_breaks(&first.path, &mut out);
            }
            Some((PathStep::Cell { row, col }, table)) => {
                let table = BlockPath {
                    steps: table.to_vec(),
                };
                if let Some(cell) = self
                    .table_at_path(&table)
                    .and_then(|t| t.rows.get(*row as usize)?.cells.get(*col as usize))
                {
                    let block = |i: usize| cell.blocks.get(i);
                    self.slice_into(&takes, &block, targets, d, inside_table, &mut out);
                }
            }
            Some((PathStep::Block(_), _)) => {}
        }
        whole_fields::drop_halves(&mut out);
        out
    }

    /// Push the blocks of one container that `targets` reach; their step
    /// `d` indexes it (`block`). Recursion is bounded by the targets' own
    /// depth ([`crate::MAX_TABLE_NESTING`]).
    fn slice_into<'a>(
        &self,
        takes: &Takes<'_>,
        block: &dyn Fn(usize) -> Option<&'a Block>,
        targets: &[RangeTarget],
        d: usize,
        inside_table: bool,
        out: &mut Vec<Block>,
    ) {
        for group in targets.chunk_by(|a, b| a.path.steps.get(d) == b.path.steps.get(d)) {
            let first = &group[0];
            let Some(PathStep::Block(i)) = first.path.steps.get(d) else {
                continue;
            };
            match block(*i as usize) {
                Some(Block::Paragraph(p)) => push_clipped(self, takes, p, first, out),
                Some(Block::Table(t)) => {
                    let Some(cut) = TableCutout::new(t, group, d + 1, inside_table) else {
                        continue;
                    };
                    let mut rows = Vec::with_capacity(cut.r1 + 1 - cut.r0);
                    for r in cut.r0..=cut.r1 {
                        let Some(row) = t.rows.get(r) else { break };
                        let mut cells = Vec::with_capacity(row.cells.len());
                        for (c, start, span) in row_extents(row) {
                            let kept = cut.kept(start, span);
                            if kept == 0 {
                                continue;
                            }
                            let cell = &row.cells[c];
                            let mut blocks = Vec::new();
                            if let Some(group) = cut.reached.get(&(r as u32, c as u32)) {
                                /* The range parted above this level: a
                                table in here is entered from outside. */
                                let inner = |i: usize| cell.blocks.get(i);
                                self.slice_into(takes, &inner, group, d + 2, false, &mut blocks);
                            }
                            self.push_cell(cell, (kept < span).then_some(kept), blocks, &mut cells);
                        }
                        if cells.is_empty() {
                            /* No cell of the row stands on these columns (it
                            is short, or skips them): one that does. */
                            let bare = TableRow::default();
                            let all = cut.kept(0, t.grid_width()).clamp(1, u8::MAX as usize);
                            self.push_cell(
                                &TableCell::default(),
                                Some(all),
                                Vec::new(),
                                &mut cells,
                            );
                            push_row(&bare, &cut, cells, &mut rows);
                            continue;
                        }
                        push_row(row, &cut, cells, &mut rows);
                    }
                    push_table(t, &cut, rows, out);
                }
                None => {}
            }
        }
        control_copy::drop_cut_controls(out);
    }

    /// Push `cell` with `blocks` as its content — an empty paragraph when
    /// there is none: a cell the range does not reach, or one a merge
    /// covers (what it holds is never shown) — spanning `narrowed` grid
    /// columns where the cutout cuts it.
    #[inline(never)]
    fn push_cell(
        &self,
        cell: &TableCell,
        narrowed: Option<usize>,
        mut blocks: Vec<Block>,
        out: &mut Vec<TableCell>,
    ) {
        let mut props = cell.props.to_record();
        if let Some(kept) = narrowed {
            props.grid_span = kept as u8;
            props.width = None;
        }
        if blocks.is_empty() {
            blocks.push(Block::Paragraph(self.new_paragraph()));
        }
        out.push(TableCell {
            props,
            blocks,
            source_markup: None,
        });
    }

    /// Issue #617 — the document the clipboard's `.docx` fragment is
    /// written from: `blocks` (a slice of this document or of one of its
    /// stories) with what they name here — the pictures' bytes (issue
    /// #579), the list definitions, the styles (issue #801), the root's
    /// namespace bindings (issue #468), its `notes` (issue #1086), the size of
    /// its page (issue #1295). A trailing table gets the paragraph Word wants
    /// behind it.
    pub fn clipboard_fragment(
        &self,
        mut blocks: Vec<Block>,
        mut notes: Vec<CopiedNote>,
    ) -> DocumentTree {
        if matches!(blocks.last(), Some(Block::Table(_))) {
            blocks.push(Block::Paragraph(self.new_paragraph()));
        }
        let bodies = notes.iter_mut().map(|note| &mut note.body[..]);
        for blocks in std::iter::once(&mut blocks[..]).chain(bodies) {
            control_copy::name_no_parts(blocks);
            comment_copy::name_no_comments(blocks);
        }
        let mut media = HashMap::new();
        let mut bring = |kind: &mut InlineKind| {
            if let Some(key) = kind.image_media_key()
                && let Some(blob) = self.media.get(key)
            {
                media.entry(key.to_string()).or_insert_with(|| blob.clone());
            }
        };
        for_each_image_mut(&mut blocks, &mut bring);
        for note in &mut notes {
            for_each_image_mut(&mut note.body, &mut bring);
        }
        let section = crate::section_copy::without_bands(&mut blocks);
        let mut out = DocumentTree::from_blocks(blocks);
        out.body_section = section.unwrap_or_else(|| SectionProps {
            geometry: self.body_section.geometry,
            ..SectionProps::default()
        });
        out.media = media.into();
        out.numbering = self.numbering.clone();
        out.adopt_styles_of(self);
        out.style_defaults = self.style_defaults.clone();
        out.style_run_defaults = self.style_run_defaults.clone();
        out.document_root_attrs = self.document_root_attrs.clone();
        for note in notes {
            out.set_note_story(note.at.kind, note.at.id as i32, note.body);
        }
        out
    }
}
