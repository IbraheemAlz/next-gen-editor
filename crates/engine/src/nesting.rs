//! Issue #378 — the ONE bound on how deeply the document model nests block
//! containers, the model invariant that states it, and the helpers its
//! doors share.
//!
//! Everything that walks the model by recursion — the revision / range /
//! list-marker walkers, the a11y tree, the plain-text and HTML clipboard
//! serializers, the `.docx` writer's regeneration, table layout, and the
//! compiler's own `Clone` / `Drop` / serde of the tree — spends stack per
//! level, and the wasm stack is 1 MiB (`.cargo/config.toml`). A tree nested
//! a few thousand levels deep traps the worker instead of failing with a
//! typed error. So the depth is bounded where a tree ENTERS the model, by
//! the same two numbers everywhere:
//!
//! - [`MAX_TABLE_NESTING`] cells: no block of one story (body, header,
//!   footer, note, text box) sits inside more table cells than this. The
//!   `.docx` reader keeps a table nested deeper as an opaque passthrough
//!   with no rows (`format_docx::parts::table`, issue #111), so its bytes
//!   survive while nothing typed sits below the cap.
//! - [`MAX_TEXT_BOX_NESTING`] text-box stories: a text box in a text box in
//!   a story, at most (the reader's `parts::textbox` cap). Each text-box
//!   story counts its table cells afresh, as the reader does.
//!
//! The doors: the `.docx` reader (both caps, its own walk); `.html` open and
//! HTML paste (`html::from_html_blocks` flattens a table nested past the
//! cap to its rows' text, and [`DocumentTree::insert_rich_blocks`] fits a
//! pasted fragment to the room left at the paste point through
//! [`fit_fragment_at`]); `InsertTable` (engine-wasm refuses past the layout
//! depth, 32, below this cap); `InsertTextBox` (body only); and the
//! crash-recovery snapshot (`Engine::restore` / `Command::Recover` refuse a
//! snapshot whose tree breaks the invariant — [`DocumentTree::nesting_excess`]
//! — with the typed `SnapshotError::NestingTooDeep`: nothing this engine
//! writes can be that deep, so such a snapshot is corrupt or hostile, and
//! the recovery scorer falls back to an older one, #241 / #268; the
//! decoder's own recursion is bounded before it runs, issue #694's
//! `snapshot::MAX_PAYLOAD_DEPTH`). The
//! `rpc_command` and `snapshot_decode` fuzz targets check the invariant
//! after every command and every restore
//! (`Engine::check_invariants_for_fuzzing`), so a new door that forgets it
//! is a fuzz finding, not a trap.
//!
//! Every check here is iterative (an explicit work list): it costs no stack
//! however deep the tree it is handed.

use std::borrow::Cow;
use std::fmt;

use crate::{Block, BlockPath, DocumentTree, InlineObject, Paragraph, PathStep, Table};

/// Issue #378 — the deepest table nesting the document model holds: a block
/// sits inside at most this many table cells of its story. The `.docx`
/// reader's cap (`format_docx::parts::table::MAX_TABLE_NESTING_DEPTH` is
/// this constant): a table nested at this depth keeps its bytes but no
/// rows. Layout draws only `MAX_TABLE_LAYOUT_DEPTH` (engine-wasm, 32) of
/// them as grids and flattens the rest; `InsertTable` stops there too.
pub const MAX_TABLE_NESTING: u32 = 64;

/// Issue #378 — the deepest text-box nesting the model holds: a story's
/// text box may hold one more text box, no deeper (the `.docx` reader's
/// `parts::textbox` cap; commands insert text boxes in the body only).
pub const MAX_TEXT_BOX_NESTING: u32 = 2;

/// Which of the two nesting bounds a tree breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NestingKind {
    /// Table cells inside table cells ([`MAX_TABLE_NESTING`]).
    TableCells,
    /// Text-box stories inside text-box stories ([`MAX_TEXT_BOX_NESTING`]).
    TextBoxes,
}

/// The first place a tree breaks a nesting bound: what nests, and how deep
/// it got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NestingExcess {
    pub kind: NestingKind,
    pub depth: u32,
}

