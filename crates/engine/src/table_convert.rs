//! Issue #920 — Word's "Convert text to table" and "Convert to text".
//!
//! **Text to table.** Every paragraph is a row and its fields
//! ([`text_fields`]) are the cells; fields beyond the last column go on in
//! further rows, a line with fewer leaves empty cells behind. With
//! [`TextSeparator::Paragraph`] the paragraphs themselves fill the columns,
//! row after row. A cell holds the paragraph it came from, cut at the
//! separators: its formatting, its list, links, objects, bookmarks and
//! comments go along, only the separators go.
//!
//! **Table to text** is the way back. The separator takes the place of the end
//! of a cell, so the last paragraph of a cell and the first one of the next
//! become one, in the formatting of the first; with paragraph marks every
//! cell keeps its own. A table inside a cell stays one. The rows that are not
//! converted stay tables above and below the text.
//!
//! What would have to be torn is refused and nothing is changed
//! ([`ConvertRefusal`]): a content control over several cells or lines, unless
//! it holds all of it, and tracked rows and paragraph marks.

use std::collections::HashSet;

use crate::char_styles::CharacterStyles;
use crate::content_control::{control_ranges, is_control};
use crate::envelope::{self, Enveloped};
use crate::{
    Block, BlockPath, BodyFragment, BodyPassthrough, DocumentTree, LogicalPos, Paragraph,
    ParagraphRun, PathStep, RunRefusal, Table, TableError, TableRow, TableSeed, TextSeparator,
    Vector, check_table_dims, mutate_cell_blocks_in_top, text_fields, text_input,
};

/// The bytes of one field of a paragraph.
type Field = (u32, u32);

/// A document after a conversion.
#[derive(Clone, Debug)]
pub struct Converted {
    pub doc: DocumentTree,
    /// What came out: the first and the last position in it.
    pub start: LogicalPos,
    pub end: LogicalPos,
}

/// Why nothing was converted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConvertRefusal {
    /// The paragraphs cannot be taken one by one.
    Run(RunRefusal),
    /// A line break, an object or a control character separates nothing.
    Separator,
    /// No row or column, or more than a table can have.
    Size(TableError),
    /// The path addresses no table, or the rows are none of it.
    NoTable,
    /// A row or the end of a paragraph is a tracked change.
    Tracked,
    /// A content control holds part of what is converted and something else,
    /// or several cells of it.
    Control,
}

/// The character between two fields; `None`: the paragraphs are the fields.
fn separator_char(separator: TextSeparator) -> Result<Option<char>, ConvertRefusal> {
    let is_text = |c: char| {
        text_input::is_xml_char(c)
            && !c.is_control()
            && !text_input::is_break(c)
            && c != text_input::OBJECT_SENTINEL
    };
    match separator.as_char() {
        Some(c) if c != '\t' && !is_text(c) => Err(ConvertRefusal::Separator),
        c => Ok(c),
    }
}

/// Which cell each field goes to.
struct Cells {
    columns: u32,
    rows: u32,
    /// The row each paragraph begins in; `None`: the paragraphs fill the
    /// columns.
    begins: Option<Vec<u32>>,
}

impl Cells {
    fn of(fields: &[Vec<Field>], columns: u32, flow: bool) -> Result<Self, TableError> {
        check_table_dims(1, columns)?;
        let rows_of = |count: usize| (count as u64).div_ceil(u64::from(columns));
        let mut rows = 0u64;
        let begins: Vec<u32> = fields
            .iter()
            .map(|f| {
                let begin = rows;
                rows += rows_of(f.len());
                u32::try_from(begin).unwrap_or(u32::MAX)
            })
            .collect();
        if flow {
            rows = rows_of(fields.len());
        }
        let rows = u32::try_from(rows).unwrap_or(u32::MAX);
        check_table_dims(rows, columns)?;
        Ok(Self {
            columns,
            rows,
            begins: (!flow).then_some(begins),
        })
    }

    /// Row and column of field `k` of paragraph `n`.
    fn cell(&self, n: usize, k: usize) -> (u32, u32) {
        let (begin, at) = match &self.begins {
            Some(begins) => (begins[n], k as u32),
            None => (0, n as u32),
        };
        (begin + at / self.columns, at % self.columns)
    }
}

