//! Issue #198 — tables in cells and the rows that head a table, in the screen
//! reader's copy. The twin in the page is `ts/e2e/a11y-nested-tables.spec.ts`.

use super::a11y_review_tests::{Mirror, lines, ok, select, typed};
use super::caret_reading_tests::paragraphs;
use super::nested_table_hit_tests::tower_doc;
use super::story_tab_tests::engine_with;
use super::*;
use bridge::{A11yTable, PathStep};

/// The start of a paragraph: its body block, then row, column and block of
/// every cell around it.
fn at(top: u32, cells: &[(u32, u32, u32)]) -> BridgeLogicalPos {
    let mut steps = vec![PathStep::Block { idx: top }];
    for &(row, col, idx) in cells {
        steps.extend([PathStep::Cell { row, col }, PathStep::Block { idx }]);
    }
    BridgeLogicalPos {
        path: BridgeBlockPath { steps },
        offset: 0,
    }
}

fn say(e: &mut Engine, place: BridgeLogicalPos, text: &str) {
    ok(e, select(place.clone(), place));
    typed(e, text);
}

/// The tables among `nodes`.
fn tables(nodes: &[A11yNode]) -> Vec<&A11yTable> {
    nodes
        .iter()
        .filter_map(|n| match n {
            A11yNode::Table(t) => Some(t),
            _ => None,
        })
        .collect()
}

#[test]
fn a_table_in_a_cell_is_read_in_its_cell() {
    let mut e = engine_with(paragraphs("before\nafter"));
    let (path, rows, cols) = (at(1, &[]).path, 2, 2);
    let table = Command::InsertTable {
        at: path,
        rows,
        cols,
    };
    ok(&mut e, table);
    say(&mut e, at(1, &[(0, 0, 0)]), "outer");
    ok(&mut e, select(at(1, &[(0, 1, 0)]), at(1, &[(0, 1, 0)])));
    let (rows, cols) = (1, 2);
    ok(&mut e, Command::InsertTableAtCaret { rows, cols });
    let host = e.undo.current().blocks[1].as_table().expect("the table");
    let inner = host.rows[0].cells[1].blocks.iter();
    let inner = inner.take_while(|b| b.as_table().is_none()).count() as u32;
    let cell = |col| at(1, &[(0, 1, inner), (0, col, 0)]);
    say(&mut e, cell(0), "tea");
    say(&mut e, cell(1), "coffee");
    let mut m = Mirror::of(&mut e);
    let told = lines(&m.nodes);
    let told: Vec<&str> = told
        .iter()
        .map(String::as_str)
        .filter(|l| !l.is_empty())
        .collect();
    assert_eq!(told, ["before", "outer", "tea", "coffee", "after"]);
    let [host] = tables(&m.nodes)[..] else {
        panic!("one table in the body");
    };
    let [nested] = tables(&host.rows[0].cells[1].nodes)[..] else {
        panic!("one table in the cell");
    };
    assert_eq!((nested.rows.len(), nested.rows[0].cells.len()), (1, 2));

    /* A letter in it sends the row around it and reads no other block. */
    ok(&mut e, select(cell(1), cell(1)));
    typed(&mut e, "a ");
    let patches = m.follow(&mut e);
    let rows = |p: &A11yPatch| {
        matches!(
            p,
            A11yPatch::Rows {
                index: 1,
                from: 0,
                removed: 1,
                ..
            }
        )
    };
    assert!(patches.len() == 1 && rows(&patches[0]), "{patches:#?}");
    assert_eq!(e.a11y_cache.as_ref().unwrap().read, 1);
    /* A block above moves the whole of it. */
    ok(&mut e, select(at(0, &[]), at(0, &[])));
    m.after(&mut e, Command::SplitParagraph { at: None });
    m.after(&mut e, Command::Undo);
}

#[test]
fn the_rows_repeated_on_every_page_head_their_columns() {
    let mut e = engine_with(DocumentTree::from_text("before"));
    let (table_path, rows, cols) = (at(0, &[]).path, 3, 2);
    let table = Command::InsertTable {
        at: table_path.clone(),
        rows,
        cols,
    };
    ok(&mut e, table);
    let mut m = Mirror::of(&mut e);
    let heads = |m: &Mirror| -> Vec<bool> {
        let t = tables(&m.nodes)[0];
        t.rows.iter().map(|r| r.header).collect()
    };
    let head = |from, to, on| Command::SetTableProperties {
        table_path: table_path.clone(),
        patch: bridge::TablePropertiesPatch {
            rows: Some(bridge::TableRowsPatch {
                from,
                to,
                header: Some(on),
                ..Default::default()
            }),
            ..Default::default()
        },
    };
    assert_eq!(heads(&m), [false; 3]);
    m.after(&mut e, head(0, 1, true));
    assert_eq!(heads(&m), [true, true, false]);
    /* Only those from the first row on. */
    m.after(&mut e, head(0, 0, false));
    assert_eq!(heads(&m), [false; 3]);
    /* Nothing is left that they could head. */
    m.after(&mut e, head(0, 2, true));
    assert_eq!(heads(&m), [false; 3]);
}

/// Tables in tables are read as deep as they are laid out.
#[test]
fn a_tower_of_tables_ends() {
    let e = engine_with(tower_doc(40));
    let mut nodes = e.build_a11y_nodes();
    let mut deep = 0;
    while let Some(i) = nodes.iter().position(|n| matches!(n, A11yNode::Table(_))) {
        let A11yNode::Table(t) = nodes.swap_remove(i) else {
            unreachable!()
        };
        deep += 1;
        nodes = t
            .rows
            .into_iter()
            .flat_map(|r| r.cells)
            .flat_map(|c| c.nodes)
            .collect();
    }
    assert_eq!(deep, MAX_TABLE_LAYOUT_DEPTH);
}
