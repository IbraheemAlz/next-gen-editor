//! `<w:tbl>` parser (Phase 5 PR 2).
//!
//! Takes the raw `<w:tbl>...</w:tbl>` byte slice the document parser
//! captured for the passthrough optimisation and walks it into
//! `(Vec<i32> grid, TableProperties props, Vec<TableRow> rows)`.
//! Nested tables inside cells recurse through `parse_table_bytes`
//! again — straightforward because each `<w:tbl>` is a complete
//! well-formed XML fragment in the captured slice.
//!
//! The engine model treats `Table.dirty = false` + `source_xml = Some`
//! as the canonical state. Round-trip writes from `source_xml` verbatim
//! (Phase 3 passthrough); the parsed `rows` exist only so layout +
//! render can paint correctly, never for write-back at PR 2.

use crate::error::{DocxError, DocxWarning};
use crate::parts::document::{
    BlockPlace, CommentEvent, MoveRanges, misplaced_block, parse_cell_xml_with_events,
};
use crate::parts::omml;
use crate::parts::row_exceptions::{read_bagged_view, read_row_exceptions};
use crate::parts::styles::set_border_edge;
use crate::schema::block_envelope::{BlockEnvelopes, PassthroughSlot, is_envelope_part};
use crate::schema::ct_ppr::parse_jc;
use crate::schema::ct_rpr::{attr_val, parse_hex_color, toggle_on};
use crate::schema::ct_shd::read_shd;
use crate::schema::ct_tbl;
use crate::schema::grab_bag::{
    NamespaceScope, bound_by_root, capture_subtree, slice_element, slice_fragment, stash,
};
use crate::schema::mce;
use crate::schema::measure::{MeasureSpec, SIGNED_TWIPS, TWIPS, attr_measure_twips};
use crate::schema::source_markup::raw_attrs;
use engine::{
    Block, BorderStroke, BorderStyle, CellBorders, CellMargins, CellProperties, CellSourceMarkup,
    CellWidth, GrabBag, RowHeight, RowProperties, RowSourceMarkup, SourceElement, Table, TableCell,
    TableProperties, TableRow, TableSourceMarkup, VMergeRole, VerticalAlign,
};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

/// Issue #111 — deepest `<w:tbl>` nesting the typed model follows. The
/// outermost table is depth 0; a table nested at this depth or deeper is
/// kept as an opaque passthrough block (`source_xml` preserved verbatim,
/// `rows` empty) and reported through [`DocxWarning::TableNestingTooDeep`]
/// instead of recursing. Each level costs one `parse_table_bytes_at` frame
/// plus one copy of the remaining subtree, so the bound caps both stack
/// depth and the O(depth × size) re-parse — Apache POI's
/// `deep-table-cell.docx` (5000 levels, 1.2 MB) overflowed the native
/// stack after ~15 s of CPU without it. Word itself tolerates only a
/// handful of levels; 64 is far beyond any document authored by a human.
/// Issue #378 — the model's one bound, `engine::MAX_TABLE_NESTING`: a
/// table at this depth sits that many cells deep and has no rows, so no
/// typed block of a read document sits deeper than the bound every other
/// door (restore, paste, `InsertTable`) keeps.
pub const MAX_TABLE_NESTING_DEPTH: u32 = engine::MAX_TABLE_NESTING;

/// Issue #84 — the grab-bag slot an unmodeled child of `parent`
/// (`w:tblPr` / `w:trPr` / `w:tcPr`) belongs to. `None` when the row /
/// cell it would attach to is not open (malformed nesting).
fn bag_for<'a>(
    parent: &[u8],
    props: &'a mut TableProperties,
    cur_row: &'a mut Option<TableRow>,
    cur_cell: &'a mut Option<TableCell>,
) -> Option<&'a mut Option<Box<GrabBag>>> {
    match parent {
        b"w:tblPr" => Some(&mut props.grab_bag),
        b"w:trPr" => cur_row.as_mut().map(|r| &mut r.props.grab_bag),
        b"w:tcPr" => cur_cell.as_mut().map(|c| &mut c.props.grab_bag),
        _ => None,
    }
}

/// Parse a `<w:tbl>...</w:tbl>` byte slice. Always starts with a
/// `<w:tbl>` opening tag; depth bookkeeping handles nested tables
/// inside cell content (each nested `<w:tbl>` produces a recursive
/// `parse_table_bytes` call when we hit the `<w:tc>` close).
///
/// `ns` is the enclosing part's root namespace scope (issue #84): the
/// slice has no root of its own, so foreign-prefixed grab-bag fragments
/// re-bind from the part that contained the table.
///
/// Non-fatal degradations (the [`MAX_TABLE_NESTING_DEPTH`] cap) are
/// discarded here; [`parse_table_bytes_with_warnings`] surfaces them.
pub fn parse_table_bytes(
    xml: &[u8],
    resolver: &crate::style_resolver::StyleResolver<'_>,
    ns: &NamespaceScope,
) -> Result<(Vec<i32>, TableProperties, Vec<TableRow>), DocxError> {
    let mut warnings = Vec::new();
    let t = parse_table_bytes_at(
        xml,
        resolver,
        ns,
        0,
        0,
        &mut warnings,
        &mut CommentSink::default(),
    )?;
    Ok((t.grid, t.props, t.rows))
}

/// One parsed `<w:tbl>`: the typed model plus (issue #248) the source
/// markup a regenerated table re-emits.
#[derive(Debug, Default)]
pub struct ParsedTable {
    pub grid: Vec<i32>,
    pub props: TableProperties,
    pub rows: Vec<TableRow>,
    pub source_markup: Option<Box<TableSourceMarkup>>,
}

impl ParsedTable {
    /// The clean `Block::Table` for these parsed parts and their source
    /// bytes.
    pub fn into_table(
        self,
        source_xml: Option<Vec<u8>>,
        body_xml: Option<Box<engine::BodyPassthrough>>,
    ) -> Table {
        Table {
            grid: self.grid,
            props: self.props,
            rows: self.rows.into(),
            dirty: false,
            source_xml,
            body_xml,
            source_markup: self.source_markup,
        }
    }
}

/// [`parse_table_bytes`] with the table's source markup (issue #248),
/// appending every non-fatal reader diagnostic to `warnings`.
pub fn parse_table_bytes_with_warnings(
    xml: &[u8],
    resolver: &crate::style_resolver::StyleResolver<'_>,
    ns: &NamespaceScope,
    warnings: &mut Vec<DocxWarning>,
) -> Result<ParsedTable, DocxError> {
    parse_table_bytes_at(
        xml,
        resolver,
        ns,
        0,
        0,
        warnings,
        &mut CommentSink::default(),
    )
}

/// Issue #284 — [`parse_table_bytes_with_warnings`], appending every
/// comment anchor piece inside the table (cell paragraphs, nested tables,
/// markers between cell blocks) to `sink`, in document order, with its
/// full path (`sink`'s prefix — the table's own path — first).
///
/// Issue #564 — `base` is where `xml` starts in the part (the walk's byte
/// space), so the offset a block-placement refusal names is part-relative.
pub(crate) fn parse_table_bytes_with_events(
    xml: &[u8],
    resolver: &crate::style_resolver::StyleResolver<'_>,
    ns: &NamespaceScope,
    base: usize,
    warnings: &mut Vec<DocxWarning>,
    sink: &mut CommentSink,
) -> Result<ParsedTable, DocxError> {
    parse_table_bytes_at(xml, resolver, ns, 0, base, warnings, sink)
}

/// Issue #284 — where a table walk records comment anchor pieces: the
/// pieces so far plus the path prefix of the table being walked (the
/// outer table's path, then each nested table's `Cell` + `Block` steps).
/// Its bookkeeping stays out of line — the walk's frame recurses once
/// per nesting level.
#[derive(Debug, Default)]
pub(crate) struct CommentSink {
    pub events: Vec<CommentEvent>,
    /// Issue #1312 — the move ranges open where the walk is: their marks may
    /// stand in front of the table, between its rows, cells and paragraphs, or
    /// in a paragraph.
    pub moves: MoveRanges,
    prefix: Vec<engine::PathStep>,
}

impl CommentSink {
    /// A sink for a table at `path`, with `moves` open in front of it.
    pub(crate) fn rooted(path: Vec<engine::PathStep>, moves: MoveRanges) -> Self {
        Self {
            events: Vec::new(),
            moves,
            prefix: path,
        }
    }

    /// `local` (a path in the table whose prefix is `base` steps long) as
    /// a full path.
    fn path(&mut self, base: usize, local: [engine::PathStep; 2]) -> engine::BlockPath {
        self.prefix.truncate(base);
        let mut steps = self.prefix.clone();
        steps.extend(local);
        engine::BlockPath { steps }
    }

    /// The pieces of a re-parsed cell paragraph (paths `top(0)`) at
    /// `local`, its path in the table being walked.
    #[inline(never)]
    fn paragraph(&mut self, found: Vec<CommentEvent>, base: usize, local: [engine::PathStep; 2]) {
        let path = self.path(base, local);
        self.events
            .extend(found.into_iter().map(|e| e.under_block(&path.steps)));
    }

    /// The sink for a nested table at `local` in the table being walked
    /// (no matching "leave": every use truncates back to its own base).
    #[inline(never)]
    fn enter(&mut self, base: usize, local: [engine::PathStep; 2]) -> &mut Self {
        self.prefix.truncate(base);
        self.prefix.extend(local);
        self
    }

    /// A `<w:commentRangeStart/>` / `<w:commentRangeEnd/>` between two
    /// cell blocks, cells or rows marks offset 0 of whatever follows (the
    /// body parser's block-level rule); one of a move opens or closes its
    /// range.
    #[inline(never)]
    fn block_level_marker(
        &mut self,
        base: usize,
        e: &BytesStart,
        rows: &[TableRow],
        cur_row: &Option<TableRow>,
        cur_cell: Option<&TableCell>,
    ) {
        self.moves.note(e);
        let kind = match e.name().as_ref() {
            b"w:commentRangeStart" => engine::CommentAnchorKind::RangeStart,
            b"w:commentRangeEnd" => engine::CommentAnchorKind::RangeEnd,
            _ => return,
        };
        let Some(id) = attr_val(e, b"w:id").and_then(|v| v.trim().parse().ok()) else {
            return;
        };
        let path = self.path(base, cell_block_at(rows, cur_row, cur_cell));
        self.events.push(CommentEvent {
            kind,
            id,
            pos: engine::LogicalPos::new(path, 0),
        });
    }
}

/// Issue #248 — a table property element (`<w:tblPr>`, `<w:tblGrid>`,
/// `<w:trPr>`, `<w:tcPr>`) the walk is inside: where it started and what
/// the source wrote before it.
struct OpenElement {
    start: usize,
    lead: Vec<u8>,
}

impl OpenElement {
    fn new(xml: &[u8], lead_from: usize, start: usize) -> Self {
        Self {
            start,
            lead: xml.get(lead_from..start).unwrap_or_default().to_vec(),
        }
    }

    /// The element ended at `end`: its captured bytes, when the slice is
    /// the element (shape-checked) and root-bound — else `None` (the
    /// element then always regenerates).
    fn finish<T: Default>(
        self,
        xml: &[u8],
        end: usize,
        qname: &[u8],
        ns: &NamespaceScope,
    ) -> Option<SourceElement<T>> {
        let bytes = slice_element(xml, self.start, end, qname)?;
        (bound_by_root(&bytes, ns) && bound_by_root(&self.lead, ns)).then(|| SourceElement {
            lead: self.lead,
            xml: bytes,
            model: T::default(),
        })
    }
}

/// Where in a table something stands: among the blocks of a cell, the cells
/// of a row or the rows. Each has its `BlockEnvelopes` tracker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableLevel {
    Cell,
    Row,
    Table,
}

/// The tracker of `level`, of the walk's `[cell, row, table]`.
fn env_at(level: TableLevel, envs: [&mut BlockEnvelopes; 3]) -> &mut BlockEnvelopes {
    let [cell, row, table] = envs;
    match level {
        TableLevel::Cell => cell,
        TableLevel::Row => row,
        TableLevel::Table => table,
    }
}