/// The fields of `p`, each a paragraph without the separator in front of it.
/// `at`: where `p` begins in the paragraph `fields` counts in. Cut in halves
/// of the list: each cut copies the paragraph, and there can be as many as it
/// has letters. And in front of a separator, not behind it: what is set there
/// without a letter (the start of a bookmark or of a content control) belongs
/// to the field that follows.
fn cut(
    p: &Paragraph,
    fields: &[Field],
    at: u32,
    styles: &CharacterStyles,
    out: &mut Vec<Paragraph>,
) {
    match fields {
        [] => {}
        [(from, to)] => {
            let separator = from - at;
            let mut piece = p.delete_text(0, separator);
            if separator > 0 && from == to {
                /* An empty cell is typed into as the place was. */
                let typed = p.typing_style_beside_links(separator, styles);
                piece.mark_style = p.insertion_mark(typed);
            }
            out.push(piece);
        }
        _ => {
            let (left, right) = fields.split_at(fields.len() / 2);
            let middle = left[left.len() - 1].1;
            let (a, b) = p.split_at(middle - at);
            cut(&a, left, at, styles, out);
            cut(&b, right, middle, styles, out);
        }
    }
}

/// Whether a separator stands in one of the controls inside the line of `p`.
fn cuts_a_control(p: &Paragraph, fields: &[Field]) -> bool {
    let separators = &fields[..fields.len().saturating_sub(1)];
    !separators.is_empty()
        && control_ranges(p).into_iter().any(|(start, end)| {
            let k = separators.partition_point(|f| f.1 < start);
            separators.get(k).is_some_and(|f| f.1 < end)
        })
}

/// Take the ends of the envelopes `ids` off `item`, and put them on `around`.
fn take_out(item: &mut Paragraph, ids: &HashSet<u32>, around: &mut BodyPassthrough) {
    let Some(own) = item.body_xml.as_deref_mut() else {
        return;
    };
    let goes = |f: &BodyFragment| match f {
        BodyFragment::Open { id, .. } | BodyFragment::Close { id } => ids.contains(id),
        BodyFragment::Verbatim { .. } => false,
    };
    for (from, to) in [
        (&mut own.before, &mut around.before),
        (&mut own.after, &mut around.after),
    ] {
        let (out, kept) = std::mem::take(from).into_iter().partition(goes);
        *from = kept;
        to.extend::<Vec<_>>(out);
    }
    let (out, kept) = std::mem::take(&mut own.placeholders)
        .into_iter()
        .partition(|(id, _)| ids.contains(id));
    own.placeholders = kept;
    around.placeholders.extend::<Vec<_>>(out);
    if own.is_empty() {
        item.body_xml = None;
    }
}

impl Table {
    /// A table like this one that has only `rows` of it; the envelopes around
    /// it are the caller's.
    pub(crate) fn with_rows(&self, rows: Vector<TableRow>) -> Self {
        let mut part = Self {
            grid: self.grid.clone(),
            props: self.props.clone(),
            rows,
            dirty: true,
            source_xml: None,
            body_xml: None,
            source_markup: self.source_markup.clone(),
        };
        part.heal_orphan_continuations();
        part
    }
}

/// Whether a content control around rows holds some of rows `from ..= to` and
/// others as well.
pub(crate) fn control_crosses(rows: &Vector<TableRow>, from: usize, to: usize) -> bool {
    let torn = |a: usize, b: usize| a <= to && b >= from && !(from <= a && b <= to);
    let mut open: Vec<(u32, usize)> = Vec::new();
    for (r, around) in rows.iter().map(TableRow::envelope).enumerate() {
        let Some(around) = around else { continue };
        open.extend(around.before.iter().filter_map(|f| match f {
            BodyFragment::Open { id, open_xml, .. } if is_control(open_xml) => Some((*id, r)),
            _ => None,
        }));
        for f in &around.after {
            if let BodyFragment::Close { id } = f
                && let Some(k) = open.iter().rposition(|(o, _)| o == id)
                && torn(open.remove(k).1, r)
            {
                return true;
            }
        }
    }
    let last = rows.len().saturating_sub(1);
    open.iter().any(|(_, a)| torn(*a, last))
}

/// A block of a cell: row, cell, block.
type Place = (u32, u32, u32);

/// The text rows become.
#[derive(Default)]
struct Lines {
    blocks: Vec<Block>,
    /// Where each block went: which one of `blocks` it is in now, behind how
    /// many bytes. In order.
    places: Vec<(Place, (u32, u32))>,
}

