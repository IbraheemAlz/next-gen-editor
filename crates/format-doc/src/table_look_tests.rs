//! What a row says of its cells beside their borders and widths (issue #624),
//! over files built in memory.

use engine::{
    Block, CellTextDirection, CellWidth, FloatAlign, GrabBag, Table, TableAnchor, TableOffset,
    TablePosition, TextDistance,
};

use crate::describe::assert_survives_a_save;
use crate::test_builder::{DocSpec, Para, build, sprm};
use crate::{NotImported, read_doc};

/// The table of a document with `rows`, each two cells with the row's
/// modifiers, after a save.
#[track_caller]
fn table(rows: &[Vec<u8>]) -> Table {
    let mut paragraphs = Vec::new();
    for row in rows {
        for text in ["one", "two"] {
            paragraphs.push(Para::cell(text, Vec::new()));
        }
        let mut tap = sprm::def_table(&[0, 2000, 4000], &[]);
        tap.extend(row);
        paragraphs.push(Para::row_end(tap));
    }
    paragraphs.push(Para::plain("After"));
    let import = read_doc(&build(&DocSpec::new(paragraphs))).expect("the built document imports");
    assert_eq!(import.not_imported, Vec::<NotImported>::new());
    let d = assert_survives_a_save(&import.document);
    match d.blocks.iter().next() {
        Some(Block::Table(t)) => Table::clone(t),
        other => panic!("a table, not {other:?}"),
    }
}

/// The table's spacing is the first row's; a row with another one, or none,
/// says so itself.
#[test]
fn cells_keep_their_distance() {
    let t = table(&[
        sprm::cell_spacing(60),
        sprm::cell_spacing(60),
        sprm::cell_spacing(15),
        Vec::new(),
    ]);
    assert_eq!(t.props.cell_spacing, Some(CellWidth::Dxa(60)));
    let own: Vec<_> = t.rows.iter().map(|r| r.props.cell_spacing).collect();
    let row = |tw| Some(CellWidth::Dxa(tw));
    assert_eq!(own, [None, None, row(15), row(0)]);
}

#[test]
fn text_of_a_cell_keeps_its_direction_and_its_line() {
    let t = table(&[
        [sprm::text_flow(0, 1, 1), sprm::fit_in_one_line(1)].concat(),
        /* No cell of the row is meant, or no direction there is. */
        [sprm::text_flow(7, 9, 3), sprm::text_flow(0, 2, 99)].concat(),
    ]);
    let looks: Vec<_> = t
        .rows
        .iter()
        .flat_map(|r| r.cells.iter().map(|c| c.props.text))
        .collect();
    assert_eq!(looks[0].direction, Some(CellTextDirection::TbRl));
    assert_eq!((looks[0].fit, looks[0].no_wrap), (None, None));
    assert_eq!(looks[1].direction, None);
    assert_eq!((looks[1].fit, looks[1].no_wrap), (Some(true), Some(true)));
    assert!(looks[2..].iter().all(|l| l.is_silent()));
}

/// A table beside the text stands where the file says. Rows at another place
/// are another table.
#[test]
fn a_table_keeps_its_place_beside_the_text() {
    let place = |x, y| {
        /* Down from the paragraph, across from the margin. */
        let from = 2 << 4 | 1 << 6;
        [
            sprm::table_place(from, x, y),
            sprm::table_room([180, 181, 30, 40]),
        ]
        .concat()
    };
    let t = table(&[place(-4, 241), place(-4, 241), place(-4, 242)]);
    assert_eq!(t.rows.len(), 2);
    let expected = TablePosition {
        h_anchor: TableAnchor::Margin,
        h: TableOffset::Align(FloatAlign::Center),
        v_anchor: TableAnchor::Text,
        v: TableOffset::Twips(241),
        from_text: TextDistance {
            left: 180,
            right: 181,
            top: 30,
            bottom: 40,
        },
        apart: true,
    };
    assert_eq!(t.props.position, Some(expected));
    let page = table(&[sprm::table_place(1 << 4 | 2 << 6, 721, -12)]).props;
    let expected = TablePosition {
        h_anchor: TableAnchor::Page,
        h: TableOffset::Twips(721),
        v_anchor: TableAnchor::Page,
        v: TableOffset::Align(FloatAlign::Bottom),
        ..TablePosition::default()
    };
    assert_eq!(page.position, Some(expected));
}

/// Without a place down the page a table stands in the text.
#[test]
fn a_table_in_the_text_has_no_place() {
    for place in [Vec::new(), sprm::table_place(0xFF, 500, 0)] {
        assert_eq!(table(&[place]).props.position, None);
    }
}

/// That the empty paragraph of a cell makes no row high is kept for Word.
#[test]
fn a_cell_without_a_mark_stays_one() {
    let t = table(&[sprm::hide_mark(1)]);
    let bags = t.rows[0].cells.iter().map(|c| &c.props.grab_bag);
    let kept: Vec<_> = bags.map(|bag| GrabBag::fragments_of(bag).len()).collect();
    assert_eq!(kept, [0, 1]);
    let last = GrabBag::fragments_of(&t.rows[0].cells[1].props.grab_bag);
    assert_eq!(last[0], b"<w:hideMark/>");
}