impl NestingExcess {
    /// The bound [`Self::kind`] names.
    pub fn limit(&self) -> u32 {
        match self.kind {
            NestingKind::TableCells => MAX_TABLE_NESTING,
            NestingKind::TextBoxes => MAX_TEXT_BOX_NESTING,
        }
    }
}

impl fmt::Display for NestingExcess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self.kind {
            NestingKind::TableCells => "tables nested",
            NestingKind::TextBoxes => "text boxes nested",
        };
        write!(
            f,
            "{what} {} deep (the document model holds {})",
            self.depth,
            self.limit()
        )
    }
}

/// The first nesting bound the story `blocks` breaks, if any. Iterative.
pub fn blocks_nesting_excess<'a>(
    blocks: impl IntoIterator<Item = &'a Block>,
) -> Option<NestingExcess> {
    /* (block, table cells around it in its story, text boxes around its
    story). Order does not matter for a yes / no answer. */
    let mut work: Vec<(&'a Block, u32, u32)> = blocks.into_iter().map(|b| (b, 0, 0)).collect();
    while let Some((block, cells, boxes)) = work.pop() {
        match block {
            Block::Paragraph(p) => {
                for story in text_box_stories(p) {
                    let inner = boxes + 1;
                    if inner > MAX_TEXT_BOX_NESTING {
                        return Some(NestingExcess {
                            kind: NestingKind::TextBoxes,
                            depth: inner,
                        });
                    }
                    work.extend(story.iter().map(|b| (b, 0, inner)));
                }
            }
            Block::Table(t) => {
                let inner = cells + 1;
                let mut cell_blocks = t.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.blocks);
                let Some(first) = cell_blocks.next() else {
                    continue;
                };
                if inner > MAX_TABLE_NESTING {
                    return Some(NestingExcess {
                        kind: NestingKind::TableCells,
                        depth: inner,
                    });
                }
                work.push((first, inner, boxes));
                work.extend(cell_blocks.map(|b| (b, inner, boxes)));
            }
        }
    }
    None
}

/// The text-box stories anchored in `p`, those of its drawings' shapes
/// (#856) included.
fn text_box_stories(p: &Paragraph) -> impl Iterator<Item = &[Block]> {
    p.inline_objects
        .iter()
        .flat_map(InlineObject::stories)
        .map(|story| story.body.as_slice())
}

/// How many table cells deep the story `blocks` nests its deepest block
/// (0 = no table holds a block). Iterative; text-box stories count apart.
pub fn max_cell_depth(blocks: &[Block]) -> u32 {
    let mut deepest = 0;
    let mut work: Vec<(&Block, u32)> = blocks.iter().map(|b| (b, 0)).collect();
    while let Some((block, cells)) = work.pop() {
        if let Block::Table(t) = block {
            for b in t.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.blocks) {
                deepest = deepest.max(cells + 1);
                work.push((b, cells + 1));
            }
        }
    }
    deepest
}

/// How many table cells deep `path` addresses within its story.
pub fn path_cell_depth(path: &BlockPath) -> u32 {
    path.steps
        .iter()
        .filter(|s| matches!(s, PathStep::Cell { .. }))
        .count() as u32
}

/// Replace every table of `blocks` whose cells would sit more than `room`
/// cells deep by the paragraphs of its cells (document order, nested
/// tables included): the text stays, the grid goes — layout's own
/// flattening past `MAX_TABLE_LAYOUT_DEPTH`, applied at a door. Returns how
/// many tables were flattened. The walk recurses only through tables that
/// stay (at most `room` levels); a flattened subtree is unrolled with an
/// explicit work list, so its own depth costs no stack.
pub fn flatten_tables_beyond(blocks: &mut Vec<Block>, room: u32) -> u32 {
    let mut flattened = 0;
    let old = std::mem::take(blocks);
    for block in old {
        match block {
            Block::Table(t) if room == 0 => {
                if t.rows.iter().all(|r| r.cells.is_empty()) {
                    /* A table with no cells holds nothing that nests. */
                    blocks.push(Block::Table(t));
                } else {
                    flattened += 1;
                    unroll_table(t, blocks);
                }
            }
            Block::Table(mut t) => {
                for cell in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                    flattened += flatten_tables_beyond(&mut cell.blocks, room - 1);
                }
                blocks.push(Block::Table(t));
            }
            paragraph => blocks.push(paragraph),
        }
    }
    flattened
}