impl Lines {
    fn of(
        doc: &DocumentTree,
        rows: &Vector<TableRow>,
        first_row: usize,
        separator: Option<char>,
    ) -> Result<Self, ConvertRefusal> {
        let mut out = Self::default();
        for (r, row) in rows.iter().enumerate() {
            let line = out.blocks.len();
            for (c, cell) in row.cells.iter().enumerate() {
                let mut blocks = cell.blocks.clone();
                /* A cell ends with a paragraph; one off a broken file may
                not. */
                if !matches!(blocks.last(), Some(Block::Paragraph(_))) {
                    blocks.push(Block::Paragraph(doc.new_paragraph()));
                }
                envelope::close_all(&mut blocks);
                let markup = cell.source_markup.as_deref();
                envelope::wrap(&mut blocks, markup.and_then(|m| m.body_xml.as_deref()));
                let place = ((first_row + r) as u32, c as u32);
                out.add_cell(place, blocks, separator.filter(|_| c > 0), doc)?;
            }
            envelope::close_all(&mut out.blocks[line..]);
            envelope::wrap(&mut out.blocks[line..], row.envelope());
        }
        envelope::close_all(&mut out.blocks);
        Ok(out)
    }

    /// `blocks` behind what is there, on the same line behind `separator`.
    fn add_cell(
        &mut self,
        (row, col): (u32, u32),
        blocks: Vec<Block>,
        separator: Option<char>,
        doc: &DocumentTree,
    ) -> Result<(), ConvertRefusal> {
        let (first, count) = (self.blocks.len(), blocks.len());
        self.blocks.extend(blocks);
        let mut joined = None;
        if let (Some(separator), Some(k)) = (separator, first.checked_sub(1))
            && let Some(mut head) = self.blocks[k].as_paragraph().cloned()
        {
            let end = head.text.len() as u32;
            head.insert_inheriting(end, separator.encode_utf8(&mut [0; 4]), &doc.char_styles);
            head.dirty = true;
            head.source_xml = None;
            if let Some(tail) = self.blocks[first].as_paragraph() {
                if envelope::control_edge_behind(&self.blocks, k) {
                    return Err(ConvertRefusal::Control);
                }
                joined = Some(head.text.len() as u32);
                head = head.concat(tail);
                self.blocks.remove(first);
            }
            self.blocks[k] = Block::Paragraph(head);
        }
        self.places.extend((0..count).map(|b| {
            let to = match joined {
                Some(shift) if b == 0 => (first - 1, shift),
                Some(_) => (first - 1 + b, 0),
                None => (first + b, 0),
            };
            ((row, col, b as u32), (to.0 as u32, to.1))
        }));
        Ok(())
    }

    fn place(&self, at: Place) -> Option<(u32, u32)> {
        let k = self.places.binary_search_by_key(&at, |(from, _)| *from);
        k.ok().map(|k| self.places[k].1)
    }
}

