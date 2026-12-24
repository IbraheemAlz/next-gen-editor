//! Issue #1356 — one table made two.

use super::*;
use crate::envelope::Enveloped;
use crate::{
    BodyFragment, BodyPassthrough, CellProperties, CommentRange, TableCell, TableRow, VMergeRole,
};

fn para(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.to_owned(),
        ..Default::default()
    })
}

/// A table of one column, a row for each of `rows`; `^` goes on in the cell
/// above.
fn table(rows: &[&str]) -> Table {
    let row = |(n, text): (usize, &&str)| TableRow {
        cells: vec![TableCell {
            props: CellProperties {
                v_merge: match *text {
                    "^" => VMergeRole::Continue,
                    _ if rows.get(n + 1) == Some(&"^") => VMergeRole::Restart,
                    _ => VMergeRole::None,
                },
                ..Default::default()
            },
            blocks: vec![para(text)],
            ..Default::default()
        }],
        ..Default::default()
    };
    Table {
        grid: vec![2000],
        rows: rows.iter().enumerate().map(row).collect(),
        ..Default::default()
    }
}

fn doc(blocks: Vec<Block>) -> DocumentTree {
    let mut d = DocumentTree::new();
    d.blocks = blocks.into_iter().collect();
    d
}

fn words(block: &Block) -> String {
    match block {
        Block::Paragraph(p) => p.text.clone(),
        Block::Table(t) => {
            let cells = t.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.blocks);
            format!("[{}]", cells.map(words).collect::<Vec<_>>().join(" "))
        }
    }
}

fn read<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> String {
    let blocks = blocks.into_iter().map(words);
    blocks.collect::<Vec<_>>().join("|")
}

fn cell(table: u32, row: u32, offset: u32) -> LogicalPos {
    let path = BlockPath::top(table).push(PathStep::Cell { row, col: 0 });
    LogicalPos::new(path.push(PathStep::Block(0)), offset)
}

fn split(d: &DocumentTree, row: u32) -> (DocumentTree, LogicalPos) {
    d.split_table(&BlockPath::top(1), row).expect("splits")
}

#[test]
fn the_rows_from_there_on_are_a_table_of_their_own() {
    let mut whole = table(&["1", "2", "3", "4", "5"]);
    whole.props.table_style_id = Some("GridTable4-Accent1".to_owned());
    whole.props.bidi_visual = true;
    let mut d = doc(vec![para("a"), Block::Table(whole.clone()), para("b")]);
    /* One comment below the cut, one across it, one behind the table. */
    for (id, start, end) in [
        (1, cell(1, 3, 0), cell(1, 3, 1)),
        (2, cell(1, 1, 0), cell(1, 4, 1)),
        (
            3,
            LogicalPos::new(BlockPath::top(2), 0),
            LogicalPos::new(BlockPath::top(2), 1),
        ),
    ] {
        d.comment_ranges.push(CommentRange { id, start, end });
    }
    let (out, line) = split(&d, 2);
    assert_eq!(read(&out.blocks), "a|[1 2]||[3 4 5]|b");
    assert_eq!(line, LogicalPos::new(BlockPath::top(2), 0));
    for n in [1, 3] {
        let part = out.table_at_path(&BlockPath::top(n)).expect("a table");
        assert_eq!((&part.props, &part.grid), (&whole.props, &whole.grid));
    }
    let places: Vec<_> = out
        .comment_ranges
        .iter()
        .map(|r| (r.start.clone(), r.end.clone()))
        .collect();
    let behind = |offset| LogicalPos::new(BlockPath::top(4), offset);
    assert_eq!(
        places,
        [
            (cell(3, 1, 0), cell(3, 1, 1)),
            (cell(1, 1, 0), cell(3, 2, 1)),
            (behind(0), behind(1)),
        ]
    );
    for row in [5, 9] {
        let none = d.split_table(&BlockPath::top(1), row).err();
        assert_eq!(none, Some(ConvertRefusal::NoTable));
    }
}