/// Push the paragraphs of every cell of `t` (nested tables unrolled in
/// place) onto `out`, in document order, with an explicit work list.
fn unroll_table(t: Table, out: &mut Vec<Block>) {
    /* Reversed, so popping yields document order. */
    let mut work: Vec<Block> = t
        .rows
        .into_iter()
        .flat_map(|r| r.cells)
        .flat_map(|c| c.blocks)
        .collect();
    work.reverse();
    while let Some(block) = work.pop() {
        match block {
            Block::Paragraph(p) => out.push(Block::Paragraph(p)),
            Block::Table(inner) => {
                let mut cell_blocks: Vec<Block> = inner
                    .rows
                    .into_iter()
                    .flat_map(|r| r.cells)
                    .flat_map(|c| c.blocks)
                    .collect();
                cell_blocks.reverse();
                work.extend(cell_blocks);
            }
        }
    }
}

/// `fragment` fitted to the room a paste at `at` leaves: tables that would
/// nest the pasted blocks past [`MAX_TABLE_NESTING`] cells (counting the
/// cells `at` is already in) are flattened to their paragraphs. Borrowed
/// when nothing had to change.
pub fn fit_fragment_at<'a>(fragment: &'a [Block], at: &BlockPath) -> Cow<'a, [Block]> {
    let room = MAX_TABLE_NESTING.saturating_sub(path_cell_depth(at));
    if max_cell_depth(fragment) <= room {
        return Cow::Borrowed(fragment);
    }
    let mut owned = fragment.to_vec();
    flatten_tables_beyond(&mut owned, room);
    Cow::Owned(owned)
}