impl DocumentTree {
    /// Issue #920 — the paragraphs of `run` as a table of `columns` columns
    /// (module docs), made as Insert Table makes one; from right to left when
    /// the first of them is (`rtl`, as the layout resolves it).
    pub fn text_to_table(
        &self,
        run: &ParagraphRun,
        separator: TextSeparator,
        columns: u32,
        rtl: bool,
    ) -> Result<Converted, ConvertRefusal> {
        let flow = separator_char(separator)?.is_none();
        let paragraphs = self.run_paragraphs(run).map_err(ConvertRefusal::Run)?;
        if paragraphs.iter().any(|p| !p.mark_revisions.is_empty()) {
            return Err(ConvertRefusal::Tracked);
        }
        let fields: Vec<Vec<Field>> = paragraphs
            .iter()
            .map(|p| text_fields(p, separator))
            .collect();
        let cells = Cells::of(&fields, columns, flow).map_err(ConvertRefusal::Size)?;
        let mut lines = paragraphs.iter().zip(&fields);
        if lines.any(|(p, fields)| cuts_a_control(p, fields)) {
            return Err(ConvertRefusal::Control);
        }
        let torn = self.envelopes_over_cells(run, &paragraphs, &fields)?;
        let mut around = BodyPassthrough::default();

        let at = run.path(run.from);
        let seed = TableSeed::at(self, paragraphs[0], 0, rtl);
        let (styled, mut table, behind) = self.fresh_table(&at, columns, &seed);
        table.rows = vec![table.rows.remove(0); cells.rows as usize].into();
        for (n, (p, fields)) in paragraphs.iter().zip(&fields).enumerate() {
            let mut pieces = Vec::with_capacity(fields.len());
            cut(p, fields, 0, &self.char_styles, &mut pieces);
            for (k, mut piece) in pieces.into_iter().enumerate() {
                if !torn.is_empty() {
                    take_out(&mut piece, &torn, &mut around);
                }
                let (row, col) = cells.cell(n, k);
                table.rows[row as usize].cells[col as usize].blocks = vec![Block::Paragraph(piece)];
            }
        }
        table.body_xml = (!around.is_empty()).then(|| Box::new(around));
        let mut blocks = vec![Block::Table(table)];
        /* A table is followed by a paragraph (`insert_table_seeded`). */
        let next = self.block_at(&run.path(run.to + 1));
        if !matches!(next, Some(Block::Paragraph(_))) {
            blocks.push(Block::Paragraph(behind));
        }

        let in_cell = |row: u32, col: u32, offset: u32| {
            let mut path = at.clone();
            let steps = [PathStep::Cell { row, col }, PathStep::Block(0)];
            path.steps.extend(steps);
            LogicalPos::new(path, offset)
        };
        let moved = |pos: &LogicalPos| {
            let [PathStep::Block(n)] = pos.path.steps.strip_prefix(&run.container[..])? else {
                return None;
            };
            let n = n.checked_sub(run.from)? as usize;
            let fields = fields.get(n)?;
            let k = fields.partition_point(|f| f.0 <= pos.offset).max(1) - 1;
            let (from, to) = fields[k];
            let (row, col) = cells.cell(n, k);
            Some(in_cell(row, col, pos.offset.clamp(from, to) - from))
        };
        let removed = run.to - run.from + 1;
        let doc = styled
            .with_run_replaced(&run.container, run.from, removed, blocks, moved)
            .ok_or(ConvertRefusal::NoTable)?;
        let end = in_cell(cells.rows - 1, columns - 1, 0).path;
        Ok(Converted {
            start: in_cell(0, 0, 0),
            end: doc.end_position_of(&end),
            doc,
        })
    }

    /// The envelopes with an end on one of `paragraphs` that go around the
    /// table: not those around the text of one cell. A content control has to
    /// hold all of the paragraphs for that.
    fn envelopes_over_cells(
        &self,
        run: &ParagraphRun,
        paragraphs: &[&Paragraph],
        fields: &[Vec<Field>],
    ) -> Result<HashSet<u32>, ConvertRefusal> {
        let mut out = HashSet::new();
        let last = paragraphs.len() - 1;
        /* Each with the paragraph it begins on, and whether it is a control. */
        let mut open: Vec<(u32, usize, bool)> = Vec::new();
        for (n, p) in paragraphs.iter().enumerate() {
            let Some(around) = p.body_xml.as_deref() else {
                continue;
            };
            open.extend(around.before.iter().filter_map(|f| match f {
                BodyFragment::Open { id, open_xml, .. } => Some((*id, n, is_control(open_xml))),
                _ => None,
            }));
            for f in &around.after {
                let BodyFragment::Close { id } = f else {
                    continue;
                };
                let found = open.iter().rposition(|(o, ..)| o == id);
                let begun = found.map(|k| open.remove(k));
                if begun.is_some_and(|(_, begin, _)| begin == n && fields[n].len() == 1) {
                    continue;
                }
                let holds_all = n == last && begun.is_none_or(|(_, begin, _)| begin == 0);
                let control = || match begun {
                    Some((.., control)) => control,
                    /* It begins in front of them. */
                    None => self
                        .blocks_around(&run.path(run.from + n as u32))
                        .is_some_and(|(blocks, k)| blocks.is_control_open_at(k, *id)),
                };
                if !holds_all && control() {
                    return Err(ConvertRefusal::Control);
                }
                out.insert(*id);
            }
        }
        for (id, begin, control) in open {
            if control && begin > 0 {
                return Err(ConvertRefusal::Control);
            }
            out.insert(id);
        }
        Ok(out)
    }