/// An element around rows, cells or the blocks of a cell: they are read, and
/// it stays around them as an envelope.
struct Wrapper {
    level: TableLevel,
    /// Issue #351 — an `mc:AlternateContent`: its start tag, and whether a
    /// branch was taken.
    alt: Option<(BytesStart<'static>, bool)>,
    /// The element stack's depth at its start.
    depth: usize,
}

/// Whether `e`, a branch of the `mc:AlternateContent` last in `wrappers`, is
/// the one to read.
fn takes_branch(wrappers: &mut [Wrapper], e: &BytesStart<'_>) -> bool {
    let alt = wrappers.last_mut().and_then(|w| w.alt.as_mut());
    alt.is_some_and(|(tag, taken)| {
        let take = !*taken
            && (e.name().as_ref() == b"mc:Fallback" || mce::choice_selectable(Some(tag), e));
        *taken |= take;
        take
    })
}

/// What the walk reads where rows, cells or the blocks of a cell may stand.
/// Any other element there is a [`Wrapper`]: a content control, custom XML, an
/// `mc:AlternateContent`, or one nobody knows (issue #290).
fn is_read(qname: &[u8]) -> bool {
    is_envelope_part(qname)
        || matches!(
            qname,
            b"w:tbl"
                | b"w:tblPr"
                | b"w:tblGrid"
                | b"w:tr"
                | b"w:trPr"
                | b"w:tblPrEx"
                | b"w:tc"
                | b"w:tcPr"
                | b"w:p"
        )
}

/// The recursive worker behind [`parse_table_bytes`]. `depth` is this
/// table's nesting level (outermost = 0); nested tables recurse at
/// `depth + 1` until [`MAX_TABLE_NESTING_DEPTH`], where the walk stops
/// and preserves the subtree opaquely.
///
/// Issue #248 — besides the typed rows the walk records the source markup
/// a regenerated table re-emits: the `<w:tbl>` / `<w:tr>` / `<w:tc>`
/// attributes, the `<w:tblPr>` / `<w:tblGrid>` / `<w:tblPrEx>` /
/// `<w:trPr>` / `<w:tcPr>` bytes with the whitespace before each, and —
/// through one [`BlockEnvelopes`] tracker per level (rows of the table,
/// cells of the current row, blocks of the current cell) — everything
/// between rows and between cells: whitespace, range markers, elements the
/// walk does not know and the wrappers around rows or cells.
fn parse_table_bytes_at(
    xml: &[u8],
    resolver: &crate::style_resolver::StyleResolver<'_>,
    ns: &NamespaceScope,
    depth: u32,
    base: usize,
    warnings: &mut Vec<DocxWarning>,
    sink: &mut CommentSink,
) -> Result<ParsedTable, DocxError> {
    /* Issue #284 — this table's path prefix in `sink` (a nested walk
    extends it; every use here truncates back to it first). Issue #564 —
    `base` is where `xml` starts in the part: every offset a refusal names
    is `base` + a position in `xml`. */
    let sink_base = sink.prefix.len();
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();

    let mut grid: Vec<i32> = Vec::new();
    let mut props = TableProperties::default();
    let mut rows: Vec<TableRow> = Vec::new();
    let mut markup = TableSourceMarkup::default();

    /* Element stack — `Vec<Vec<u8>>` keyed by element name. We push
    on Start, pop on End. Lets us decide context without juggling
    quick-xml's borrowed-event lifetimes. */
    let mut stack: Vec<Vec<u8>> = Vec::new();

    /* Current row + cell scratch. */
    let mut cur_row: Option<TableRow> = None;
    let mut cur_cell: Option<TableCell> = None;
    let mut cell_told = CellWarnings::new();
    /* When we hit a `<w:p>` inside a cell, capture its source bytes the
    same way `parts::document` does; on `</w:p>` push a `Block::Paragraph`
    onto the cell with `source_xml` populated for the writer's
    passthrough. */
    let mut p_start_byte: Option<usize> = None;
    /* When we hit a nested `<w:tbl>` inside a cell, capture its source
    bytes; on the outermost `</w:tbl>` recurse via `parse_table_bytes`
    to build the nested `Block::Table`. We track depth so deeper nested
    `<w:tbl>`s don't trigger spurious flushes. */
    let mut nested_tbl_depth: u32 = 0;
    let mut nested_tbl_start: Option<usize> = None;

    let mut prev_pos: usize = 0;
    let mut in_table = false;
    /* Issue #120 — block-level passthrough inside the CURRENT cell (a
    `<w:sdt>` around cell paragraphs, bookmarks / whitespace between
    them); one tracker per `<w:tc>`, drained into the cell's blocks. */
    let mut cell_env = BlockEnvelopes::new();
    /* Issue #248 — the same tracker one level up (between the cells of
    the current row) and two levels up (between the rows of the table). */
    let mut row_env = BlockEnvelopes::new();
    let mut tc_env = BlockEnvelopes::new();
    /* Issue #248 — end of the last property child of the table / current
    row (the start of the next one's `lead`), end of the `<w:tc>` start
    tag, and the property element currently open at each level. */
    let mut tbl_child_end: usize = 0;
    let mut row_child_end: usize = 0;
    let mut cell_open_end: usize = 0;
    let mut open_tbl_pr: Option<OpenElement> = None;
    let mut open_grid: Option<OpenElement> = None;
    let mut open_tr_pr: Option<OpenElement> = None;
    let mut open_tc_pr: Option<OpenElement> = None;
    let mut wrappers: Vec<Wrapper> = Vec::new();

    loop {
        let event = reader.read_event_into(&mut buf)?;
        let end_pos = reader.buffer_position() as usize;
        /* Structural levels of the walk (issue #248). */
        let table_level = in_table && nested_tbl_depth == 0 && cur_row.is_none();
        let row_level = nested_tbl_depth == 0 && cur_row.is_some() && cur_cell.is_none();
        let at_cell_level = nested_tbl_depth == 0 && cur_cell.is_some() && p_start_byte.is_none();
        let parent: &[u8] = stack.last().map(Vec::as_slice).unwrap_or(b"");
        let wrapper = wrappers.last().filter(|w| w.depth + 1 == stack.len());
        let in_alt = wrapper.is_some_and(|w| w.alt.is_some());
        let wrapper_ends = wrapper.is_some();
        /* Where a row, a cell or a block may stand here: not in a property
        element, nor beside the branches of an `mc:AlternateContent`. */
        let holds = matches!(
            parent,
            b"w:tbl" | b"w:tr" | b"w:tc" | b"w:sdtContent" | b"mc:Choice" | b"mc:Fallback"
        );
        let level = match (at_cell_level, row_level, table_level) {
            _ if !holds && (in_alt || !wrapper_ends) => None,
            (true, ..) => Some(TableLevel::Cell),
            (_, true, _) => Some(TableLevel::Row),
            (.., true) => Some(TableLevel::Table),
            _ => None,
        };
        /* What stands between two rows, cells or blocks and is no element. */
        let between = matches!(
            event,
            Event::Text(_) | Event::CData(_) | Event::Comment(_) | Event::PI(_)
        );
        match event {
            Event::Start(e) => {
                let name = e.name().as_ref().to_owned();
                /* Issue #564 — the ONE block-placement rule
                (`parts::document::misplaced_block`, #536 / #530) for this
                table's own blocks and, issue #620, its rows and cells; a
                nested table is walked, and held to it, by its own
                recursion. */
                if nested_tbl_depth == 0 && in_table {
                    refuse_misplaced(
                        &name,
                        base + prev_pos,
                        OpenParts {
                            cell: cur_cell.is_some(),
                            paragraph: p_start_byte.is_some(),
                            cell_props: open_tc_pr.is_some(),
                            row: cur_row.is_some(),
                            row_props: open_tr_pr.is_some(),
                            table_props: open_tbl_pr.is_some() || open_grid.is_some(),
                        },
                    )?;
                }
                match name.as_slice() {
                    /* Issue #351 — inside a cell paragraph a drawing, an
                    `mc:AlternateContent` or a text-box story is the
                    paragraph parser's business (`parse_cell_paragraph`):
                    skip it whole, so neither branch of an AlternateContent
                    nor a text box's own `<w:p>` / `<w:tbl>` is taken for a
                    cell block. */
                    b"w:drawing"
                    | b"mc:AlternateContent"
                    | b"w:pict"
                    | b"w:object"
                    | b"w:txbxContent"
                        if nested_tbl_depth == 0 && p_start_byte.is_some() =>
                    {
                        let _ = capture_subtree(xml, prev_pos, &mut reader, &e)?;
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    b"w:tbl" if !in_table => {
                        in_table = true;
                        markup.attrs = raw_attrs(&e, ns);
                        tbl_child_end = end_pos;
                    }
                    b"w:tbl" if cur_cell.is_some() => {
                        /* Nested table inside a cell. */
                        if nested_tbl_depth == 0 {
                            nested_tbl_start = Some(prev_pos);
                            cell_env.note_block_start(prev_pos);
                        }
                        nested_tbl_depth += 1;
                    }
                    /* Issue #248 — the table's own property elements: the
                    whitespace before each is its `lead` (so it is no row
                    passthrough). */
                    b"w:tblPr" if table_level && parent == b"w:tbl" => {
                        open_tbl_pr = Some(OpenElement::new(xml, tbl_child_end, prev_pos));
                        row_env = BlockEnvelopes::new();
                    }
                    b"w:tblGrid" if table_level && parent == b"w:tbl" => {
                        open_grid = Some(OpenElement::new(xml, tbl_child_end, prev_pos));
                        row_env = BlockEnvelopes::new();
                    }
                    /* The grid's revision history is no live grid: its
                    `<w:gridCol>`s must not append columns (the bytes ride
                    the verified `<w:tblGrid>` capture). */
                    b"w:tblGridChange" if nested_tbl_depth == 0 && parent == b"w:tblGrid" => {
                        let _ = capture_subtree(xml, prev_pos, &mut reader, &e)?;
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    b"w:tr" if nested_tbl_depth == 0 => {
                        row_env.note_block_start(prev_pos);
                        cur_row = Some(TableRow {
                            source_markup: Some(Box::new(RowSourceMarkup {
                                attrs: raw_attrs(&e, ns),
                                ..Default::default()
                            })),
                            ..TableRow::default()
                        });
                        row_child_end = end_pos;
                        tc_env = BlockEnvelopes::new();
                    }
                    /* Issue #103 — row-level table property exceptions,
                    captured whole: nothing inside is a property of the
                    table. */
                    b"w:tblPrEx" if row_level && parent == b"w:tr" => {
                        let lead_from = row_child_end;
                        let frag = capture_subtree(xml, prev_pos, &mut reader, &e)?;
                        let end = reader.buffer_position() as usize;
                        record_tbl_pr_ex(xml, lead_from, prev_pos, frag, ns, &mut cur_row);
                        row_child_end = end;
                        tc_env = BlockEnvelopes::new();
                        prev_pos = end;
                        buf.clear();
                        continue;
                    }
                    b"w:trPr" if row_level && parent == b"w:tr" => {
                        open_tr_pr = Some(OpenElement::new(xml, row_child_end, prev_pos));
                        tc_env = BlockEnvelopes::new();
                    }
                    b"w:tc" if nested_tbl_depth == 0 => {
                        tc_env.note_block_start(prev_pos);
                        cur_cell = Some(TableCell {
                            source_markup: Some(Box::new(CellSourceMarkup {
                                attrs: raw_attrs(&e, ns),
                                ..Default::default()
                            })),
                            ..TableCell::default()
                        });
                        cell_open_end = end_pos;
                        cell_env = BlockEnvelopes::new();
                    }
                    b"w:tcPr" if at_cell_level && parent == b"w:tc" => {
                        open_tc_pr = Some(OpenElement::new(xml, cell_open_end, prev_pos));
                        cell_env = BlockEnvelopes::new();
                    }
                    b"w:p" if nested_tbl_depth == 0 && cur_cell.is_some() => {
                        p_start_byte = Some(prev_pos);
                        cell_env.note_block_start(prev_pos);
                    }
                    /* Issue #290 — what the root says to ignore (as in the
                    body, #351) and a formula between two blocks: kept, and
                    nothing in it is read. */
                    n if level.is_some() && (ns.ignores_element(n) || omml::is_formula(n)) => {
                        let frag = capture_subtree(xml, prev_pos, &mut reader, &e)?;
                        if let (Some(level), Some(frag)) = (level, frag) {
                            env_at(level, [&mut cell_env, &mut tc_env, &mut row_env])
                                .push_verbatim(frag);
                        }
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    /* Issues #120 / #248 / #290 — an element around cell
                    blocks, cells or rows. Issue #351 — of an
                    `mc:AlternateContent` the branch a consumer selects is
                    read (its other branches ride the opener / closer bytes),
                    so a cell's text is not read once per branch. */
                    n if level.is_some() && !is_read(n) => {
                        let level = level.unwrap_or(TableLevel::Table);
                        let held = match level {
                            TableLevel::Cell => cur_cell.as_ref().map(|c| c.blocks.len()),
                            TableLevel::Row => cur_row.as_ref().map(|r| r.cells.len()),
                            TableLevel::Table => Some(rows.len()),
                        };
                        let env = env_at(level, [&mut cell_env, &mut tc_env, &mut row_env]);
                        env.open_container(prev_pos);
                        env.set_blocks_at_open(held.unwrap_or_default());
                        let alt = n == b"mc:AlternateContent";
                        wrappers.push(Wrapper {
                            level,
                            alt: alt.then(|| (e.clone().into_owned(), false)),
                            depth: stack.len(),
                        });
                    }
                    b"mc:Choice" | b"mc:Fallback" if in_alt && !takes_branch(&mut wrappers, &e) => {
                        let _ = capture_subtree(xml, prev_pos, &mut reader, &e)?;
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    b"w:sdtPr" | b"w:sdtEndPr" | b"w:customXmlPr"
                        if (at_cell_level && cell_env.in_container())
                            || (row_level && tc_env.in_container())
                            || (table_level && row_env.in_container()) =>
                    {
                        /* Property children of a container: never live
                        properties, always inside the envelope bytes. */
                        let _ = capture_subtree(xml, prev_pos, &mut reader, &e)?;
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    _ => {}
                }
                /* Issue #84 — an unmodeled child of `<w:tblPr>` / `<w:trPr>`
                / `<w:tcPr>` (`<w:tblpPr>`, `<w:trPrChange>`, …): capture
                the whole subtree into the owning grab bag and skip it, so
                nothing inside is mistaken for a live property. */
                if nested_tbl_depth == 0
                    && let Some(parent) = stack.last()
                    && ct_tbl::child_is_modeled(parent, &name) == Some(false)
                {
                    /* Issue #356 — `<w:tblLook>` / the band sizes: bagged,
                    plus a read-only typed view for the style resolver. */
                    read_bagged_view(parent, &name, &e, &mut props, &mut cur_row);
                    if let Some(frag) = capture_subtree(xml, prev_pos, &mut reader, &e)?
                        && let Some(slot) = bag_for(parent, &mut props, &mut cur_row, &mut cur_cell)
                    {
                        stash(slot, frag, ns);
                    }
                    prev_pos = reader.buffer_position() as usize;
                    buf.clear();
                    continue;
                }
                if nested_tbl_depth == 0 {
                    handle_property_start(
                        &name,
                        &e,
                        &mut grid,
                        &mut props,
                        &mut cur_row,
                        &mut cur_cell,
                        &stack,
                    );
                }
                stack.push(name);
            }
            Event::Empty(e) => {
                let name = e.name().as_ref().to_owned();
                /* Issue #564 — a self-closing paragraph obeys the same rule. */
                if nested_tbl_depth == 0 && name.as_slice() == b"w:p" {
                    refuse_misplaced(
                        &name,
                        base + prev_pos,
                        OpenParts {
                            cell: cur_cell.is_some(),
                            paragraph: p_start_byte.is_some(),
                            cell_props: open_tc_pr.is_some(),
                            ..OpenParts::default()
                        },
                    )?;
                }
                if at_cell_level && name.as_slice() == b"w:p" {
                    /* Issue #120 — a self-closing `<w:p …/>` cell paragraph
                    (Word writes one for every empty cell): one `Empty`
                    event, so the Start / End arms never see it. Same
                    block as `<w:p></w:p>`, through the body parser. */
                    cell_env.note_block_start(prev_pos);
                    if let Some(raw) = slice_element(xml, prev_pos, end_pos, b"w:p")
                        && let Some(cell) = cur_cell.as_mut()
                    {
                        let place = CellParaPlace {
                            sink_base,
                            at: cell_block_at(&rows, &cur_row, Some(cell)),
                            at_byte: base + prev_pos,
                        };
                        push_cell_paragraph(
                            cell,
                            &mut cell_told,
                            &mut cell_env,
                            &raw,
                            resolver,
                            ns,
                            sink,
                            place,
                        )?;
                        cell_env.note_block_end(end_pos);
                    }
                    prev_pos = end_pos;
                    buf.clear();
                    continue;
                }
                /* Issue #248 — self-closing property elements of the
                table / row / cell (`<w:tblPr/>`, `<w:tcPr/>`, …). */
                match name.as_slice() {
                    b"w:tblPr" if table_level && parent == b"w:tbl" => {
                        markup.tbl_pr = OpenElement::new(xml, tbl_child_end, prev_pos)
                            .finish(xml, end_pos, &name, ns);
                        tbl_child_end = end_pos;
                        row_env = BlockEnvelopes::new();
                    }
                    b"w:tblGrid" if table_level && parent == b"w:tbl" => {
                        markup.grid = OpenElement::new(xml, tbl_child_end, prev_pos)
                            .finish(xml, end_pos, &name, ns);
                        tbl_child_end = end_pos;
                        row_env = BlockEnvelopes::new();
                    }
                    b"w:tblPrEx" if row_level && parent == b"w:tr" => {
                        let frag = slice_fragment(xml, prev_pos, end_pos);
                        record_tbl_pr_ex(xml, row_child_end, prev_pos, frag, ns, &mut cur_row);
                        row_child_end = end_pos;
                        tc_env = BlockEnvelopes::new();
                    }
                    b"w:trPr" if row_level && parent == b"w:tr" => {
                        let el = OpenElement::new(xml, row_child_end, prev_pos)
                            .finish(xml, end_pos, &name, ns);
                        if let Some(m) = cur_row.as_mut().and_then(|r| r.source_markup.as_mut()) {
                            m.tr_pr = el;
                        }
                        row_child_end = end_pos;
                        tc_env = BlockEnvelopes::new();
                    }
                    b"w:tcPr" if at_cell_level && parent == b"w:tc" => {
                        let el = OpenElement::new(xml, cell_open_end, prev_pos)
                            .finish(xml, end_pos, &name, ns);
                        if let Some(m) = cur_cell.as_mut().and_then(|c| c.source_markup.as_mut()) {
                            m.tc_pr = el;
                        }
                        cell_env = BlockEnvelopes::new();
                    }
                    _ => {}
                }
                /* Issue #284 — a comment range marker between two cell
                blocks (or cells, or rows): an anchor at offset 0 of what
                follows, its bytes kept like any other block-level marker. */
                if at_cell_level || row_level || table_level {
                    sink.block_level_marker(sink_base, &e, &rows, &cur_row, cur_cell.as_ref());
                }
                if in_alt && matches!(name.as_slice(), b"mc:Choice" | b"mc:Fallback") {
                    takes_branch(&mut wrappers, &e);
                }
                /* Issue #120 — a marker between two cell blocks; issue #248 —
                between two cells of a row, or two rows; issue #290 — whatever
                else stands there, a row or a cell with nothing in it too. */
                if let Some(level) = level
                    && (!is_read(&name) || matches!(name.as_slice(), b"w:tbl" | b"w:tr" | b"w:tc"))
                {
                    if let Some(frag) = slice_fragment(xml, prev_pos, end_pos) {
                        env_at(level, [&mut cell_env, &mut tc_env, &mut row_env])
                            .push_verbatim(frag);
                    }
                    prev_pos = end_pos;
                    buf.clear();
                    continue;
                }
                if nested_tbl_depth == 0
                    && let Some(parent) = stack.last()
                    && ct_tbl::child_is_modeled(parent, &name) == Some(false)
                {
                    /* Issue #84 — unmodeled leaf child (`<w:tblLook>`,
                    `<w:bidiVisual>`, `<w:cnfStyle>`, `<w:noWrap>`, …) →
                    the owning grab bag, verbatim. Issue #356 — the
                    `<w:tblLook>` / band-size views are read on the side
                    (`<w:cnfStyle>` never is: conditions come from the
                    live position). */
                    read_bagged_view(parent, &name, &e, &mut props, &mut cur_row);
                    if let Some(frag) = slice_fragment(xml, prev_pos, end_pos)
                        && let Some(slot) = bag_for(parent, &mut props, &mut cur_row, &mut cur_cell)
                    {
                        stash(slot, frag, ns);
                    }
                } else if nested_tbl_depth == 0 {
                    handle_property_empty(
                        &name,
                        &e,
                        &mut grid,
                        &mut props,
                        &mut cur_row,
                        &mut cur_cell,
                        &stack,
                    );
                }
            }
            Event::End(e) => {
                let name = e.name().as_ref().to_owned();
                match name.as_slice() {
                    b"w:tbl" if nested_tbl_depth > 0 => {
                        nested_tbl_depth -= 1;
                        if nested_tbl_depth == 0
                            && let Some(start) = nested_tbl_start.take()
                            && let Some(cell) = cur_cell.as_mut()
                        {
                            if let Some(raw) = slice_element(xml, start, end_pos, b"w:tbl") {
                                if depth + 1 >= MAX_TABLE_NESTING_DEPTH {
                                    /* Issue #111 — Tier-3 opaque preservation.
                                    The subtree's bytes ride the passthrough
                                    (this table's `source_xml` and the
                                    enclosing ones' already contain them), so
                                    a resave is lossless; only the typed rows
                                    stop here. Never recurse past the cap. */
                                    warnings.push(DocxWarning::TableNestingTooDeep {
                                        limit: MAX_TABLE_NESTING_DEPTH,
                                    });
                                    push_nested_table(
                                        cell,
                                        ParsedTable::default(),
                                        raw,
                                        cell_env.take_before(),
                                    );
                                    cell_env.note_block_end(end_pos);
                                } else {
                                    match parse_table_bytes_at(
                                        &raw,
                                        resolver,
                                        ns,
                                        depth + 1,
                                        base + start,
                                        warnings,
                                        /* Issue #284 — its comment pieces land
                                        under its path in this table. */
                                        sink.enter(
                                            sink_base,
                                            cell_block_at(&rows, &cur_row, Some(cell)),
                                        ),
                                    ) {
                                        Ok(parsed) => {
                                            push_nested_table(
                                                cell,
                                                parsed,
                                                raw,
                                                cell_env.take_before(),
                                            );
                                            cell_env.note_block_end(end_pos);
                                        }
                                        /* Issue #564 — a refusal inside the
                                        nested table refuses the part; any
                                        other failure keeps the nested bytes
                                        opaque (`opaque_unless_refused`'s
                                        rule, spelled as a `match`: a generic
                                        wrapper's temporaries would sit on
                                        this recursive frame). */
                                        Err(e @ DocxError::MalformedXml(_)) => return Err(e),
                                        Err(_) => {}
                                    }
                                }
                            }
                        }
                    }
                    b"w:tbl" if in_table => {
                        in_table = false;
                        /* Issue #248 — whatever follows the last row
                        (whitespace, a `<w:bookmarkEnd/>`) rides it. */
                        row_env.finish(&mut rows);
                    }
                    b"w:tblPr" if nested_tbl_depth == 0 && open_tbl_pr.is_some() => {
                        markup.tbl_pr = open_tbl_pr
                            .take()
                            .and_then(|o| o.finish(xml, end_pos, &name, ns));
                        tbl_child_end = end_pos;
                        row_env = BlockEnvelopes::new();
                    }
                    b"w:tblGrid" if nested_tbl_depth == 0 && open_grid.is_some() => {
                        markup.grid = open_grid
                            .take()
                            .and_then(|o| o.finish(xml, end_pos, &name, ns));
                        tbl_child_end = end_pos;
                        row_env = BlockEnvelopes::new();
                    }
                    b"w:trPr"
                        if nested_tbl_depth == 0 && cur_cell.is_none() && open_tr_pr.is_some() =>
                    {
                        let el = open_tr_pr
                            .take()
                            .and_then(|o| o.finish(xml, end_pos, &name, ns));
                        if let Some(m) = cur_row.as_mut().and_then(|r| r.source_markup.as_mut()) {
                            m.tr_pr = el;
                        }
                        row_child_end = end_pos;
                        tc_env = BlockEnvelopes::new();
                    }
                    b"w:tcPr"
                        if nested_tbl_depth == 0
                            && p_start_byte.is_none()
                            && open_tc_pr.is_some() =>
                    {
                        let el = open_tc_pr
                            .take()
                            .and_then(|o| o.finish(xml, end_pos, &name, ns));
                        if let Some(m) = cur_cell.as_mut().and_then(|c| c.source_markup.as_mut()) {
                            m.tc_pr = el;
                        }
                        cell_env = BlockEnvelopes::new();
                    }
                    b"w:tr" if nested_tbl_depth == 0 => {
                        if let Some(mut row) = cur_row.take() {
                            bound_row_columns(&mut row, grid.len());
                            /* Whatever follows the last cell (whitespace
                            before `</w:tr>`) rides it. */
                            tc_env.finish(&mut row.cells);
                            if let Some(m) = row.source_markup.as_mut()
                                && let Some(tr_pr) = m.tr_pr.as_mut()
                            {
                                tr_pr.model = row.props.clone();
                            }
                            *row.passthrough_slot() = row_env.take_before();
                            rows.push(row);
                            row_env.note_block_end(end_pos);
                        }
                    }
                    /* A wrapper closes (`stack` still holds its own name
                    here). */
                    _ if wrapper_ends => match wrappers.pop().map(|w| w.level) {
                        Some(TableLevel::Cell) => {
                            if let Some(cell) = cur_cell.as_mut() {
                                cell_env.close_container(xml, end_pos, &mut cell.blocks);
                            }
                        }
                        Some(TableLevel::Row) => {
                            if let Some(row) = cur_row.as_mut() {
                                tc_env.close_container(xml, end_pos, &mut row.cells);
                            }
                        }
                        Some(TableLevel::Table) => {
                            row_env.close_container(xml, end_pos, &mut rows);
                        }
                        None => {}
                    },
                    b"w:tc" if nested_tbl_depth == 0 => {
                        if let Some(mut cell) = cur_cell.take()
                            && let Some(row) = cur_row.as_mut()
                        {
                            cell_env.finish(&mut cell.blocks);
                            let told = std::mem::take(&mut cell_told);
                            read_tocs_whole(&mut cell.blocks, told, resolver, ns);
                            if let Some(m) = cell.source_markup.as_mut()
                                && let Some(tc_pr) = m.tc_pr.as_mut()
                            {
                                tc_pr.model = cell.props.clone();
                            }
                            *cell.passthrough_slot() = tc_env.take_before();
                            row.cells.push(cell);
                            tc_env.note_block_end(end_pos);
                        }
                    }
                    b"w:p"
                        if nested_tbl_depth == 0
                            && cur_cell.is_some()
                            && p_start_byte.is_some() =>
                    {
                        let start = p_start_byte.take().unwrap();
                        if let Some(raw) = slice_element(xml, start, end_pos, b"w:p") {
                            if let Some(cell) = cur_cell.as_mut() {
                                /* Issue #101 — cell paragraphs parse
                                through the body run parser (runs, rPr
                                grab bags, pictures, source bytes). */
                                let place = CellParaPlace {
                                    sink_base,
                                    at: cell_block_at(&rows, &cur_row, Some(cell)),
                                    at_byte: base + start,
                                };
                                push_cell_paragraph(
                                    cell,
                                    &mut cell_told,
                                    &mut cell_env,
                                    &raw,
                                    resolver,
                                    ns,
                                    sink,
                                    place,
                                )?;
                                cell_env.note_block_end(end_pos);
                            }
                        }
                    }
                    _ => {}
                }
                if stack.last().map(|n| n.as_slice()) == Some(name.as_slice()) {
                    stack.pop();
                }
            }
            /* Issue #120 — whitespace between two cell blocks (a
            pretty-printed part) rides the following block; issue #248 — the
            same between cells and between rows; a comment too. */
            _ if between => {
                if let (Some(level), Some(frag)) = (level, slice_fragment(xml, prev_pos, end_pos)) {
                    env_at(level, [&mut cell_env, &mut tc_env, &mut row_env]).push_verbatim(frag);
                }
            }
            Event::Eof => break,
            _ => {}
        }
        prev_pos = reader.buffer_position() as usize;
        buf.clear();
    }

    Ok(finish_table(grid, props, rows, markup, resolver, ns))
}

/// The table the walk has read, with what its property elements record
/// (issue #660) and (issue #248) the model the table-level bytes produced.
#[inline(never)]
fn finish_table(
    grid: Vec<i32>,
    props: TableProperties,
    rows: Vec<TableRow>,
    markup: TableSourceMarkup,
    resolver: &crate::style_resolver::StyleResolver<'_>,
    ns: &NamespaceScope,
) -> ParsedTable {
    let mut table = ParsedTable {
        grid,
        props,
        rows,
        source_markup: Some(Box::new(markup)),
    };
    crate::parts::format_change::read_table_changes(&mut table, resolver, ns);
    if let Some(markup) = table.source_markup.as_deref_mut() {
        if let Some(el) = markup.tbl_pr.as_mut() {
            el.model = table.props.clone();
        }
        if let Some(el) = markup.grid.as_mut() {
            el.model = table.grid.clone();
        }
    }
    table
}

/// Hold the grid columns `row` spans to Word's bound. A cell past it keeps
/// its text and its place, but counts as ONE column whatever its
/// `<w:gridSpan>` says (up to 255: a few kilobytes of cells would lay out as
/// a million columns). The bytes stay: the source model takes the same value,
/// so nothing counts as edited.
///
/// Issue #986 - the columns the row skips count too, and a count the table
/// has no room for (`grid`: the columns its `<w:tblGrid>` lists, 0 = none
/// listed) is ignored: ECMA-376 §17.4.14 / §17.4.15.
fn bound_row_columns(row: &mut TableRow, grid: usize) {
    let mut room = engine::MAX_TABLE_COLS as usize;
    let grid = if grid == 0 { room } else { grid };
    if usize::from(row.props.grid_before) >= grid {
        (row.props.grid_before, row.props.width_before) = (0, None);
    }
    if row.cells_end() + usize::from(row.props.grid_after) > grid {
        (row.props.grid_after, row.props.width_after) = (0, None);
    }
    room -= usize::from(row.props.grid_before);
    for cell in &mut row.cells {
        let span = usize::from(cell.props.grid_span.max(1));
        if span > 1 && span > room {
            let bounded = room.max(1) as u8;
            cell.props.grid_span = bounded;
            if let Some(tc_pr) = cell.source_markup.as_mut().and_then(|m| m.tc_pr.as_mut()) {
                tc_pr.model.grid_span = bounded;
            }
        }
        room = room.saturating_sub(span);
    }
}

/// What the table walk is inside when it meets an element
/// ([`refuse_misplaced`]).
#[derive(Debug, Clone, Copy, Default)]
struct OpenParts {
    cell: bool,
    /// A cell paragraph.
    paragraph: bool,
    /// `<w:tcPr>` / `<w:trPr>`; `<w:tblPr>` or `<w:tblGrid>`.
    cell_props: bool,
    row: bool,
    row_props: bool,
    table_props: bool,
}

/// Issue #564 — the table walk's side of the ONE block-placement rule
/// (`parts::document::misplaced_block`, issues #536 / #530). A `<w:p>` or a
/// nested `<w:tbl>` of THIS table is a cell block only inside a `<w:tc>`,
/// outside any open cell paragraph and outside the cell's `<w:tcPr>`.
/// Issue #620 — and a `<w:tr>` is a row only directly in the table, a
/// `<w:tc>` a cell only directly in a row (content controls and
/// `mc:AlternateContent` branches around them are transparent: nothing is
/// open there): a nested one would replace the row / cell being read, text
/// and all. Anywhere else (at part-relative byte `at`) the table — and with
/// it the part — is refused. A self-closing row or cell carries nothing and
/// is never asked about. Out of line: the walk's frame recurses once per
/// nesting level.
#[inline(never)]
fn refuse_misplaced(name: &[u8], at: usize, open: OpenParts) -> Result<(), DocxError> {
    let (what, place) = match name {
        b"w:p" | b"w:tbl" => {
            let what = if name == b"w:p" { "paragraph" } else { "table" };
            let place = if open.paragraph {
                BlockPlace::InParagraph
            } else if !open.cell {
                BlockPlace::OutsideCell
            } else if open.cell_props {
                BlockPlace::InCellProperties
            } else {
                return Ok(());
            };
            (what, place)
        }
        b"w:tr" | b"w:tc" => {
            let is_row = name == b"w:tr";
            let place = if open.paragraph {
                BlockPlace::InParagraph
            } else if open.cell {
                BlockPlace::InCell
            } else if open.row_props {
                BlockPlace::InRowProperties
            } else if is_row && open.row {
                BlockPlace::InRow
            } else if open.table_props {
                BlockPlace::InTableProperties
            } else if !is_row && !open.row {
                BlockPlace::OutsideRow
            } else {
                return Ok(());
            };
            (if is_row { "table row" } else { "table cell" }, place)
        }
        _ => return Ok(()),
    };
    Err(misplaced_block(what, at, place))
}

/// Issue #103 — record a `<w:tr>`'s `<w:tblPrEx>` bytes (`frag`, which
/// started at `start`) with the whitespace since `lead_from`, and issue
/// #1062 — what they say.
fn record_tbl_pr_ex(
    xml: &[u8],
    lead_from: usize,
    start: usize,
    frag: Option<Vec<u8>>,
    ns: &NamespaceScope,
    cur_row: &mut Option<TableRow>,
) {
    let Some(frag) = frag.filter(|f| bound_by_root(f, ns)) else {
        return;
    };
    let Some(row) = cur_row.as_mut() else {
        return;
    };
    row.props.exceptions = read_row_exceptions(&frag).map(Box::new);
    if let Some(m) = row.source_markup.as_mut() {
        m.tbl_pr_ex = Some(SourceElement {
            lead: xml.get(lead_from..start).unwrap_or_default().to_vec(),
            xml: frag,
            model: (),
        });
    }
}

/// Where a cell paragraph stands: its comment-sink prefix length, its path
/// in the table being walked (issue #284) and its start in the part
/// (issue #564).
struct CellParaPlace {
    sink_base: usize,
    at: [engine::PathStep; 2],
    at_byte: usize,
}

/// Issue #1147 — what the reader has to tell of the paragraphs of a cell, each
/// with its block. It is told at the end of the cell, for a paragraph may be
/// read once more ([`read_tocs_whole`]), and the last reading is the one that
/// counts.
type CellWarnings = Vec<(usize, DocxWarning)>;

/// Parse the cell paragraph `raw` and append it to `cell` (out of line, like
/// [`push_nested_table`]: the paragraph temporaries stay off the walk's
/// recursive frame — one per nesting level, on a debug build's bounded test
/// stack). A refusal (issue #564) goes up; the cell is left as it was.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn push_cell_paragraph(
    cell: &mut TableCell,
    told: &mut CellWarnings,
    cell_env: &mut BlockEnvelopes,
    raw: &[u8],
    resolver: &crate::style_resolver::StyleResolver<'_>,
    ns: &NamespaceScope,
    sink: &mut CommentSink,
    place: CellParaPlace,
) -> Result<(), DocxError> {
    let mut found = Vec::new();
    let mut p = crate::error::collect_read_warnings(&mut found, |_| {
        parse_cell_paragraph(raw, resolver, ns, sink, place)
    })?;
    let here = cell.blocks.len();
    told.extend(found.into_iter().map(|w| (here, w)));
    p.body_xml = cell_env.take_before();
    cell.blocks.push(Block::Paragraph(p));
    Ok(())
}

/// `blocks` (a slice of a part whose root binds `ns`) as the body of a
/// standalone `<w:document>` declaring the same bindings — what a nested
/// parse through `parse_document_xml` reads (a cell paragraph,
/// [`parse_cell_paragraph`]; the recorded `<w:pPr>` of a `<w:pPrChange>`,
/// issue #382).
pub(crate) fn reroot_in_body(blocks: &[u8], ns: &NamespaceScope) -> Vec<u8> {
    let mut wrapped: Vec<u8> = Vec::with_capacity(blocks.len() + 256);
    wrapped.extend_from_slice(b"<w:document");
    if ns.uri("w").is_none() {
        wrapped.extend_from_slice(b" xmlns:w=\"");
        wrapped.extend_from_slice(crate::schema::NS_W.as_bytes());
        wrapped.push(b'"');
    }
    for (prefix, uri) in ns.declarations() {
        wrapped.extend_from_slice(b" xmlns:");
        wrapped.extend_from_slice(prefix.as_bytes());
        wrapped.extend_from_slice(b"=\"");
        wrapped.extend_from_slice(uri.as_bytes());
        wrapped.push(b'"');
    }
    /* Issue #351 — the nested parse honours the same `mc:Ignorable`. */
    if let Some((name, value)) = ns.ignorable_attr() {
        wrapped.push(b' ');
        wrapped.extend_from_slice(name.as_bytes());
        wrapped.extend_from_slice(b"=\"");
        wrapped.extend_from_slice(value.as_bytes());
        wrapped.push(b'"');
    }
    wrapped.extend_from_slice(b"><w:body>");
    wrapped.extend_from_slice(blocks);
    wrapped.extend_from_slice(b"</w:body></w:document>");
    wrapped
}

/// Cell paragraph parser (issue #101). A cell `<w:p>` is parsed by the
/// SAME run-aware loop as a body paragraph (`parts::document`), so it
/// yields identical `StyleRun` spans (`<w:rPr>` via `schema::ct_rpr`,
/// unmodeled children into the run grab bags), inline objects (inline /
/// floating pictures, footnote refs), hyperlinks, tracked-change overlays,
/// fields, the resolved paragraph cascade + list binding, and its own
/// `source_xml` for the clean-paragraph passthrough.
///
/// Mechanism: the captured `<w:p>` bytes are re-rooted under a synthetic
/// `<w:document><w:body>` whose root re-declares the enclosing part's
/// namespace scope (`ns`), then handed to
/// [`crate::parts::document::parse_document_xml`]. The body parser's
/// reader offsets index the wrapper, where the paragraph sits verbatim, so
/// its `source_xml` capture is exactly `xml`; grab-bag capture checks
/// prefixes against the same root bindings the table walk uses. Before,
/// this helper kept only the concatenated text — editing a cell collapsed
/// the paragraph to one unstyled run and dropped `<w:drawing>` pictures.
///
/// Body-only state is discarded: a cell paragraph can never end a
/// document section (`section_end`). Issue #284 — its comment anchor
/// pieces go to `sink` at `at` (the paragraph's `Cell` step and block
/// index in the table being walked).
///
/// Issue #564 — the body walk's own placement refusal (`misplaced_block`) is
/// no longer folded into an opaque paragraph: it refuses the table. The
/// table walk asks the same rule first, so what reaches here is only what
/// that walk skips whole to leave to this parse — a `<w:p>` inside a
/// paragraph-level `mc:AlternateContent` branch. `place.at_byte` is where
/// the paragraph starts in the part (the wrapped parse's own offsets are not
/// part-relative, so the refusal names the paragraph, not the inner block).
fn parse_cell_paragraph(
    xml: &[u8],
    resolver: &crate::style_resolver::StyleResolver<'_>,
    ns: &NamespaceScope,
    sink: &mut CommentSink,
    place: CellParaPlace,
) -> Result<engine::Paragraph, DocxError> {
    let CellParaPlace {
        sink_base,
        at,
        at_byte,
    } = place;
    let wrapped = reroot_in_body(xml, ns);
    let mut warnings = Vec::new();
    let moves = &mut sink.moves;
    let parsed = parse_cell_xml_with_events(&wrapped, resolver, &mut warnings, moves);
    if matches!(parsed, Err(DocxError::MalformedXml(_))) {
        return Err(DocxError::MalformedXml(format!(
            "a block inside the paragraph at byte {at_byte} stands where no block may stand \
             (no faithful repair)"
        )));
    }
    let parsed = parsed
        .ok()
        .and_then(|(tree, events)| match tree.blocks.front() {
            Some(Block::Paragraph(p)) => Some((p.clone(), events)),
            _ => None,
        });
    Ok(match parsed {
        Some((mut p, found)) => {
            p.section_end = None;
            sink.paragraph(found, sink_base, at);
            p
        }
        /* The slice already parsed once inside the table walk, so this is
        unreachable in practice; never drop the cell's bytes regardless —
        a clean paragraph with `source_xml` rides the passthrough. */
        None => engine::Paragraph {
            source_xml: Some(xml.to_vec()),
            ..Default::default()
        },
    })
}

/// Issue #1147 — the tables of contents among the blocks of a cell. Each of
/// its paragraphs is read by itself, so one whose result runs over several of
/// them has left its ends among their markup. Those paragraphs are read once
/// more, together, as the body reads its own. `told`: what the first reading
/// has to tell.
#[inline(never)]
fn read_tocs_whole(
    blocks: &mut [Block],
    mut told: CellWarnings,
    resolver: &crate::style_resolver::StyleResolver<'_>,
    ns: &NamespaceScope,
) {
    for (first, last) in engine::tocs_in_markup(blocks) {
        let mut found = Vec::new();
        let whole = crate::error::collect_read_warnings(&mut found, |_| {
            read_together(&mut blocks[first..=last], resolver, ns)
        });
        if whole {
            told.retain(|(at, _)| !(first..=last).contains(at));
            told.extend(found.into_iter().map(|w| (first, w)));
        }
    }
    for (_, w) in told {
        crate::error::warn(w);
    }
}

/// The paragraphs `blocks` of a cell as the body would have read them. They
/// stay as they are (`false`) when that makes no table of contents of them.
fn read_together(
    blocks: &mut [Block],
    resolver: &crate::style_resolver::StyleResolver<'_>,
    ns: &NamespaceScope,
) -> bool {
    let source = |block: &Block| block.as_paragraph()?.source_xml.clone();
    let Some(sources) = blocks.iter().map(source).collect::<Option<Vec<_>>>() else {
        return false;
    };
    let parsed = crate::parts::document::parse_document_xml_with_events(
        &reroot_in_body(&sources.concat(), ns),
        resolver,
        &mut Vec::new(),
        engine::PageGeometry::default(),
    );
    let Ok((tree, _)) = parsed else {
        return false;
    };
    let read: Vec<&engine::Paragraph> = tree.blocks.iter().map_while(Block::as_paragraph).collect();
    let is_toc =
        |f: &engine::Field| f.span == Some(engine::FieldSpan::Head) && f.keyword() == "TOC";
    let same = |(old, new): (&Block, &&engine::Paragraph)| {
        old.as_paragraph().is_some_and(|old| old.text == new.text)
    };
    let whole = read.len() == blocks.len()
        && read.len() == tree.blocks.len()
        && read[0].fields.iter().any(is_toc)
        && blocks.iter().zip(&read).all(same);
    if !whole {
        return false;
    }
    for (old, new) in blocks.iter_mut().zip(read) {
        if let Block::Paragraph(old) = old {
            *old = engine::Paragraph {
                body_xml: old.body_xml.take(),
                section_end: None,
                ..new.clone()
            };
        }
    }
    true
}

/// Push a nested table onto `cell` (out of line, issue #284: the
/// `Table` / `Block` temporaries stay off the walk's recursive frame —
/// one per nesting level, on a debug build's bounded test stack).
#[inline(never)]
fn push_nested_table(
    cell: &mut TableCell,
    parsed: ParsedTable,
    raw: Vec<u8>,
    before: Option<Box<engine::BodyPassthrough>>,
) {
    cell.blocks
        .push(Block::Table(parsed.into_table(Some(raw), before)));
}

/// Issue #284 — the path (relative to the table being walked) of what the
/// walk meets next: the `Cell` step of the cell being read (the row /
/// column index it gets once pushed; between cells / rows, the next one)
/// and the index of the cell's next block.
fn cell_block_at(
    rows: &[TableRow],
    cur_row: &Option<TableRow>,
    cell: Option<&TableCell>,
) -> [engine::PathStep; 2] {
    [
        engine::PathStep::Cell {
            row: rows.len() as u32,
            col: cur_row.as_ref().map_or(0, |r| r.cells.len() as u32),
        },
        engine::PathStep::Block(cell.map_or(0, |c| c.blocks.len() as u32)),
    ]
}

fn handle_property_start(
    name: &[u8],
    e: &BytesStart,
    grid: &mut Vec<i32>,
    props: &mut TableProperties,
    cur_row: &mut Option<TableRow>,
    cur_cell: &mut Option<TableCell>,
    stack: &[Vec<u8>],
) {
    let parent = stack.last().map(|n| n.as_slice()).unwrap_or(b"");
    match name {
        b"w:gridCol" => {
            /* Issue #349 — `ST_TwipsMeasure` through the measure reader. */
            if let Some(w) = attr_measure_twips(e, b"w:w", TWIPS) {
                grid.push(w);
            }
        }
        b"w:tcBorders" if cur_cell.is_some() => {
            if let Some(cell) = cur_cell.as_mut() {
                cell.props.borders = Some(CellBorders::default());
            }
        }
        b"w:tblBorders" => {
            props.borders = Some(CellBorders::default());
        }
        /* Phase 2 audit (gap B.1) — `<w:tcMar>` opens a per-cell
        margin override; children are `<w:top>` / `<w:left|start>` /
        `<w:bottom>` / `<w:right|end>` carrying `w:w` twips. The
        sentinel `Some(default)` here marks "cell specified an
        override" so the layout resolver knows to consult per-edge
        values; absent (`None`) keeps the table-level / Word-default
        fallback chain. */
        b"w:tcMar" if cur_cell.is_some() => {
            if let Some(cell) = cur_cell.as_mut() {
                cell.props.cell_margins = Some(CellMargins::default());
            }
        }
        _ => {
            handle_property_inner(name, e, props, cur_row, cur_cell, parent);
        }
    }
}

fn handle_property_empty(
    name: &[u8],
    e: &BytesStart,
    grid: &mut Vec<i32>,
    props: &mut TableProperties,
    cur_row: &mut Option<TableRow>,
    cur_cell: &mut Option<TableCell>,
    stack: &[Vec<u8>],
) {
    let parent = stack.last().map(|n| n.as_slice()).unwrap_or(b"");
    match name {
        b"w:gridCol" => {
            /* Issue #349 — `ST_TwipsMeasure` through the measure reader. */
            if let Some(w) = attr_measure_twips(e, b"w:w", TWIPS) {
                grid.push(w);
            }
        }
        _ => {
            handle_property_inner(name, e, props, cur_row, cur_cell, parent);
        }
    }
}

/// `<w:gridBefore w:val>` / `<w:gridAfter w:val>`, held to Word's column
/// limit.
fn skipped_columns(e: &BytesStart) -> u8 {
    attr_val(e, b"w:val")
        .and_then(|v| v.trim().parse::<u32>().ok())
        .unwrap_or(0)
        .min(engine::MAX_TABLE_COLS) as u8
}

/// Issue #726 — `<w:tblPr>`, `<w:trPr>` and `<w:tcPr>` read outside a table:
/// those of a table style, of one of its parts, or a single child of them.
#[derive(Debug)]
pub(crate) struct LooseProps {
    pub(crate) table: TableProperties,
    row: Option<TableRow>,
    cell: Option<TableCell>,
}

impl Default for LooseProps {
    fn default() -> Self {
        Self {
            table: TableProperties::default(),
            row: Some(TableRow::default()),
            cell: Some(TableCell::default()),
        }
    }
}

impl LooseProps {
    /// Read the leaf `name` under `parent` by the table walk's own handler.
    pub(crate) fn read(&mut self, name: &[u8], e: &BytesStart, parent: &[u8]) {
        handle_property_inner(
            name,
            e,
            &mut self.table,
            &mut self.row,
            &mut self.cell,
            parent,
        );
    }

    /// Read the start tag `e` inside the elements `open`.
    pub(crate) fn open(&mut self, e: &BytesStart, open: &[Vec<u8>]) {
        handle_property_start(
            e.name().as_ref(),
            e,
            &mut Vec::new(),
            &mut self.table,
            &mut self.row,
            &mut self.cell,
            open,
        );
    }

    pub(crate) fn into_parts(self) -> (TableProperties, RowProperties, CellProperties) {
        (
            self.table,
            self.row.map(|r| r.props).unwrap_or_default(),
            self.cell.map(|c| c.props).unwrap_or_default(),
        )
    }
}

/// Issue #668 — what ONE `<w:tblPr>` / `<w:trPr>` / `<w:tcPr>` child
/// (`parent`) says to the model: `xml` (one element, issue #988 with the
/// empty ones inside it) read by the walk's own handlers into default table
/// / row / cell properties. `None` for anything else, a `<w:tcPrChange>`
/// among them. The writer's source-twin adoption compares a twin's reading
/// with the regenerated child's.
pub(crate) fn fold_property_child(
    parent: &[u8],
    xml: &[u8],
) -> Option<(TableProperties, RowProperties, CellProperties)> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut read = LooseProps::default();
    let mut open = vec![parent.to_vec()];
    let mut elements = 0;
    loop {
        elements += usize::from(open.len() == 1);
        match reader.read_event_into(&mut buf).ok()? {
            Event::Empty(e) => read.read(e.name().as_ref(), &e, open.last()?),
            Event::Start(e) => {
                if open.len() > 1 {
                    return None;
                }
                read.open(&e, &open);
                open.push(e.name().as_ref().to_vec());
            }
            Event::End(_) => {
                open.pop();
            }
            Event::Eof => break,
            _ => return None,
        }
        buf.clear();
    }
    /* The element and the end of the text. */
    (elements == 2).then(|| read.into_parts())
}

/// Shared between Start + Empty event handlers — every per-cell /
/// per-row / per-table property element that's a leaf in OOXML.
fn handle_property_inner(
    name: &[u8],
    e: &BytesStart,
    props: &mut TableProperties,
    cur_row: &mut Option<TableRow>,
    cur_cell: &mut Option<TableCell>,
    parent: &[u8],
) {
    /* Cell-scoped properties (under `<w:tcPr>`). */
    if let Some(cell) = cur_cell.as_mut()
        && parent == b"w:tcPr"
    {
        match name {
            b"w:gridSpan" => {
                if let Some(v) = attr_val(e, b"w:val").and_then(|v| v.parse().ok()) {
                    cell.props.grid_span = v;
                }
            }
            b"w:vMerge" => {
                cell.props.v_merge = match attr_val(e, b"w:val").as_deref() {
                    Some("restart") => VMergeRole::Restart,
                    /* OOXML default for `<w:vMerge>` without `w:val` is
                    `continue` — Word's "merge with the cell above". */
                    _ => VMergeRole::Continue,
                };
            }
            b"w:vAlign" => {
                cell.props.v_align = match attr_val(e, b"w:val").as_deref() {
                    Some("center") => VerticalAlign::Center,
                    Some("bottom") => VerticalAlign::Bottom,
                    _ => VerticalAlign::Top,
                };
                cell.props.v_align_top = cell.props.v_align == VerticalAlign::Top;
            }
            /* Issue #1061 — a direction no version of the format names says
            nothing. */
            b"w:textDirection" => {
                cell.props.text.direction =
                    attr_val(e, b"w:val").and_then(|v| engine::CellTextDirection::from_token(&v));
            }
            b"w:noWrap" => cell.props.text.no_wrap = Some(toggle_on(e)),
            b"w:tcFitText" => cell.props.text.fit = Some(toggle_on(e)),
            b"w:shd" => {
                let (fill, pattern) = read_shd(e);
                cell.props.shading = fill;
                cell.props.shading_pattern = pattern.map(Box::new);
            }
            b"w:tcW" => {
                cell.props.width = parse_cell_width(e);
            }
            _ => {}
        }
        /* Border edges under `<w:tcBorders>`. */
        return;
    }
    /* Phase 2 audit (gap B.1) — per-cell `<w:tcMar>` edge values.
    `<w:w>` carries twips (default `w:type="dxa"`). Each edge is
    `Option<i32>` so an unset edge correctly inherits from the
    table default instead of being read as a literal zero. */
    if let Some(cell) = cur_cell.as_mut()
        && parent == b"w:tcMar"
    {
        read_cell_margin(name, e, cell.props.cell_margins.get_or_insert_default());
        return;
    }
    /* Phase 2 audit (gap B.2) — table-default `<w:tblCellMar>` edges.
    Children are `<w:top>` / `<w:left|start>` / `<w:bottom>` /
    `<w:right|end>` with `w:w` twips. */
    if parent == b"w:tblCellMar" {
        read_cell_margin(name, e, &mut props.cell_margins);
        return;
    }
    /* Cell border edges — parent must be `<w:tcBorders>` and we must
    have a current cell. */
    if let Some(cell) = cur_cell.as_mut()
        && parent == b"w:tcBorders"
    {
        set_border_edge(&mut cell.props.borders, name, e);
        return;
    }
    /* Row-scoped properties (under `<w:trPr>`). */
    if let Some(row) = cur_row.as_mut()
        && parent == b"w:trPr"
    {
        match name {
            b"w:trHeight" => {
                /* Issue #407 — `ST_TwipsMeasure` through the measure
                reader: an unusable height leaves the row auto-sized. */
                let twips = attr_measure_twips(e, b"w:val", TWIPS);
                let rule = attr_val(e, b"w:hRule");
                if let Some(t) = twips {
                    row.props.height = Some(match rule.as_deref() {
                        Some("exact") => RowHeight::Exact { twips: t },
                        /* As the writer spells it: over a style's height. */
                        Some("auto") if t == 0 => RowHeight::Auto,
                        _ => RowHeight::AtLeast { twips: t },
                    });
                }
            }
            /* Issue #735 — `CT_OnOff`: a bare element is on, `w:val`
            `0` / `false` / `off` is OFF (the override of a table
            style's value). The ONE toggle parser the run properties
            use, like `<w:bidiVisual>` below. */
            b"w:cantSplit" => {
                row.props.cant_split = toggle_on(e);
                row.props.cant_split_off = !row.props.cant_split;
            }
            b"w:tblHeader" => {
                row.props.header = toggle_on(e);
                row.props.header_off = !row.props.header;
            }
            /* Issue #986 — the grid columns the row skips in front of its
            first cell and behind its last one, and how wide they are. */
            b"w:gridBefore" => row.props.grid_before = skipped_columns(e),
            b"w:gridAfter" => row.props.grid_after = skipped_columns(e),
            b"w:wBefore" => row.props.width_before = parse_cell_width(e),
            b"w:wAfter" => row.props.width_after = parse_cell_width(e),
            b"w:tblCellSpacing" => row.props.cell_spacing = parse_cell_width(e),
            /* Issue #365 — a tracked row insertion / deletion. */
            b"w:ins" | b"w:del" => {
                let kind = if name == b"w:ins" {
                    engine::RevisionKind::Insert
                } else {
                    engine::RevisionKind::Delete
                };
                row.props
                    .revisions
                    .push(crate::parts::document::mark_revision(kind, e));
            }
            _ => {}
        }
        return;
    }
    /* Table-scoped (under `<w:tblPr>`). */
    if parent == b"w:tblPr" {
        match name {
            b"w:tblW" => props.width = parse_cell_width(e),
            b"w:tblCellSpacing" => props.cell_spacing = parse_cell_width(e),
            b"w:tblInd" => {
                if let Some(v) = table_distance(e, SIGNED_TWIPS) {
                    props.indent_twips = v;
                    props.indent_stated = v == 0;
                }
            }
            b"w:tblStyle" => {
                props.table_style_id = attr_val(e, b"w:val");
            }
            /* Issue #84 — `<w:jc>` was write-only (the writer emits it
            from `alignment`, the reader never filled it). Reading it
            closes the asymmetry so it is modeled on both sides rather
            than bagged — a bagged copy plus an engine-set alignment
            would otherwise emit two `<w:jc>` children. */
            b"w:jc" => {
                props.alignment = attr_val(e, b"w:val").and_then(|v| parse_jc(&v));
            }
            /* Issue #79 — `<w:bidiVisual/>` (ST_OnOff toggle). Issue #786
            — an explicit OFF is the table's own statement, over its
            style's ON; absent says neither. */
            b"w:bidiVisual" => {
                props.bidi_visual = toggle_on(e);
                props.bidi_visual_off = !props.bidi_visual;
            }
            /* Audit gap A.M8 — `<w:tblLayout w:type="autofit|fixed"/>`. */
            b"w:tblLayout" => {
                props.layout = match attr_val(e, b"w:type").as_deref().map(str::trim) {
                    Some("fixed") => engine::TableLayout::Fixed,
                    _ => engine::TableLayout::Autofit,
                };
                props.autofit_stated = props.layout == engine::TableLayout::Autofit;
            }
            _ => {}
        }
        return;
    }
    /* Table-level borders. */
    if parent == b"w:tblBorders" {
        set_border_edge(&mut props.borders, name, e);
    }
}

/// One edge of a `<w:tcMar>` / `<w:tblCellMar>`.
fn read_cell_margin(edge: &[u8], e: &BytesStart, margins: &mut CellMargins) {
    let slot = match edge {
        b"w:top" => &mut margins.top_twips,
        b"w:bottom" => &mut margins.bottom_twips,
        b"w:left" | b"w:start" => &mut margins.left_twips,
        b"w:right" | b"w:end" => &mut margins.right_twips,
        _ => return,
    };
    if let Some(twips) = table_distance(e, TWIPS) {
        *slot = Some(twips);
    }
}

/// A `CT_TblWidth` that is a distance and no width (an indent, a cell
/// margin), in twips; `None` where it says nothing usable. Issue #183 — one
/// in `pct` or `auto` "shall be ignored" (ECMA-376 §17.4.50, §17.4.42).
/// Issue #349 — `dxa`, the default type, through the measure reader.
fn table_distance(e: &BytesStart, spec: MeasureSpec) -> Option<i32> {
    match attr_val(e, b"w:type").as_deref() {
        Some("pct" | "auto") => None,
        Some("nil") => Some(0),
        _ if attr_val(e, b"w:w").is_none() => Some(0),
        _ => attr_measure_twips(e, b"w:w", spec),
    }
}

/// `<w:tblW>` / `<w:tcW>` (`CT_TblWidth`). Issue #349 — a `dxa` value goes
/// through the measure reader (`ST_TwipsMeasure`: unit suffixes honoured,
/// NaN / infinite rejected, clamped); a `pct` value (issue #353) through
/// [`parse_pct_width`].
fn parse_cell_width(e: &BytesStart) -> Option<CellWidth> {
    let typ = attr_val(e, b"w:type").unwrap_or_else(|| "dxa".into());
    let raw = attr_val(e, b"w:w");
    match typ.as_str() {
        "auto" => Some(CellWidth::Auto),
        "nil" => Some(CellWidth::Nil),
        "pct" => raw.as_deref().and_then(parse_pct_width).map(CellWidth::Pct),
        /* Issue #353 — a literal percentage on a dxa-typed width (ISO
        29500 ST_MeasurementOrPercent) is still a percentage. */
        _ => match raw.as_deref().map(str::trim) {
            Some(v) if v.ends_with('%') => parse_pct_width(v).map(CellWidth::Pct),
            _ => attr_measure_twips(e, b"w:w", TWIPS).map(CellWidth::Dxa),
        },
    }
}

/// Issue #353 — a `w:type="pct"` width in fiftieths of a percent
/// (`5000` = 100 %). ISO 29500 (and Strict producers) also write the
/// universal form `50%` / `33.5%`, which is converted (×50). The result
/// is clamped to `0..=u16::MAX` instead of the old `as u16` truncation
/// (which turned `70000` into `4464` and `-1` into `65535`).
fn parse_pct_width(raw: &str) -> Option<u16> {
    let raw = raw.trim();
    let fifties = match raw.strip_suffix('%') {
        Some(num) => num.trim().parse::<f64>().ok()? * 50.0,
        None => raw.parse::<f64>().ok()?,
    };
    if !fifties.is_finite() {
        return None;
    }
    Some(fifties.round().clamp(0.0, f64::from(u16::MAX)) as u16)
}

pub(crate) fn parse_border_stroke(e: &BytesStart) -> BorderStroke {
    /* Issue #487 — the shared `ST_Border` token table. */
    let style = BorderStyle::from_token(attr_val(e, b"w:val").as_deref().unwrap_or("single"));
    let size_eighth_pt = crate::schema::ct_pbdr::border_size_eighth_pt(e, &style, 4);
    let color = attr_val(e, b"w:color").and_then(|v| parse_hex_color(&v));
    BorderStroke {
        style,
        size_eighth_pt,
        color,
        /* Issue #419 — `w:space` / `w:shadow` / `w:frame`. */
        ..crate::schema::source_markup::border_extras(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::styles::StyleTable;
    use crate::style_resolver::StyleResolver;

    /// Tests built against a default (empty) style table — no pStyle
    /// chain, doc defaults only. Cell paragraphs still get resolved
    /// through the cascade now (audit A.M18); empty cascade reduces
    /// to the prior `Default::default()` behaviour bit-for-bit.
    fn empty_resolver() -> StyleTable {
        StyleTable::default()
    }

    #[test]
    fn parses_2x2_table_with_grid() {
        let xml = br#"<w:tbl xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:tblGrid><w:gridCol w:w="2880"/><w:gridCol w:w="2880"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>A1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B1</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>A2</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B2</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        let (grid, _props, rows) = parse_table_bytes(
            xml,
            &StyleResolver::new(&empty_resolver()),
            &NamespaceScope::default(),
        )
        .expect("parse");
        assert_eq!(grid, vec![2880, 2880]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].cells.len(), 2);
        let cell_text = |c: &TableCell| -> String {
            c.blocks
                .iter()
                .filter_map(|b| b.as_paragraph())
                .map(|p| p.text.clone())
                .collect()
        };
        assert_eq!(cell_text(&rows[0].cells[0]), "A1");
        assert_eq!(cell_text(&rows[0].cells[1]), "B1");
        assert_eq!(cell_text(&rows[1].cells[1]), "B2");
    }

    #[test]
    fn pct_widths_accept_percent_literals_and_clamp() {
        assert_eq!(parse_pct_width("5000"), Some(5000));
        assert_eq!(parse_pct_width("50%"), Some(2500));
        assert_eq!(parse_pct_width(" 33.5% "), Some(1675));
        assert_eq!(parse_pct_width("100%"), Some(5000));
        /* Out of range clamps instead of wrapping (`70000 as u16` = 4464). */
        assert_eq!(parse_pct_width("70000"), Some(u16::MAX));
        assert_eq!(parse_pct_width("-1"), Some(0));
        assert_eq!(parse_pct_width("5000000%"), Some(u16::MAX));
        assert_eq!(parse_pct_width("abc"), None);
        assert_eq!(parse_pct_width("inf%"), None);

        let xml = br#"<w:tbl xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:tblGrid><w:gridCol w:w="1440"/><w:gridCol w:w="1440"/><w:gridCol w:w="1440"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="50%" w:type="pct"/></w:tcPr><w:p/></w:tc><w:tc><w:tcPr><w:tcW w:w="70000" w:type="pct"/></w:tcPr><w:p/></w:tc><w:tc><w:tcPr><w:tcW w:w="25%" w:type="dxa"/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>"#;
        let (_, _, rows) = parse_table_bytes(
            xml,
            &StyleResolver::new(&empty_resolver()),
            &NamespaceScope::default(),
        )
        .expect("parse");
        let w = |i: usize| rows[0].cells[i].props.width;
        assert_eq!(w(0), Some(CellWidth::Pct(2500)));
        assert_eq!(w(1), Some(CellWidth::Pct(u16::MAX)));
        assert_eq!(w(2), Some(CellWidth::Pct(1250)));
    }

    #[test]
    fn parses_grid_span_and_vmerge() {
        let xml = br#"<w:tbl xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:tblGrid><w:gridCol w:w="1440"/><w:gridCol w:w="1440"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>merged</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>top</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>r1c2</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc><w:tc><w:p><w:r><w:t>r2c2</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        let (_, _, rows) = parse_table_bytes(
            xml,
            &StyleResolver::new(&empty_resolver()),
            &NamespaceScope::default(),
        )
        .expect("parse");
        assert_eq!(rows[0].cells[0].props.grid_span, 2);
        assert_eq!(rows[1].cells[0].props.v_merge, VMergeRole::Restart);
        assert_eq!(rows[2].cells[0].props.v_merge, VMergeRole::Continue);
    }

    /// `<w:gridSpan>` goes to 255: some kilobytes of cells asked for a
    /// million columns.
    #[test]
    fn a_row_spans_no_more_columns_than_word_has() {
        let row = |spans: &[u32]| -> String {
            let cells: String = spans
                .iter()
                .map(|n| {
                    format!(
                        "<w:tc><w:tcPr><w:gridSpan w:val=\"{n}\"/></w:tcPr>\
                         <w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc>"
                    )
                })
                .collect();
            format!("<w:tr>{cells}</w:tr>")
        };
        let xml = format!(
            "<w:tbl xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
             {}{}{}</w:tbl>",
            row(&[255; 40]),
            row(&[60, 1, 2, 3, 1]),
            row(&[1; 70]),
        );
        let (_, _, rows) = parse_table_bytes(
            xml.as_bytes(),
            &StyleResolver::new(&empty_resolver()),
            &NamespaceScope::default(),
        )
        .expect("parse");
        let spans =
            |r: usize| -> Vec<u8> { rows[r].cells.iter().map(|c| c.props.grid_span).collect() };
        assert_eq!(spans(0)[..3], [63, 1, 1]);
        assert_eq!(spans(0).len(), 40, "every cell stays");
        assert_eq!(spans(1), [60, 1, 2, 1, 1]);
        assert_eq!(spans(2), [1; 70]);
        /* Nothing counts as edited. */
        for cell in rows.iter().flat_map(|r| &r.cells) {
            let markup = cell.source_markup.as_ref().expect("source");
            assert_eq!(markup.tc_pr.as_ref().expect("tcPr").model, cell.props);
        }
    }

    #[test]
    fn parses_cell_shading_and_borders() {
        let xml = br#"<w:tbl xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:tblGrid><w:gridCol w:w="1440"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:shd w:val="clear" w:color="auto" w:fill="FFEB78"/><w:tcBorders><w:top w:val="double" w:sz="12" w:color="FF0000"/></w:tcBorders></w:tcPr><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        let (_, _, rows) = parse_table_bytes(
            xml,
            &StyleResolver::new(&empty_resolver()),
            &NamespaceScope::default(),
        )
        .expect("parse");
        let cell = &rows[0].cells[0];
        assert_eq!(cell.props.shading, Some([0xFF, 0xEB, 0x78, 0xFF]));
        let top = cell
            .props
            .borders
            .as_ref()
            .and_then(|b| b.top.as_ref())
            .unwrap();
        assert_eq!(top.style, BorderStyle::Double);
        assert_eq!(top.size_eighth_pt, 12);
        assert_eq!(top.color, Some([0xFF, 0x00, 0x00, 0xFF]));
    }

    /// Issue #32 — direct `<w:pPr>` children on cell paragraphs route
    /// through the shared `apply_ppr` surface (plus `pBdr` edges and
    /// `tabs` stops) instead of being dropped on the floor.
    #[test]
    fn cell_paragraph_reads_direct_ppr() {
        let xml = br#"<w:tbl xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:tblGrid><w:gridCol w:w="2880"/></w:tblGrid><w:tr><w:tc><w:p><w:pPr><w:jc w:val="center"/><w:ind w:start="720"/><w:bidi/><w:shd w:val="clear" w:fill="FFEB78"/><w:pBdr><w:top w:val="single" w:sz="8"/></w:pBdr><w:tabs><w:tab w:val="left" w:pos="1440"/></w:tabs></w:pPr><w:r><w:t>styled</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        let (_, _, rows) = parse_table_bytes(
            xml,
            &StyleResolver::new(&empty_resolver()),
            &NamespaceScope::default(),
        )
        .expect("parse");
        let para = rows[0].cells[0].blocks[0]
            .as_paragraph()
            .expect("cell paragraph");
        assert_eq!(para.props.alignment, Some(engine::Alignment::Center));
        assert_eq!(para.props.indent.start_twips, 720);
        assert_eq!(para.props.direction, Some(engine::TextDirection::Rtl));
        assert_eq!(para.props.shading, Some([0xFF, 0xEB, 0x78, 0xFF]));
        assert!(
            para.props.borders.as_ref().is_some_and(|b| b.top.is_some()),
            "pBdr top edge must survive"
        );
        assert_eq!(para.props.tab_stops.len(), 1);
        assert_eq!(
            para.direct_overrides.alignment,
            Some(engine::Alignment::Center),
            "direct overrides must be preserved for style re-application"
        );
    }

    /// Issue #356 — `<w:tblLook>` in both spellings (the hex mask, the
    /// attributes winning over it) and the band sizes are read into the
    /// table's read-only views while their bytes stay in the grab bag; a
    /// `<w:tblPrChange>` history's copy never overrides the live one.
    #[test]
    fn tbl_look_and_band_sizes_are_read_and_stay_bagged() {
        let parse = |tbl_pr: &str| {
            let xml = format!(
                "<w:tbl xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
                 <w:tblPr>{tbl_pr}</w:tblPr><w:tblGrid><w:gridCol w:w=\"2880\"/></w:tblGrid>\
                 <w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl>"
            );
            parse_table_bytes(
                xml.as_bytes(),
                &StyleResolver::new(&empty_resolver()),
                &NamespaceScope::default(),
            )
            .expect("parse")
            .1
        };
        let hex = parse(r#"<w:tblLook w:val="04A0"/>"#);
        assert_eq!(hex.look, Some(engine::TableLook::from_bits(0x04A0)));
        let both = parse(
            r#"<w:tblStyleRowBandSize w:val="2"/><w:tblStyleColBandSize w:val="3"/><w:tblLook w:val="04A0" w:firstRow="0" w:lastRow="1" w:noVBand="false"></w:tblLook><w:tblPrChange w:id="1" w:author="A" w:date="D"><w:tblPr><w:tblLook w:val="0000"/><w:tblStyleRowBandSize w:val="9"/></w:tblPr></w:tblPrChange>"#,
        );
        let look = both.look.expect("look");
        assert!(!look.first_row && look.last_row && look.first_column && !look.no_v_band);
        assert_eq!((both.row_band_size, both.col_band_size), (Some(2), Some(3)));
        assert_eq!(
            GrabBag::fragments_of(&both.grab_bag).len(),
            4,
            "every child bagged"
        );
        assert_eq!(parse("").look, None);
        assert_eq!(
            parse(r#"<w:tblLook w:val="zz"/>"#).look,
            Some(engine::TableLook::default())
        );
    }

    /// Issue #84 — unmodeled children of every property container land
    /// in the owning grab bag, document order, containers captured whole;
    /// a cell paragraph's direct `<w:pPr>` (and its whole paragraph-mark
    /// `<w:rPr>`) bag the same way.
    #[test]
    fn captures_unmodeled_property_children_into_grab_bags() {
        let xml = br#"<w:tbl xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:tblPr><w:tblStyle w:val="TableGrid"/><w:tblpPr w:leftFromText="180" w:vertAnchor="text"/><w:tblW w:w="0" w:type="auto"/><w:tblLook w:val="04A0"/><w:tblPrChange w:id="1" w:author="A" w:date="D"><w:tblPr><w:tblW w:w="5000" w:type="pct"/></w:tblPr></w:tblPrChange></w:tblPr><w:tblGrid><w:gridCol w:w="2880"/></w:tblGrid><w:tr><w:trPr><w:cnfStyle w:val="1"/><w:cantSplit/><w:jc w:val="right"/></w:trPr><w:tc><w:tcPr><w:tcW w:w="2880" w:type="dxa"/><w:textDirection w:val="btLr"/><w:vAlign w:val="bottom"/><w:hideMark/></w:tcPr><w:p><w:pPr><w:widowControl w:val="false"/><w:jc w:val="center"/><w:rPr><w:b/></w:rPr></w:pPr><w:r><w:t>styled</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        let (_, props, rows) = parse_table_bytes(
            xml,
            &StyleResolver::new(&empty_resolver()),
            &NamespaceScope::default(),
        )
        .expect("parse");
        /* Modeled children still parse; the `tblPrChange` history does
        not override the live width. */
        assert_eq!(props.table_style_id.as_deref(), Some("TableGrid"));
        assert_eq!(props.width, Some(CellWidth::Auto));
        assert_eq!(
            GrabBag::fragments_of(&props.grab_bag),
            &[
                br#"<w:tblpPr w:leftFromText="180" w:vertAnchor="text"/>"#.to_vec(),
                br#"<w:tblLook w:val="04A0"/>"#.to_vec(),
                br#"<w:tblPrChange w:id="1" w:author="A" w:date="D"><w:tblPr><w:tblW w:w="5000" w:type="pct"/></w:tblPr></w:tblPrChange>"#.to_vec(),
            ]
        );
        let row = &rows[0];
        assert!(row.props.cant_split);
        assert_eq!(
            GrabBag::fragments_of(&row.props.grab_bag),
            &[
                br#"<w:cnfStyle w:val="1"/>"#.to_vec(),
                br#"<w:jc w:val="right"/>"#.to_vec()
            ]
        );
        let cell = &row.cells[0];
        assert_eq!(cell.props.v_align, VerticalAlign::Bottom);
        assert_eq!(
            GrabBag::fragments_of(&cell.props.grab_bag),
            &[b"<w:hideMark/>".to_vec()]
        );
        let para = cell.blocks[0].as_paragraph().expect("cell paragraph");
        assert_eq!(para.props.alignment, Some(engine::Alignment::Center));
        assert_eq!(
            GrabBag::fragments_of(&para.props.grab_bag),
            &[
                br#"<w:widowControl w:val="false"/>"#.to_vec(),
                b"<w:rPr><w:b/></w:rPr>".to_vec()
            ]
        );
        assert_eq!(
            para.direct_overrides.grab_bag, para.props.grab_bag,
            "bag rides direct_overrides for style re-application"
        );
    }

    /// Build a `<w:tbl>` nested `depth` levels deep (one row, one cell,
    /// one paragraph, one nested table per level).
    fn nested_table_xml(depth: usize) -> Vec<u8> {
        let mut out = String::from(
            r#"<w:tbl xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
        );
        for level in 0..depth {
            if level > 0 {
                out.push_str("<w:tbl>");
            }
            out.push_str(r#"<w:tblGrid><w:gridCol w:w="2400"/></w:tblGrid><w:tr><w:tc>"#);
            out.push_str(&format!("<w:p><w:r><w:t>level {level}</w:t></w:r></w:p>"));
        }
        for _ in 0..depth {
            out.push_str("</w:tc></w:tr></w:tbl>");
        }
        out.into_bytes()
    }

    /// Walk the single-cell chain: `(typed levels, innermost table)` where
    /// the innermost is the first opaque (row-less) nested table, if any.
    fn typed_chain(rows: &[TableRow]) -> (u32, Option<Table>) {
        let mut levels = 1;
        let mut first = rows.first();
        loop {
            let nested = first
                .and_then(|r| r.cells.first())
                .and_then(|c| c.blocks.iter().find_map(Block::as_table));
            match nested {
                Some(t) if t.rows.is_empty() => return (levels, Some(t.clone())),
                Some(t) => {
                    levels += 1;
                    first = t.rows.first();
                }
                None => return (levels, None),
            }
        }
    }

    /// Issue #111 — Apache POI's `deep-table-cell.docx` nests 5000 tables.
    /// Unbounded recursion (one `parse_table_bytes` frame + one copy of the
    /// remaining subtree per level) overflowed the native stack after
    /// O(depth × size) work. The parser must terminate on a bounded stack:
    /// the typed model stops at `MAX_TABLE_NESTING_DEPTH`, the remaining
    /// subtree is preserved opaquely, and exactly one warning reports it.
    #[test]
    fn deep_nesting_does_not_overflow_the_stack() {
        let xml = nested_table_xml(5000);
        let mut warnings = Vec::new();
        let ParsedTable { rows, .. } = parse_table_bytes_with_warnings(
            &xml,
            &StyleResolver::new(&empty_resolver()),
            &NamespaceScope::default(),
            &mut warnings,
        )
        .expect("parse");
        assert_eq!(rows.len(), 1);
        assert_eq!(
            warnings,
            vec![DocxWarning::TableNestingTooDeep {
                limit: MAX_TABLE_NESTING_DEPTH
            }]
        );
        let (levels, opaque) = typed_chain(&rows);
        assert_eq!(
            levels, MAX_TABLE_NESTING_DEPTH,
            "typed rows stop at the cap"
        );
        let opaque = opaque.expect("the capped subtree is an opaque table block");
        let raw = opaque
            .source_xml
            .as_deref()
            .expect("source bytes preserved");
        assert!(raw.starts_with(b"<w:tbl>"));
        assert!(raw.ends_with(b"</w:tbl>"));
        assert!(
            raw.windows(b"level 4999".len()).any(|w| w == b"level 4999"),
            "the innermost level must survive inside the opaque bytes"
        );
    }

    /// A document that stays under the cap parses every level and emits
    /// no warning — the bound must not change ordinary behaviour.
    #[test]
    fn nesting_under_the_cap_is_fully_typed_without_warnings() {
        let depth = MAX_TABLE_NESTING_DEPTH as usize;
        let xml = nested_table_xml(depth);
        let mut warnings = Vec::new();
        let ParsedTable { rows, .. } = parse_table_bytes_with_warnings(
            &xml,
            &StyleResolver::new(&empty_resolver()),
            &NamespaceScope::default(),
            &mut warnings,
        )
        .expect("parse");
        assert!(warnings.is_empty(), "{warnings:?}");
        let (levels, opaque) = typed_chain(&rows);
        assert_eq!(levels, MAX_TABLE_NESTING_DEPTH);
        assert!(opaque.is_none());
    }

    /// Issue #101 — a cell `<w:p>` reads through the body run parser: the
    /// cell paragraph is IDENTICAL (text, spans + rPr grab bags, inline
    /// pictures, hyperlinks, fields, props, source bytes) to what the same
    /// `<w:p>` yields as a body paragraph. Before, the cell parser kept
    /// only the concatenated text — one unstyled run, the picture gone.
    #[test]
    fn cell_paragraph_matches_the_body_parse_of_the_same_paragraph() {
        let p = concat!(
            r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr>"#,
            r#"<w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Bold</w:t></w:r>"#,
            r#"<w:r><w:t xml:space="preserve"> plain </w:t></w:r>"#,
            r#"<w:r><w:rPr><w:i/><w:color w:val="FF0000"/><w:sz w:val="28"/><w:lang w:val="en-GB"/><w14:glow w14:rad="1"/></w:rPr><w:t xml:space="preserve">red</w:t></w:r>"#,
            r#"<w:hyperlink r:id="rId9"><w:r><w:t xml:space="preserve">link</w:t></w:r></w:hyperlink>"#,
            r#"<w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="457200"/>"#,
            r#"<a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="rId5"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>"#,
            r#"</wp:inline></w:drawing></w:r>"#,
            r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r>"#,
            r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#,
            "</w:p>",
        );
        let ns_decls = concat!(
            r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
            r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
            r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
            r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" "#,
            r#"xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" "#,
            r#"xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#,
        );
        let table = empty_resolver();
        let resolver = StyleResolver::new(&table);

        let body_xml = format!(
            "<w:document {ns_decls}><w:body>{p}<w:tbl><w:tblGrid><w:gridCol w:w=\"2880\"/></w:tblGrid><w:tr><w:tc>{p}</w:tc></w:tr></w:tbl><w:sectPr/></w:body></w:document>"
        );
        let doc = crate::parts::document::parse_document_xml(body_xml.as_bytes(), &resolver)
            .expect("parse document");
        let body = doc.blocks[0].as_paragraph().expect("body paragraph");
        let t = doc.blocks[1].as_table().expect("table");
        let cell = t.rows[0].cells[0].blocks[0]
            .as_paragraph()
            .expect("cell paragraph");

        assert_eq!(cell.text, body.text);
        assert_eq!(cell.text, "Bold plain redlink\u{FFFC}1");
        assert_eq!(cell.spans, body.spans);
        assert!(
            cell.spans.iter().any(|s| s.style.bold == Some(true)),
            "{:?}",
            cell.spans
        );
        let red = cell
            .spans
            .iter()
            .find(|s| s.style.color == Some([0xFF, 0, 0, 0xFF]))
            .expect("red span");
        assert_eq!(red.style.italic, Some(true));
        assert_eq!(red.style.font_size, Some(14.0));
        assert_eq!(
            GrabBag::fragments_of(&red.style.grab_bag),
            &[
                br#"<w:lang w:val="en-GB"/>"#.to_vec(),
                br#"<w14:glow w14:rad="1"/>"#.to_vec()
            ],
            "root-bound foreign rPr children ride the cell run's grab bag"
        );
        assert_eq!(cell.inline_objects, body.inline_objects);
        assert!(matches!(
            &cell.inline_objects[..],
            [o] if matches!(&o.kind, engine::InlineKind::Image { rel_id, .. } if rel_id == "rId5")
        ));
        assert_eq!(cell.hyperlinks, body.hyperlinks);
        assert_eq!(cell.hyperlinks.len(), 1);
        assert_eq!(cell.fields, body.fields);
        assert_eq!(cell.fields.len(), 1);
        assert_eq!(cell.props, body.props);
        assert_eq!(cell.direct_overrides, body.direct_overrides);
        assert_eq!(cell.source_xml.as_deref(), Some(p.as_bytes()));
        assert!(!cell.dirty);
        assert!(cell.section_end.is_none());
    }

    #[test]
    fn nested_table_recurses() {
        let xml = br#"<w:tbl xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:tblGrid><w:gridCol w:w="2880"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>outer</w:t></w:r></w:p><w:tbl><w:tblGrid><w:gridCol w:w="1440"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>inner</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:tc></w:tr></w:tbl>"#;
        let (_, _, rows) = parse_table_bytes(
            xml,
            &StyleResolver::new(&empty_resolver()),
            &NamespaceScope::default(),
        )
        .expect("parse");
        let cell = &rows[0].cells[0];
        /* `outer` paragraph + nested table block. */
        assert_eq!(cell.blocks.len(), 2);
        assert!(matches!(cell.blocks[0], Block::Paragraph(_)));
        let inner = cell.blocks[1].as_table().expect("nested table");
        assert_eq!(inner.rows.len(), 1);
        assert_eq!(
            inner.rows[0].cells[0]
                .blocks
                .iter()
                .filter_map(Block::as_paragraph)
                .next()
                .unwrap()
                .text,
            "inner"
        );
    }
}
