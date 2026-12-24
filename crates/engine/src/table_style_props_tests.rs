//! Issues #726 / #925 / #183 — what a table style says about a table, its
//! rows and its cells, what overrides it, and how the commands and the
//! clipboard keep it apart from what the table says itself.

use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::table_style_props::{StyledRowProps, StyledTableProps};
use crate::*;
use std::collections::HashMap;

const FIRST_CELL: GridRect = GridRect {
    top: 0,
    left: 0,
    bottom: 0,
    right: 0,
};

fn margins(all: i32) -> CellMargins {
    CellMargins {
        top_twips: Some(all),
        left_twips: Some(all),
        bottom_twips: Some(all),
        right_twips: Some(all),
    }
}

/// A style on another one: the lower gives the table everything, the upper
/// a new indent and left margin; the first row is a header in the middle of
/// its cells, the last column keeps its own margins.
fn styles() -> [TableStyle; 2] {
    let base = TableStyle {
        id: "Base".into(),
        props: StyledTableProps {
            alignment: Some(Alignment::Center),
            indent_twips: Some(300),
            cell_margins: margins(40),
            cell_spacing: Some(CellWidth::Dxa(20)),
            layout: Some(TableLayout::Fixed),
        },
        parts: [(
            TableRegion::WholeTable,
            TableStylePart {
                v_align: Some(VerticalAlign::Bottom),
                row: StyledRowProps {
                    cant_split: Some(true),
                    height: Some(RowHeight::AtLeast { twips: 400 }),
                    ..StyledRowProps::default()
                },
                ..TableStylePart::default()
            },
        )]
        .into(),
        ..TableStyle::default()
    };
    let upper = TableStyle {
        id: "Upper".into(),
        based_on: Some("Base".into()),
        props: StyledTableProps {
            indent_twips: Some(0),
            cell_margins: CellMargins {
                left_twips: Some(60),
                ..CellMargins::default()
            },
            ..StyledTableProps::default()
        },
        parts: [
            (
                TableRegion::FirstRow,
                TableStylePart {
                    v_align: Some(VerticalAlign::Center),
                    row: StyledRowProps {
                        header: Some(true),
                        ..StyledRowProps::default()
                    },
                    ..TableStylePart::default()
                },
            ),
            (
                TableRegion::LastCol,
                TableStylePart {
                    cell_margins: Some(CellMargins {
                        right_twips: Some(500),
                        ..CellMargins::default()
                    }),
                    ..TableStylePart::default()
                },
            ),
        ]
        .into(),
        ..TableStyle::default()
    };
    [base, upper]
}

/// Three rows of two cells in style "Upper", in a new document.
fn styled() -> DocumentTree {
    let mut doc = DocumentTree::from_text("");
    doc.settings.compatibility_mode = Some(15);
    doc.table_styles = HashMap::from(styles().map(|s| (s.id.clone(), s))).into();
    let row = TableRow {
        cells: vec![TableCell::default(); 2],
        ..TableRow::default()
    };
    doc.blocks = [Block::Table(Table {
        grid: vec![2000, 2000],
        props: TableProperties {
            table_style_id: Some("Upper".into()),
            look: Some(TableLook {
                last_column: true,
                ..TableLook::INSERTED
            }),
            ..TableProperties::default()
        },
        rows: vec![row; 3].into(),
        ..Table::default()
    })]
    .into_iter()
    .collect();
    doc
}

fn at() -> BlockPath {
    BlockPath::top(0)
}

fn table(doc: &DocumentTree) -> &Table {
    doc.table_at_path(&at()).expect("a table")
}

fn shown(doc: &DocumentTree) -> TableFormat {
    doc.table_format(table(doc))
}

fn cell(doc: &DocumentTree, row: usize, col: usize) -> CellFormat {
    shown(doc).cell(row, col).expect("a cell").clone()
}

fn sides(m: ResolvedCellMargins) -> [i32; 4] {
    [m.top_twips, m.left_twips, m.bottom_twips, m.right_twips]
}

/// The style level, its base underneath, edge by edge.
#[test]
fn a_style_gives_the_table_its_place_margins_spacing_and_layout() {
    let doc = styled();
    let format = shown(&doc);
    assert_eq!(format.props.alignment, Some(Alignment::Center));
    assert_eq!(format.props.indent_twips, Some(0), "0 is an indent");
    assert_eq!(format.props.layout, Some(TableLayout::Fixed));
    assert_eq!(format.spacing(0), 20);
    assert_eq!(
        sides(format.props.cell_margins.resolved()),
        [40, 60, 40, 40]
    );
}