    /// Issue #920 — rows `from ..= to` of the table at `path` as text (module
    /// docs).
    pub fn table_to_text(
        &self,
        path: &BlockPath,
        (from, to): (u32, u32),
        separator: TextSeparator,
    ) -> Result<Converted, ConvertRefusal> {
        let separator = separator_char(separator)?;
        let table = self.table_at_path(path).ok_or(ConvertRefusal::NoTable)?;
        let Some((PathStep::Block(at), container)) = path.steps.split_last() else {
            return Err(ConvertRefusal::NoTable);
        };
        let last = table.rows.len().checked_sub(1);
        let last = last.ok_or(ConvertRefusal::NoTable)?;
        let (from, to) = (from.min(to) as usize, (from.max(to) as usize).min(last));
        if from > to {
            return Err(ConvertRefusal::NoTable);
        }
        let rows = table.rows.part(from..to + 1);
        let tracked = |row: &TableRow| {
            let mut paragraphs = row.cells.iter().flat_map(|c| &c.blocks);
            !row.props.revisions.is_empty()
                || paragraphs.any(|b| {
                    b.as_paragraph()
                        .is_some_and(|p| !p.mark_revisions.is_empty())
                })
        };
        if rows.iter().any(tracked) {
            return Err(ConvertRefusal::Tracked);
        }
        if control_crosses(&table.rows, from, to) {
            return Err(ConvertRefusal::Control);
        }
        let mut lines = Lines::of(self, &rows, from, separator)?;
        if lines.blocks.is_empty() {
            /* Rows without a cell. */
            lines.blocks.push(Block::Paragraph(self.new_paragraph()));
        }
        let text = lines.blocks.len() as u32;
        let mut blocks = Vec::with_capacity(lines.blocks.len() + 2);
        if from > 0 {
            blocks.push(Block::Table(table.with_rows(table.rows.part(0..from))));
        }
        let begin = at + blocks.len() as u32;
        blocks.append(&mut lines.blocks);
        if to < last {
            let rest = table.with_rows(table.rows.part(to + 1..last + 1));
            /* The place of a table beside the text is the first part's (#1391). */
            blocks.push(Block::Table(match from > 0 {
                true => rest.into_flow(),
                false => rest,
            }));
        }
        envelope::wrap(&mut blocks, table.body_xml.as_deref());

        let block = |n: u32| {
            let mut steps = container.to_vec();
            steps.push(PathStep::Block(n));
            BlockPath { steps }
        };
        let moved = |pos: &LogicalPos| {
            let [PathStep::Cell { row, col }, PathStep::Block(b), rest @ ..] =
                pos.path.steps.strip_prefix(&path.steps[..])?
            else {
                return None;
            };
            let mut out = pos.clone();
            let row_now = *row as usize;
            if row_now < from {
                return Some(out);
            }
            if row_now > to {
                out.path.steps[path.steps.len() - 1] = PathStep::Block(begin + text);
                out.path.steps[path.steps.len()] = PathStep::Cell {
                    row: (row_now - to - 1) as u32,
                    col: *col,
                };
                return Some(out);
            }
            let (n, shift) = lines.place((*row, *col, *b))?;
            out.path = block(begin + n);
            out.path.steps.extend_from_slice(rest);
            if rest.is_empty() {
                out.offset += shift;
            }
            Some(out)
        };
        let doc = self
            .with_run_replaced(container, *at, 1, blocks, moved)
            .ok_or(ConvertRefusal::NoTable)?;
        let start = doc.first_position_in(&block(begin));
        let end = doc.last_position_in(&block(begin + text - 1));
        Ok(Converted {
            start: start.unwrap_or_else(|| LogicalPos::new(block(begin), 0)),
            end: end.unwrap_or_else(|| LogicalPos::new(block(begin + text - 1), 0)),
            doc,
        })
    }

    /// `blocks` instead of the `removed` ones at `at` of `container`, with
    /// the envelopes around those on them already. `moved` says where a
    /// position in one of those is now; the ends of comments follow it.
    pub(crate) fn with_run_replaced(
        &self,
        container: &[PathStep],
        at: u32,
        removed: u32,
        blocks: Vec<Block>,
        moved: impl Fn(&LogicalPos) -> Option<LogicalPos>,
    ) -> Option<Self> {
        let (from, count) = (at as usize, blocks.len() as u32);
        let mut list = self.blocks.clone();
        if container.is_empty() {
            for _ in 0..removed {
                list.remove(from);
            }
            for (k, block) in blocks.into_iter().enumerate() {
                list.insert(from + k, block);
            }
        } else {
            mutate_cell_blocks_in_top(&mut list, container, |cell| {
                cell.splice(from..from + removed as usize, blocks);
            })?;
        }
        let mut out = self.with_blocks(list);
        out.remap_block_splice(container, at, removed, count);
        for (now, was) in out.comment_ranges.iter_mut().zip(&self.comment_ranges) {
            if let Some(start) = moved(&was.start) {
                now.start = start;
            }
            if let Some(end) = moved(&was.end) {
                now.end = end;
            }
        }
        Some(out.with_list_markers_refreshed())
    }
}
