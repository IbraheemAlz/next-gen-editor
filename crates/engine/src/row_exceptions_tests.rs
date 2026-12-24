use crate::*;

fn line(size: u16, color: [u8; 4]) -> Option<BorderStroke> {
    Some(BorderStroke {
        style: BorderStyle::Single,
        size_eighth_pt: size,
        color: Some(color),
        ..Default::default()
    })
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn all(size: u16, color: [u8; 4]) -> CellBorders {
    CellBorders {
        top: line(size, color),
        left: line(size, color),
        bottom: line(size, color),
        right: line(size, color),
        inside_h: line(size, color),
        inside_v: line(size, color),
        ..Default::default()
    }
}

/// Three rows of two cells with red lines; the middle row says `own`.
fn table(own: RowExceptions) -> Table {
    let doc = DocumentTree::from_text("x").insert_table(BlockPath::top(1), 3, 2);
    let mut t = doc.table_at_path(&BlockPath::top(1)).unwrap().clone();
    t.props.table_style_id = None;
    t.props.borders = Some(all(4, RED));
    t.props.cell_margins.left_twips = Some(100);
    t.rows[1].props.exceptions = Some(Box::new(own));
    t
}

fn format(t: &Table) -> TableFormat {
    resolve_table_format(t, &DocumentTree::from_text(""))
}

#[test]
fn a_row_has_its_own_lines_margins_and_fill() {
    let own = RowExceptions {
        borders: Some(CellBorders {
            left: line(12, BLUE),
            inside_v: line(12, BLUE),
            ..Default::default()
        }),
        shading: Some(BLUE),
        props: StyledTableProps {
            cell_margins: CellMargins {
                left_twips: Some(400),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let t = table(own);
    let look = format(&t);
    let cell = |r, c| look.cell(r, c).unwrap();
    let color = |s: &Option<BorderStroke>| s.as_ref().unwrap().color.unwrap();
    /* What it says, the rest is the table's. */
    assert_eq!(color(&cell(1, 0).borders.left), BLUE);
    assert_eq!(color(&cell(1, 0).borders.right), BLUE);
    assert_eq!(color(&cell(1, 1).borders.right), RED);
    assert_eq!(color(&cell(1, 0).borders.top), RED);
    assert_eq!(cell(1, 1).margins.left_twips, 400);
    assert_eq!(cell(1, 1).shading, Some(BLUE));
    for r in [0, 2] {
        assert_eq!(color(&cell(r, 0).borders.left), RED);
        assert_eq!(cell(r, 0).margins.left_twips, 100);
        assert_eq!(cell(r, 0).shading, None);
    }
    /* One cell read alone says the same. */
    let doc = DocumentTree::from_text("");
    for (r, c) in [(0, 0), (1, 0), (1, 1), (2, 1)] {
        let (shown, _) = resolve_cell_borders(&t, r, c, &doc).unwrap();
        assert_eq!(shown, cell(r, c).borders, "({r}, {c})");
        assert_eq!(resolve_cell_shading(&t, r, c, &doc), cell(r, c).shading);
        assert_eq!(doc.cell_margins_of(&t, r, c), cell(r, c).margins);
    }
    /* The cell's own words stand over them. */
    let mut t = t;
    t.rows[1].cells[0].props.shading = Some(RED);
    t.rows[1].cells[0].props.borders = Some(CellBorders {
        left: line(4, RED),
        ..Default::default()
    });
    let look = format(&t);
    assert_eq!(look.cell(1, 0).unwrap().shading, Some(RED));
    assert_eq!(color(&look.cell(1, 0).unwrap().borders.left), RED);
}

#[test]
fn a_row_has_a_place_only_where_it_differs() {
    let at = |own: StyledTableProps, jc: Option<Alignment>, table_jc: Option<Alignment>| {
        let mut t = table(RowExceptions {
            props: own,
            ..Default::default()
        });
        t.props.alignment = table_jc;
        t.props.indent_twips = 200;
        t.rows[1].props.alignment = jc;
        let look = format(&t);
        assert_eq!((look.row(0).place, look.row(2).place), (None, None));
        look.row(1).place
    };
    let place = |alignment, indent_twips| {
        Some(RowPlace {
            alignment,
            indent_twips,
        })
    };
    let none = StyledTableProps::default();
    let indent = StyledTableProps {
        indent_twips: Some(700),
        ..none
    };
    let center = Some(Alignment::Center);
    assert_eq!(at(none, None, None), None);
    assert_eq!(
        at(none, center, center),
        None,
        "as Word writes a centred table"
    );
    assert_eq!(at(none, center, None), place(Alignment::Center, 0));
    assert_eq!(at(indent, None, None), place(Alignment::Start, 700));
    assert_eq!(at(indent, None, center), None, "no indent in the middle");
    let start = Some(Alignment::Start);
    assert_eq!(at(none, start, center), place(Alignment::Start, 200));
}

/// Placing the table, or giving its cells margins, is for all of its rows.
#[test]
fn the_rows_go_with_their_table() {
    let mut row = RowExceptions {
        props: StyledTableProps {
            alignment: Some(Alignment::End),
            indent_twips: Some(300),
            cell_margins: CellMargins {
                left_twips: Some(400),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let children = [
        &br#"<w:jc w:val="right"/>"#[..],
        br#"<w:tblInd w:w="300" w:type="dxa"/>"#,
        br#"<w:tblCellMar><w:left w:w="400" w:type="dxa"/></w:tblCellMar>"#,
        br#"<w:tblLook w:val="0000"/>"#,
    ];
    row.children.fragments = children.map(<[u8]>::to_vec).to_vec();
    let mut t = table(row);
    t.rows[0].props.alignment = Some(Alignment::Center);
    let bag = &mut t.rows[0].props.grab_bag;
    GrabBag::push_into(bag, br#"<w:jc w:val="center"/>"#.to_vec());
    let mut doc = DocumentTree::from_text("x").insert_table(BlockPath::top(1), 3, 2);
    let at = BlockPath::top(1);
    *doc.blocks.get_mut(1).unwrap() = Block::Table(t);
    let edit = |edit: TablePropsEdit| {
        let done = doc.try_edit_table_props(&at, &edit).expect("a change");
        done.table_at_path(&at).unwrap().clone()
    };
    /* "Left" for a table that stands there already: its rows follow. */
    let left = edit(TablePropsEdit {
        alignment: Some(Alignment::Start),
        ..Default::default()
    });
    assert!((0..3).all(|r| format(&left).row(r).place.is_none()));
    assert!(left.rows[0].props.grab_bag.is_none());
    let own = left.rows[1].props.exceptions.as_ref().unwrap();
    assert_eq!(own.children.fragments, children[2..].to_vec());
    let margins = edit(TablePropsEdit {
        cell_margins: Some(CellMargins {
            left_twips: Some(50),
            ..Default::default()
        }),
        ..Default::default()
    });
    assert_eq!(format(&margins).cell(1, 0).unwrap().margins.left_twips, 50);
    let own = margins.rows[1].props.exceptions.as_ref().unwrap();
    assert_eq!(own.children.fragments.len(), 3);
    /* Anything else leaves them alone. */
    let look = edit(TablePropsEdit {
        bidi_visual: Some(true),
        ..Default::default()
    });
    assert_eq!(
        look.rows[1]
            .props
            .exceptions
            .as_ref()
            .unwrap()
            .children
            .fragments
            .len(),
        4
    );
}

/// A row put in beside one with a look and a place of its own has them too.
#[test]
fn a_new_row_looks_like_its_neighbour() {
    let mut t = table(RowExceptions {
        shading: Some(BLUE),
        ..Default::default()
    });
    t.rows[1].props.alignment = Some(Alignment::Center);
    GrabBag::push_into(
        &mut t.rows[1].props.grab_bag,
        br#"<w:jc w:val="center"/>"#.to_vec(),
    );
    let props = t.rows[1].props.of_new_row();
    assert_eq!(props.exceptions, t.rows[1].props.exceptions);
    assert_eq!(props.alignment, Some(Alignment::Center));
    assert_eq!(GrabBag::fragments_of(&props.grab_bag).len(), 1);
}
