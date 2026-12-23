//! Issues #637 / #638 — the ONE "first / last caret home" descent
//! (`first_paragraph_in_blocks` / `last_paragraph_in_blocks`): it skips a
//! vertically merged continuation cell (its content is never laid out),
//! is bounded like every other deep walk, and resolves a story that ENDS
//! in a table into that table.

use crate::{
    Block, BlockPath, CellProperties, DocumentTree, LogicalPos, MAX_TABLE_NESTING, Paragraph,
    PathStep, RowDelete, Table, TableCell, TableRow, VMergeRole,
};

fn para(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.to_string(),
        ..Default::default()
    })
}

fn cell(text: &str, v_merge: VMergeRole) -> TableCell {
    TableCell {
        props: CellProperties {
            v_merge,
            ..Default::default()
        },
        blocks: vec![para(text)],
        ..Default::default()
    }
}

fn table(rows: Vec<Vec<TableCell>>) -> Table {
    Table {
        grid: vec![2000; rows[0].len()],
        rows: rows
            .into_iter()
            .map(|cells| TableRow {
                cells,
                ..Default::default()
            })
            .collect(),
        dirty: true,
        ..Default::default()
    }
}

fn doc(blocks: Vec<Block>) -> DocumentTree {
    let mut d = DocumentTree::new();
    d.blocks = blocks.into_iter().collect();
    d
}

fn in_cell(block: u32, row: u32, col: u32) -> BlockPath {
    BlockPath::top(block)
        .push(PathStep::Cell { row, col })
        .push(PathStep::Block(0))
}

/// `a0 | M` over `a1 | (merged)` over `a2 | (merged)`: the letterhead
/// shape, a right-hand column merged over every row.
fn right_column_merged() -> Table {
    table(vec![
        vec![cell("a0", VMergeRole::None), cell("M", VMergeRole::Restart)],
        vec![cell("a1", VMergeRole::None), cell("", VMergeRole::Continue)],
        vec![cell("a2", VMergeRole::None), cell("", VMergeRole::Continue)],
    ])
}

#[test]
fn the_last_paragraph_is_never_in_a_merged_continuation() {
    let d = doc(vec![Block::Table(right_column_merged())]);
    assert_eq!(d.path_to_last_paragraph_deep(), Some(in_cell(0, 2, 0)));
    assert_eq!(d.path_to_first_paragraph_deep(), Some(in_cell(0, 0, 0)));

    /* The last ROW holds nothing but continuations: up to the row above. */
    let d = doc(vec![Block::Table(table(vec![
        vec![
            cell("x", VMergeRole::Restart),
            cell("y", VMergeRole::Restart),
        ],
        vec![
            cell("", VMergeRole::Continue),
            cell("", VMergeRole::Continue),
        ],
    ]))]);
    assert_eq!(d.path_to_last_paragraph_deep(), Some(in_cell(0, 0, 1)));

    /* A continuation with nothing above it (a damaged grid) at the head:
    the first laid-out cell. */
    let d = doc(vec![Block::Table(table(vec![vec![
        cell("ghost", VMergeRole::Continue),
        cell("real", VMergeRole::None),
    ]]))]);
    assert_eq!(d.path_to_first_paragraph_deep(), Some(in_cell(0, 0, 1)));
}

/// A cell whose content ends (starts) with such a table: the cell's
/// bounds (Tab's cell span, a double-Ctrl+A) resolve the same way.
#[test]
fn cell_bounds_skip_merged_continuations_of_a_nested_table() {
    let mut host = cell("intro", VMergeRole::None);
    host.blocks.push(Block::Table(right_column_merged()));
    let d = doc(vec![Block::Table(table(vec![vec![host]]))]);
    let host_path = BlockPath::top(0).push(PathStep::Cell { row: 0, col: 0 });
    let last = host_path
        .clone()
        .push(PathStep::Block(1))
        .push(PathStep::Cell { row: 2, col: 0 })
        .push(PathStep::Block(0));
    assert_eq!(
        d.cell_paragraph_bounds(&host_path),
        Some((host_path.push(PathStep::Block(0)), last))
    );
}

/// The descent is bounded by [`MAX_TABLE_NESTING`] like the walks
/// it must agree with: a tower past the bound ends at the deepest
/// paragraph the bound reaches, without recursing further.
#[test]
fn the_descent_is_bounded() {
    let tower = |levels: u32| {
        let mut inner = para("deepest");
        for i in 0..levels {
            let mut c = cell(&format!("level {i}"), VMergeRole::None);
            c.blocks.push(inner);
            inner = Block::Table(table(vec![vec![c]]));
        }
        doc(vec![inner])
    };
    let text_at =
        |d: &DocumentTree, p: BlockPath| d.paragraph_at_path(&p).expect("a paragraph").text.clone();
    let d = tower(MAX_TABLE_NESTING);
    let last = d.path_to_last_paragraph_deep().expect("last");
    assert_eq!(text_at(&d, last), "deepest");
    let d = tower(MAX_TABLE_NESTING + 40);
    let last = d.path_to_last_paragraph_deep().expect("last");
    assert_eq!(last.steps.len() as u32, 2 * MAX_TABLE_NESTING + 1);
    assert_eq!(text_at(&d, last), "level 40");
}

/// Select All over a story that ends in a table, then Delete: the whole
/// table goes with the text before it — also when the table's last row
/// holds nothing but continuations of the merge the selection ends in.
#[test]
fn deleting_from_the_story_start_to_its_end_removes_a_trailing_table() {
    let whole_last_row = table(vec![
        vec![cell("k", VMergeRole::None), cell("l", VMergeRole::None)],
        vec![
            cell("x", VMergeRole::Restart),
            cell("y", VMergeRole::Restart),
        ],
        vec![
            cell("", VMergeRole::Continue),
            cell("", VMergeRole::Continue),
        ],
    ]);
    for t in [right_column_merged(), whole_last_row] {
        let d = doc(vec![para("before"), Block::Table(t)]);
        let end = d.path_to_last_paragraph_deep().expect("last");
        let len = d.paragraph_at_path(&end).expect("last").text.len() as u32;
        let (out, caret) = d.delete_range_at(
            LogicalPos::new(BlockPath::top(0), 0),
            LogicalPos::new(end, len),
            RowDelete::Remove,
        );
        assert_eq!(out.blocks.len(), 1, "one empty paragraph is left");
        assert!(matches!(&out.blocks[0], Block::Paragraph(p) if p.text.is_empty()));
        assert_eq!(caret, LogicalPos::new(BlockPath::top(0), 0));
    }
}