/// Every paragraph of `blocks` with its full path, in document order —
/// top-level paragraphs and, in place, the paragraphs of every table cell,
/// nested tables included down to [`MAX_TABLE_NESTING`] cells (a deeper
/// table — reachable only past a door — is not entered). Issue #378: an
/// explicit stack, so the walk costs no stack per level. The shared walk
/// behind `has_revisions`, the revision resolver's text pass, the move-range
/// sweep and the #283 range invariant.
pub fn for_each_paragraph_nested<'a>(
    blocks: impl IntoIterator<Item = &'a Block>,
    f: &mut impl FnMut(BlockPath, &'a Paragraph),
) {
    enum Frame<'a> {
        /* A block list: the blocks, the next one to visit, the cells
        around it. */
        Blocks(Vec<&'a Block>, usize, u32),
        /* A table being walked cell by cell: the table, the next cell as
        (row, col), the cells around the table. */
        Cells(&'a Table, usize, usize, u32),
    }
    let mut steps: Vec<PathStep> = Vec::new();
    let mut stack = vec![Frame::Blocks(blocks.into_iter().collect(), 0, 0)];
    while let Some(top) = stack.last_mut() {
        match top {
            Frame::Blocks(list, next, depth) => {
                let Some(&block) = list.get(*next) else {
                    stack.pop();
                    /* A cell's block list pushed its `Cell` step. */
                    if !stack.is_empty() {
                        steps.pop();
                    }
                    continue;
                };
                let (i, depth) = (*next as u32, *depth);
                *next += 1;
                steps.push(PathStep::Block(i));
                match block {
                    Block::Paragraph(p) => {
                        f(
                            BlockPath {
                                steps: steps.clone(),
                            },
                            p,
                        );
                        steps.pop();
                    }
                    Block::Table(t) if depth < MAX_TABLE_NESTING => {
                        /* The `Block` step stays until the table is done. */
                        stack.push(Frame::Cells(t, 0, 0, depth));
                    }
                    Block::Table(_) => {
                        steps.pop();
                    }
                }
            }
            Frame::Cells(t, row, col, depth) => {
                let depth = *depth;
                let table = *t;
                while *row < table.rows.len() && *col >= table.rows[*row].cells.len() {
                    *row += 1;
                    *col = 0;
                }
                let Some(cell) = table.rows.get(*row).and_then(|r| r.cells.get(*col)) else {
                    stack.pop();
                    /* The table's own `Block` step. */
                    steps.pop();
                    continue;
                };
                steps.push(PathStep::Cell {
                    row: *row as u32,
                    col: *col as u32,
                });
                *col += 1;
                stack.push(Frame::Blocks(cell.blocks.iter().collect(), 0, depth + 1));
            }
        }
    }
}

impl DocumentTree {
    /// Issue #1071 — what writing the body down costs, in blocks: those at
    /// every depth, the ones in the cells of its tables included. A paragraph
    /// of much text is one more for every 4 KB (issue #1428). Stops counting
    /// at `most`.
    pub fn written_size(&self, most: usize) -> usize {
        fn count<'a>(blocks: impl Iterator<Item = &'a Block>, most: usize, found: &mut usize) {
            for block in blocks {
                *found += 1;
                if let Block::Paragraph(p) = block {
                    *found += p.text.len() / 4096;
                }
                let Block::Table(table) = block else {
                    continue;
                };
                for cell in table.rows.iter().flat_map(|r| &r.cells) {
                    if *found >= most {
                        return;
                    }
                    count(
                        &mut cell.blocks.iter() as &mut dyn Iterator<Item = _>,
                        most,
                        found,
                    );
                }
            }
        }
        let mut found = 0;
        count(self.blocks.iter(), most, &mut found);
        found.min(most)
    }

    /// Issue #378 — the first nesting bound this document breaks in any of
    /// its stories (body, headers, footers, notes, and the text boxes they
    /// anchor), if any. `None` is the model invariant every door keeps.
    /// Iterative: safe to call on a tree of any depth.
    pub fn nesting_excess(&self) -> Option<NestingExcess> {
        blocks_nesting_excess(self.blocks.iter())
            .or_else(|| {
                self.headers
                    .values()
                    .chain(self.footers.values())
                    .find_map(|b| blocks_nesting_excess(b.iter()))
            })
            .or_else(|| {
                self.footnote_stories
                    .values()
                    .chain(self.endnote_stories.values())
                    .find_map(|n| blocks_nesting_excess(n.body.iter()))
            })
    }

    /// Every paragraph the document holds, in no particular order
    /// ([`Self::for_each_block_anywhere`]).
    pub fn for_each_paragraph_anywhere<'a>(&'a self, f: &mut impl FnMut(&'a Paragraph)) {
        self.for_each_block_anywhere(&mut |block| {
            if let Block::Paragraph(p) = block {
                f(p);
            }
        });
    }

    /// Every block the document holds, in no particular order: body,
    /// headers, footers and notes, each with its table cells and the text
    /// boxes it anchors, at any depth. Iterative, like the checks above.
    pub(crate) fn for_each_block_anywhere<'a>(&'a self, f: &mut dyn FnMut(&'a Block)) {
        let parts = self.headers.values().chain(self.footers.values()).flatten();
        let notes = self
            .footnote_stories
            .values()
            .chain(self.endnote_stories.values())
            .flat_map(|n| &n.body);
        for_each_block_within(self.blocks.iter().chain(parts).chain(notes), f);
    }
}

/// `blocks` and every block in the table cells and the text boxes they hold,
/// in no particular order.
pub(crate) fn for_each_block_within<'a>(
    blocks: impl IntoIterator<Item = &'a Block>,
    f: &mut dyn FnMut(&'a Block),
) {
    let mut work: Vec<&'a Block> = blocks.into_iter().collect();
    while let Some(block) = work.pop() {
        f(block);
        match block {
            Block::Paragraph(p) => work.extend(text_box_stories(p).flatten()),
            Block::Table(t) => {
                let cells = t.rows.iter().flat_map(|r| &r.cells);
                work.extend(cells.flat_map(|c| &c.blocks));
            }
        }
    }
}