#[test]
fn at_the_first_row_a_line_comes_in_front() {
    let d = doc(vec![para("a"), Block::Table(table(&["1", "2"])), para("b")]);
    let (out, line) = split(&d, 0);
    assert_eq!(read(&out.blocks), "a||[1 2]|b");
    assert_eq!(line, LogicalPos::new(BlockPath::top(1), 0));
}

#[test]
fn a_merged_cell_goes_on_in_the_second_table() {
    let d = doc(vec![
        para("a"),
        Block::Table(table(&["1", "2", "^", "^"])),
        para("b"),
    ]);
    let (out, _) = split(&d, 3);
    let merges = |n| {
        let t = out.table_at_path(&BlockPath::top(n)).expect("a table");
        let roles = t.rows.iter().map(|r| r.cells[0].props.v_merge);
        roles.collect::<Vec<_>>()
    };
    assert_eq!(
        merges(1),
        [VMergeRole::None, VMergeRole::Restart, VMergeRole::Continue]
    );
    assert_eq!(merges(3), [VMergeRole::Restart]);
    for n in [1, 3] {
        let t = out.table_at_path(&BlockPath::top(n)).expect("a table");
        assert_eq!(t.shape_defect_count(), 0);
    }
}

#[test]
fn in_a_cell_and_from_the_right() {
    let mut inner = table(&["1", "2"]);
    if let Some(Block::Paragraph(p)) = inner.rows[1].cells[0].blocks.first() {
        let mut p = p.clone();
        p.direct_overrides.direction = Some(TextDirection::Rtl);
        inner.rows.get_mut(1).expect("a row").cells[0].blocks = vec![Block::Paragraph(p)];
    }
    let mut outer = table(&["x"]);
    let holder = &mut outer.rows.get_mut(0).expect("a row").cells[0];
    holder.blocks = vec![para("x"), Block::Table(inner), para("y")];
    let d = doc(vec![Block::Table(outer), para("b")]);
    let holder = BlockPath::top(0).push(PathStep::Cell { row: 0, col: 0 });
    let (out, line) = d
        .split_table(&holder.clone().push(PathStep::Block(1)), 1)
        .expect("splits");
    assert_eq!(read(&out.blocks), "[x [1]  [2] y]|b");
    assert_eq!(line.path, holder.push(PathStep::Block(2)));
    let line = out.paragraph_at_path(&line.path).expect("the line");
    assert_eq!(line.direct_overrides.direction, Some(TextDirection::Rtl));
}

#[test]
fn a_control_around_rows_is_not_cut_and_one_around_the_table_holds_both() {
    let open = |id| BodyFragment::Open {
        id,
        open_xml: b"<w:sdt><w:sdtContent>".to_vec(),
        close_xml: b"</w:sdtContent></w:sdt>".to_vec(),
    };
    let around = |before: Vec<BodyFragment>, after: Vec<BodyFragment>| {
        Some(Box::new(BodyPassthrough {
            before,
            after,
            placeholders: Vec::new(),
        }))
    };
    let mut held = table(&["1", "2", "3"]);
    held.body_xml = around(vec![open(1)], vec![BodyFragment::Close { id: 1 }]);
    let d = doc(vec![para("a"), Block::Table(held.clone()), para("b")]);
    let (out, _) = split(&d, 1);
    let first = out.blocks[1].body_xml().expect("its start");
    let last = out.blocks[3].body_xml().expect("its end");
    assert_eq!((first.before.len(), first.after.len()), (1, 0));
    assert_eq!((last.before.len(), last.after.len()), (0, 1));

    let mut row = |r: usize, body| {
        *held.rows.get_mut(r).expect("a row").slot() = body;
    };
    row(1, around(vec![open(2)], Vec::new()));
    row(2, around(Vec::new(), vec![BodyFragment::Close { id: 2 }]));
    let d = doc(vec![para("a"), Block::Table(held), para("b")]);
    let cut = |row| d.split_table(&BlockPath::top(1), row).err();
    assert_eq!(cut(2), Some(ConvertRefusal::Control));
    assert_eq!(cut(1), None);
}