/// The part level: the rows a header row and its height, the cells their
/// margins and their vertical place.
#[test]
fn the_parts_of_a_style_give_its_rows_and_cells_theirs() {
    let doc = styled();
    let format = shown(&doc);
    assert_eq!(format.header_rows(), 1);
    let height = Some(RowHeight::AtLeast { twips: 400 });
    for r in 0..3 {
        assert!(format.row(r).cant_split, "row {r}");
        assert_eq!(format.row(r).height, height, "row {r}");
    }
    assert_eq!(cell(&doc, 0, 0).v_align, VerticalAlign::Center);
    assert_eq!(cell(&doc, 1, 0).v_align, VerticalAlign::Bottom);
    assert_eq!(sides(cell(&doc, 1, 0).margins), [40, 60, 40, 40]);
    assert_eq!(sides(cell(&doc, 1, 1).margins), [40, 60, 40, 500]);
    assert_eq!(
        doc.cell_margins_of(table(&doc), 1, 1),
        cell(&doc, 1, 1).margins,
        "one cell of it"
    );
}

/// What the table, a row or a cell says itself wins, the defaults too.
#[test]
fn what_the_table_says_itself_beats_its_style() {
    let mut doc = styled();
    let t = doc.blocks[0].as_table_mut().expect("a table");
    t.props.state(StyledTableProps {
        alignment: Some(Alignment::Start),
        indent_twips: Some(0),
        cell_margins: CellMargins {
            right_twips: Some(0),
            ..CellMargins::default()
        },
        cell_spacing: Some(CellWidth::Nil),
        layout: Some(TableLayout::Autofit),
    });
    t.rows[0].props.state(StyledRowProps {
        header: Some(false),
        cant_split: Some(false),
        height: Some(RowHeight::Auto),
    });
    t.rows[0].cells[0].props.v_align_top = true;
    t.rows[1].cells[1].props.cell_margins = Some(CellMargins {
        top_twips: Some(7),
        ..CellMargins::default()
    });
    let format = shown(&doc);
    assert_eq!(format.props.alignment, Some(Alignment::Start));
    assert_eq!(format.props.layout, Some(TableLayout::Autofit));
    assert_eq!(
        table(&doc).props.layout_in(&doc.table_styles),
        TableLayout::Autofit
    );
    assert!(!format.is_spaced());
    assert_eq!(format.row(0), RowFormat::default());
    assert_eq!(cell(&doc, 0, 0).v_align, VerticalAlign::Top);
    /* Of the cells beats of the table, whoever says it. */
    assert_eq!(sides(cell(&doc, 1, 0).margins), [40, 60, 40, 0]);
    assert_eq!(sides(cell(&doc, 1, 1).margins), [7, 60, 40, 500]);
}

/// Issue #925 — measured in Word: a cell margin nobody names is 0.
#[test]
fn a_cell_margin_nobody_names_is_none() {
    let mut doc = styled();
    doc.table_styles.clear();
    assert_eq!(sides(cell(&doc, 0, 0).margins), [0; 4]);
}

/// Issue #925 — a table made here has Word's margins, from the default style
/// of the document or stated on the table; a document that had tables
/// without any does not get a style that would change them.
#[test]
fn a_new_table_has_words_margins_and_changes_no_other() {
    let doc = DocumentTree::from_text("x").insert_table(at(), 1, 1);
    assert_eq!(sides(cell(&doc, 0, 0).margins), [0, 108, 0, 108]);
    assert_eq!(table(&doc).props.cell_margins, CellMargins::default());

    let mut foreign = styled();
    foreign.table_styles.clear();
    let old = foreign.table_format(table(&foreign));
    let doc = foreign.insert_table(BlockPath::top(1), 1, 1);
    assert_eq!(
        doc.table_format(table(&doc)),
        old,
        "the table that was there"
    );
    let new = doc.table_at_path(&BlockPath::top(1)).expect("the new one");
    assert_eq!(new.props.cell_margins, CellMargins::STOCK);
    let style = &doc.table_styles[new.props.table_style_id.as_deref().expect("Table Grid")];
    assert_eq!(
        (doc.table_styles.len(), style.based_on.as_deref()),
        (1, None)
    );
}