/// The paragraphs among them.
pub(crate) fn for_each_paragraph_within<'a>(
    blocks: impl IntoIterator<Item = &'a Block>,
    f: &mut impl FnMut(&'a Paragraph),
) {
    for_each_block_within(blocks, &mut |block| {
        if let Block::Paragraph(p) = block {
            f(p);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InlineKind, TableCell, TableRow, TextBoxStory};

    fn para(text: &str) -> Block {
        Block::Paragraph(Paragraph {
            text: text.to_string(),
            ..Default::default()
        })
    }

    /// A one-cell table holding `blocks`.
    fn wrap(blocks: Vec<Block>) -> Block {
        Block::Table(Table {
            grid: vec![2400],
            rows: vec![TableRow {
                cells: vec![TableCell {
                    blocks,
                    ..Default::default()
                }],
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        })
    }

    /// `levels` one-cell tables, each cell a paragraph `level i` and the
    /// next table, the innermost cell also `extra` — built inside out, no
    /// recursion. The paragraph `level i` sits `i + 1` cells deep.
    fn tower_with(levels: u32, extra: Vec<Block>) -> Block {
        assert!(levels >= 1);
        let mut innermost = vec![para(&format!("level {}", levels - 1))];
        innermost.extend(extra);
        let mut block = wrap(innermost);
        for i in (0..levels - 1).rev() {
            block = wrap(vec![para(&format!("level {i}")), block]);
        }
        block
    }

    fn tower(levels: u32) -> Block {
        tower_with(levels, Vec::new())
    }

    /// A paragraph anchoring a text box whose story is `body`.
    fn boxed(body: Vec<Block>) -> Block {
        Block::Paragraph(Paragraph {
            text: "\u{FFFC}".to_string(),
            inline_objects: vec![crate::InlineObject {
                at: 0,
                kind: InlineKind::TextBox {
                    width_emu: 914_400,
                    height_emu: 914_400,
                    story: Box::new(TextBoxStory {
                        body,
                        ..Default::default()
                    }),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            }],
            ..Default::default()
        })
    }

    /// Runs `f` on a thread with a big stack: building, cloning and
    /// DROPPING a tree thousands of levels deep recurses in the compiler's
    /// own glue. The code under test is iterative and runs inside on a
    /// small stack (`small`).
    fn on_big_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::Builder::new()
            .stack_size(512 << 20)
            .spawn(f)
            .expect("spawn")
            .join()
            .expect("join")
    }

    fn small<T: Send>(f: impl FnOnce() -> T + Send) -> T {
        std::thread::scope(|s| {
            std::thread::Builder::new()
                .stack_size(64 << 10)
                .spawn_scoped(s, f)
                .expect("spawn")
                .join()
                .expect("join")
        })
    }

    #[test]
    fn the_cap_itself_is_inside_the_model_and_one_more_level_is_not() {
        let at_cap = vec![tower(MAX_TABLE_NESTING)];
        assert_eq!(max_cell_depth(&at_cap), MAX_TABLE_NESTING);
        assert_eq!(blocks_nesting_excess(&at_cap), None);
        let past = vec![tower(MAX_TABLE_NESTING + 1)];
        assert_eq!(
            blocks_nesting_excess(&past),
            Some(NestingExcess {
                kind: NestingKind::TableCells,
                depth: MAX_TABLE_NESTING + 1
            })
        );
        /* The reader's opaque table at the cap: present, but no rows. */
        let opaque = tower_with(MAX_TABLE_NESTING, vec![Block::Table(Table::default())]);
        assert_eq!(blocks_nesting_excess(&[opaque]), None);
    }

    #[test]
    fn text_boxes_count_apart_and_nest_two_deep() {
        /* A full tower in the body, another in its text box, another in
        the box's box: each story counts its own cells. */
        let inner_box = boxed(vec![tower(MAX_TABLE_NESTING)]);
        let outer_box = boxed(vec![tower(MAX_TABLE_NESTING), inner_box]);
        let doc = vec![tower(MAX_TABLE_NESTING), outer_box.clone()];
        assert_eq!(blocks_nesting_excess(&doc), None);
        let third = boxed(vec![outer_box]);
        assert_eq!(
            blocks_nesting_excess(&[third]),
            Some(NestingExcess {
                kind: NestingKind::TextBoxes,
                depth: MAX_TEXT_BOX_NESTING + 1
            })
        );
    }

    #[test]
    fn every_story_of_a_document_is_held_to_the_invariant() {
        let mut doc = DocumentTree::from_text("body");
        assert_eq!(doc.nesting_excess(), None);
        doc.footers
            .insert("rIdF".to_string(), vec![tower(MAX_TABLE_NESTING + 1)]);
        assert_eq!(
            doc.nesting_excess().map(|e| e.kind),
            Some(NestingKind::TableCells)
        );
    }

    /// A 100 000-level tower: the check runs on a 64 KiB stack.
    #[test]
    fn the_check_is_iterative_on_a_hostile_depth() {
        on_big_stack(|| {
            let doc = vec![tower(100_000)];
            let excess = small(|| blocks_nesting_excess(&doc));
            assert_eq!(excess.map(|e| e.depth), Some(MAX_TABLE_NESTING + 1));
            let deepest = small(|| max_cell_depth(&doc));
            assert_eq!(deepest, 100_000);
            let mut seen = 0usize;
            small(|| for_each_paragraph_nested(&doc, &mut |_, _| seen += 1));
            /* The walk enters the tables whose cells sit within the cap:
            level 0 ..= level 63. */
            assert_eq!(seen, MAX_TABLE_NESTING as usize);
        });
    }

    #[test]
    fn a_fragment_flattens_to_the_room_left_and_keeps_its_text() {
        on_big_stack(|| {
            let fragment = vec![para("before"), tower(5_000), para("after")];
            /* At the cap's edge minus 3 cells: room for 61 more. */
            let mut at = BlockPath::top(0);
            for _ in 0..3 {
                at = at.push(PathStep::Cell { row: 0, col: 0 });
                at = at.push(PathStep::Block(0));
            }
            /* The deep copy of an over-deep fragment recurses in `Clone`
            (a fragment past the cap reaches this only past the HTML
            door), so the fit runs on this big stack; the walks below
            do not need it. */
            let fitted = fit_fragment_at(&fragment, &at).into_owned();
            assert_eq!(max_cell_depth(&fitted), MAX_TABLE_NESTING - 3);
            let mut texts = Vec::new();
            small(|| {
                for_each_paragraph_nested(&fitted, &mut |_, p| texts.push(p.text.clone()));
            });
            assert_eq!(texts.len(), 5_000 + 2, "every paragraph survives");
            assert_eq!(texts.first().map(String::as_str), Some("before"));
            assert_eq!(texts.last().map(String::as_str), Some("after"));
            assert_eq!(texts[1], "level 0");
            assert_eq!(texts[5_000], "level 4999");
            /* A shallow fragment is not copied. */
            let shallow = vec![tower(2)];
            assert!(matches!(fit_fragment_at(&shallow, &at), Cow::Borrowed(_)));
        });
    }

    #[test]
    fn the_explicit_stack_walk_keeps_document_order_and_paths() {
        let blocks = vec![
            para("a"),
            Block::Table(Table {
                rows: vec![TableRow {
                    cells: vec![
                        TableCell {
                            blocks: vec![para("b"), wrap(vec![para("c")])],
                            ..Default::default()
                        },
                        TableCell {
                            blocks: vec![para("d")],
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                }]
                .into(),
                ..Default::default()
            }),
            para("e"),
        ];
        let mut seen = Vec::new();
        for_each_paragraph_nested(&blocks, &mut |path, p| seen.push((p.text.clone(), path)));
        let cell = |row, col| PathStep::Cell { row, col };
        let b = PathStep::Block;
        assert_eq!(
            seen,
            vec![
                ("a".to_string(), BlockPath { steps: vec![b(0)] }),
                (
                    "b".to_string(),
                    BlockPath {
                        steps: vec![b(1), cell(0, 0), b(0)]
                    }
                ),
                (
                    "c".to_string(),
                    BlockPath {
                        steps: vec![b(1), cell(0, 0), b(1), cell(0, 0), b(0)]
                    }
                ),
                (
                    "d".to_string(),
                    BlockPath {
                        steps: vec![b(1), cell(0, 1), b(0)]
                    }
                ),
                ("e".to_string(), BlockPath { steps: vec![b(2)] }),
            ]
        );
    }
}