fn edited(doc: &DocumentTree, edit: &TablePropsEdit) -> Option<DocumentTree> {
    doc.try_edit_table_props(&at(), edit)
}

/// Asking for what the style gives already is no edit; asking for the
/// default instead of it says so in the table.
#[test]
fn an_edit_says_only_what_the_style_does_not() {
    let doc = styled();
    let same = TablePropsEdit {
        alignment: Some(Alignment::Center),
        indent_twips: Some(0),
        rows: Some(RowPropsEdit {
            rows: (0, 0),
            header: Some(true),
            cant_split: Some(true),
            height: Some(RowHeight::AtLeast { twips: 400 }),
        }),
        cells: Some(CellPropsEdit {
            rect: FIRST_CELL,
            v_align: Some(VerticalAlign::Center),
            ..CellPropsEdit::default()
        }),
        ..TablePropsEdit::default()
    };
    assert!(edited(&doc, &same).is_none());

    let moved = edited(
        &doc,
        &TablePropsEdit {
            indent_twips: Some(100),
            ..TablePropsEdit::default()
        },
    )
    .expect("an edit");
    assert_eq!(table(&moved).props.own_indent(), Some(100));

    let plain = TablePropsEdit {
        alignment: Some(Alignment::Start),
        indent_twips: Some(0),
        rows: Some(RowPropsEdit {
            rows: (0, 0),
            header: Some(false),
            cant_split: Some(false),
            height: Some(RowHeight::Auto),
        }),
        cells: Some(CellPropsEdit {
            rect: FIRST_CELL,
            v_align: Some(VerticalAlign::Top),
            ..CellPropsEdit::default()
        }),
        ..TablePropsEdit::default()
    };
    let out = edited(&moved, &plain).expect("an edit");
    let format = shown(&out);
    assert_eq!(format.props.alignment, Some(Alignment::Start));
    assert_eq!(format.props.indent_twips, Some(0));
    assert_eq!(format.row(0), RowFormat::default());
    assert_eq!(cell(&out, 0, 0).v_align, VerticalAlign::Top);
    let t = table(&out);
    assert_eq!(t.props.own_indent(), Some(0));
    let own = t.rows[0].props.own_styled();
    assert_eq!((own.header, own.cant_split), (Some(false), Some(false)));
    assert_eq!(own.height, Some(RowHeight::Auto));
    assert!(edited(&out, &plain).is_none());

    /* Back to what the style gives: the row says no OFF any more. */
    let back = edited(&out, &same).expect("an edit");
    assert_eq!(shown(&back).row(0), shown(&doc).row(0));
    assert!(!table(&back).rows[0].props.header_off);
}

#[test]
fn autofit_is_said_over_a_style_that_fixes_the_columns() {
    let doc = styled();
    let out = doc
        .try_autofit_table(&at(), AutoFit::Contents, &[2000, 2000])
        .expect("an edit");
    assert_eq!(table(&out).props.own_layout(), Some(TableLayout::Autofit));
    let again = out
        .try_autofit_table(&at(), AutoFit::Fixed, &[2000, 2000])
        .expect("an edit");
    assert!(!table(&again).props.autofit_stated);
    assert_eq!(
        table(&again).props.layout_in(&again.table_styles),
        TableLayout::Fixed
    );
}

/// Issue #924 — a table its style fixes adopts the grid it is shown with
/// on its next edit, like one that says so itself.
#[test]
fn an_edited_table_its_style_fixes_adopts_its_columns() {
    let mut doc = styled();
    let t = doc.blocks[0].as_table_mut().expect("a table");
    t.grid = vec![2000];
    for c in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
        c.props.width = Some(CellWidth::Dxa(1500));
    }
    let out = doc.insert_row(at(), 0);
    assert_eq!(table(&out).grid, [1500, 1500]);
}

/// A sort leaves the rows alone that repeat because the style says so.
#[test]
fn a_header_row_of_the_style_stays_on_top_of_a_sort() {
    let mut doc = styled();
    let t = doc.blocks[0].as_table_mut().expect("a table");
    for (row, text) in t.rows.iter_mut().zip(["z", "b", "a"]) {
        row.cells[0].blocks = vec![Block::Paragraph(Paragraph {
            text: text.into(),
            ..Paragraph::default()
        })];
    }
    let key = SortKey {
        column: 0,
        kind: SortKind::Text,
        descending: false,
    };
    let out = doc
        .try_sort_rows(&at(), (0, 2), &[key], false)
        .expect("a table")
        .expect("sorted");
    let texts = table(&out).rows.iter().map(|r| {
        let Block::Paragraph(p) = &r.cells[0].blocks[0] else {
            return "";
        };
        p.text.as_str()
    });
    assert_eq!(texts.collect::<Vec<_>>(), ["z", "a", "b"]);
}

fn pasted(html: &str, target: &DocumentTree) -> Table {
    let blocks = from_html_blocks_into(html, &mut HtmlTarget::new(target));
    let table = blocks.into_iter().find_map(|b| match b {
        Block::Table(t) => Some(t),
        Block::Paragraph(_) => None,
    });
    table.expect("a table")
}

/// A document that has the style shows the pasted table by it; any other
/// shows it the same, said by the table, its rows and its cells.
#[test]
fn a_copied_table_keeps_what_its_style_gave_it() {
    let doc = styled();
    let html = to_clipboard_html(&[Block::Table(table(&doc).clone())], &doc).html;
    let back = pasted(&html, &doc);
    assert_eq!(back.props.own_styled(), StyledTableProps::default());
    for (row, was) in back.rows.iter().zip(&table(&doc).rows) {
        assert_eq!(row.props.own_styled(), was.props.own_styled());
        for (cell, was) in row.cells.iter().zip(&was.cells) {
            assert_eq!(cell.props.own_v_align(), was.props.own_v_align());
            assert_eq!(cell.props.cell_margins, was.props.cell_margins);
        }
    }
    let elsewhere = DocumentTree::from_text("");
    let copy = pasted(&html, &elsewhere);
    assert_eq!(copy.props.table_style_id, None);
    let (here, there) = (shown(&doc), elsewhere.table_format(&copy));
    assert_eq!(there.props.alignment, here.props.alignment);
    assert_eq!(there.props.layout, here.props.layout);
    assert_eq!(there.header_rows(), here.header_rows());
    for r in 0..3 {
        assert_eq!(there.row(r), here.row(r), "row {r}");
        assert_eq!(there.spacing(r), here.spacing(r), "row {r}");
        for c in 0..2 {
            let (a, b) = (there.cell(r, c).unwrap(), here.cell(r, c).unwrap());
            assert_eq!((a.margins, a.v_align), (b.margins, b.v_align), "{r} {c}");
        }
    }
}

/// Issue #925 — a table that names no style: where the default style of the
/// other document shows it the same nothing is said, else the margins are.
#[test]
fn a_copied_plain_table_keeps_its_margins() {
    let mut bare = styled();
    bare.table_styles.clear();
    bare.blocks[0].as_table_mut().expect("a table").props = TableProperties::default();
    let word = DocumentTree::from_text("x").insert_table(at(), 1, 1);
    let copy =
        |from: &DocumentTree| to_clipboard_html(&[Block::Table(table(from).clone())], from).html;
    let html = copy(&bare);
    assert_eq!(
        pasted(&html, &bare).props.cell_margins,
        CellMargins::default()
    );
    let there = pasted(&html, &word).props.cell_margins.resolved();
    assert_eq!(sides(there), [0; 4]);

    let mut plain = word.clone();
    plain.blocks[0].as_table_mut().expect("a table").props = TableProperties::default();
    let html = copy(&plain);
    assert_eq!(
        pasted(&html, &word).props.cell_margins,
        CellMargins::default()
    );
    let there = pasted(&html, &bare).props.cell_margins;
    assert_eq!(there, CellMargins::STOCK);

    /* From another program: a table made here. */
    let html = "<table><tr><td>a</td></tr></table>";
    assert_eq!(pasted(html, &bare).props.cell_margins, CellMargins::STOCK);
    assert_eq!(
        pasted(html, &word).props.cell_margins,
        CellMargins::default()
    );
}

/// An older snapshot knows none of it, and says so by leaving it out.
#[test]
fn a_table_that_says_nothing_new_is_stored_as_before() {
    let doc = DocumentTree::from_text("x").insert_table(at(), 1, 1);
    let stored = rmp_serde::to_vec_named(&table(&doc).rows).expect("stored");
    for name in ["header_off", "cant_split_off", "v_align_top"] {
        let name = name.as_bytes();
        assert!(!stored.windows(name.len()).any(|w| w == name));
    }
}
