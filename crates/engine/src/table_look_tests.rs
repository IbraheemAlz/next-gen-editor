//! What a cell of a table shows, from the table's own properties, its
//! style's and the cell's (`.claude/rules/tables.md`).

use super::*;

const RED: [u8; 4] = [0xFF, 0, 0, 0xFF];
const BLUE: [u8; 4] = [0, 0, 0xFF, 0xFF];
const GREEN: [u8; 4] = [0, 0x80, 0, 0xFF];

fn line(sz: u16, color: [u8; 4]) -> Option<BorderStroke> {
    Some(BorderStroke {
        style: BorderStyle::Single,
        size_eighth_pt: sz,
        color: Some(color),
        ..BorderStroke::default()
    })
}

/// Red outer borders of 3 pt, blue inner ones of 1 pt.
fn red_and_blue() -> CellBorders {
    CellBorders {
        top: line(24, RED),
        left: line(24, RED),
        bottom: line(24, RED),
        right: line(24, RED),
        inside_h: line(8, BLUE),
        inside_v: line(8, BLUE),
        ..CellBorders::default()
    }
}

/// A `rows` x `cols` table with [`red_and_blue`] borders in a document of
/// its own.
fn doc(rows: u32, cols: u32, edit: impl FnOnce(&mut Table)) -> DocumentTree {
    let path = BlockPath::top(0);
    DocumentTree::from_text("after")
        .insert_table(path.clone(), rows, cols)
        .try_mutate_table(path, |t| {
            t.props.borders = Some(red_and_blue());
            edit(t);
            true
        })
        .unwrap()
}

fn table(doc: &DocumentTree) -> &Table {
    doc.blocks.iter().find_map(Block::as_table).unwrap()
}

/// The colours of a cell's top, left, bottom and right line.
fn colours(b: &CellBorders) -> [Option<[u8; 4]>; 4] {
    [&b.top, &b.left, &b.bottom, &b.right].map(|e| e.as_ref().and_then(|s| s.color))
}

/// Copied and pasted into an empty document.
fn pasted(doc: &DocumentTree) -> (String, Table) {
    let whole = std::slice::from_ref(&doc.blocks[0]);
    let html = crate::html::to_clipboard_html(whole, doc).html;
    let empty = DocumentTree::from_text("");
    let mut target = crate::html::HtmlTarget::new(&empty);
    let blocks = crate::html::from_html_blocks_into(&html, &mut target);
    let table = blocks.into_iter().find_map(|b| match b {
        Block::Table(t) => Some(t),
        Block::Paragraph(_) => None,
    });
    (html, table.expect("a table"))
}

/// Issue #877 — where cells stand apart, the table's inner lines are the
/// four sides of every cell and its outer ones the frame around them all.
#[test]
fn cells_that_stand_apart_have_the_inner_lines_on_every_side() {
    let d = doc(2, 2, |t| {
        t.props.cell_spacing = Some(CellWidth::Dxa(40));
        t.rows[0].cells[0].props.borders = Some(CellBorders {
            right: line(16, GREEN),
            ..CellBorders::default()
        });
    });
    let format = d.table_format(table(&d));
    assert!(format.is_spaced());
    assert_eq!([format.spacing(0), format.spacing(1)], [40; 2]);
    assert_eq!(colours(&format.frame), [Some(RED); 4]);
    let of = |r: usize, c: usize| colours(&format.cell(r, c).unwrap().borders);
    let blue = Some(BLUE);
    assert_eq!(of(0, 0), [blue, blue, blue, Some(GREEN)]);
    /* The neighbour's own line is not its line. */
    assert_eq!(of(0, 1), [blue; 4]);
    assert_eq!(of(1, 1), [blue; 4]);
    /* What the commands read is the same. */
    let shown = resolve_cell_borders(table(&d), 0, 1, &d.table_styles).unwrap();
    assert_eq!(colours(&shown.0), [blue; 4]);

    let shared = doc(2, 2, |_| {});
    let format = shared.table_format(table(&shared));
    assert!(!format.is_spaced());
    let red = Some(RED);
    let corner = &format.cell(0, 0).unwrap().borders;
    assert_eq!(colours(corner), [red, red, blue, blue]);
}

#[test]
fn a_rows_own_spacing_beats_the_tables() {
    let d = doc(3, 1, |t| {
        t.props.cell_spacing = Some(CellWidth::Dxa(40));
        t.rows[1].props.cell_spacing = Some(CellWidth::Dxa(100));
        t.rows[2].props.cell_spacing = Some(CellWidth::Nil);
    });
    let format = d.table_format(table(&d));
    assert_eq!([0, 1, 2].map(|r| format.spacing(r)), [40, 100, 0]);
}

#[test]
fn a_copied_table_keeps_its_cell_spacing() {
    let d = doc(2, 2, |t| {
        t.props.cell_spacing = Some(CellWidth::Dxa(40));
        t.rows[1].props.cell_spacing = Some(CellWidth::Dxa(60));
    });
    let (html, t) = pasted(&d);
    /* For another application: 4 pt between two cells, the frame. */
    assert!(
        html.contains("border-collapse:separate;border-spacing:4pt;border-top:"),
        "{html}"
    );
    assert_eq!(t.props.cell_spacing, Some(CellWidth::Dxa(40)));
    assert_eq!(t.rows[0].props.cell_spacing, None);
    assert_eq!(t.rows[1].props.cell_spacing, Some(CellWidth::Dxa(60)));
    assert_eq!(t.props.borders, table(&d).props.borders);
}

/// The frame around cells that stand apart is its style's where the paste
/// knows the style, and the table's own where it does not.
#[test]
fn a_copied_frame_is_the_styles_or_the_tables() {
    let mut d = doc(2, 2, |t| {
        t.props.borders = None;
        t.props.cell_spacing = Some(CellWidth::Dxa(40));
        t.props.table_style_id = Some("X".into());
    });
    let style = TableStyle {
        table_borders: Some(red_and_blue()),
        ..TableStyle::default()
    };
    d.table_styles.insert("X".into(), style);
    let (html, there) = pasted(&d);
    let own = there.props.borders.expect("its frame");
    assert_eq!(colours(&own), [Some(RED); 4], "{html}");
    assert_eq!(there.props.table_style_id, None);

    let mut target = crate::html::HtmlTarget::new(&d);
    let blocks = crate::html::from_html_blocks_into(&html, &mut target);
    let here = blocks.iter().find_map(Block::as_table).unwrap();
    assert_eq!(here.props.borders, None, "{html}");
    assert_eq!(here.rows[0].cells[0].props.borders, None, "{html}");
}

/// Issue #923 — which lines are the table's: at a page break they show its
/// outer border, a cell's own line stays.
#[test]
fn the_lines_of_the_table_are_told_from_the_cells_own() {
    let d = doc(3, 2, |t| {
        t.rows[1].cells[1].props.borders = Some(CellBorders {
            bottom: line(16, GREEN),
            ..CellBorders::default()
        });
    });
    let format = d.table_format(table(&d));
    let lines = |r: usize, c: usize| format.cell(r, c).unwrap().table_lines;
    assert_eq!([lines(0, 0), lines(1, 0)], [[true; 2]; 2]);
    assert_eq!(lines(1, 1), [true, false]);
    assert_eq!(colours(&format.frame), [Some(RED); 4]);
}

/// Issue #988 — the lines across a cell are the cell's: its own over its
/// style's, `none` too; neither a neighbour nor the table has a say.
#[test]
fn a_cell_draws_its_own_lines_across_over_its_styles() {
    let part = |b: CellBorders| TableStylePart {
        borders: Some(b),
        ..TableStylePart::default()
    };
    let across = |tl2br, tr2bl| CellBorders {
        tl2br,
        tr2bl,
        ..CellBorders::default()
    };
    let mut style = TableStyle::default();
    style.parts.insert(
        TableRegion::WholeTable,
        part(across(line(4, RED), line(4, RED))),
    );
    style
        .parts
        .insert(TableRegion::FirstRow, part(across(line(8, BLUE), None)));
    let mut d = doc(2, 2, |t| {
        t.props.table_style_id = Some("X".into());
        t.rows[1].cells[0].props.borders = Some(across(
            Some(BorderStroke {
                style: BorderStyle::None,
                ..BorderStroke::default()
            }),
            line(12, GREEN),
        ));
    });
    d.table_styles.insert("X".into(), style);
    let t = table(&d);
    let format = resolve_table_format(t, &d.table_styles);
    let shown = |r, c| {
        let b = &format.cell(r, c).unwrap().borders;
        [&b.tl2br, &b.tr2bl].map(|l| l.as_ref().map(|s| (s.style.clone(), s.size_eighth_pt)))
    };
    let single = |sz| Some((BorderStyle::Single, sz));
    assert_eq!(shown(0, 1), [single(8), single(4)]);
    assert_eq!(shown(1, 1), [single(4), single(4)]);
    assert_eq!(shown(1, 0), [Some((BorderStyle::None, 0)), single(12)]);
    let (with, without) = resolve_cell_borders(t, 1, 0, &d.table_styles).unwrap();
    assert_eq!(with.tr2bl, line(12, GREEN));
    assert_eq!(without.tr2bl, line(4, RED));

    /* Copied into a document without the style, the cell looks the same. */
    let (html, copy) = pasted(&d);
    assert!(
        html.contains("mso-diagonal-up:2px solid #008000;"),
        "{html}"
    );
    let own = |r: usize, c: usize| copy.rows[r].cells[c].props.borders.clone().unwrap();
    assert_eq!(own(1, 0).tr2bl, line(12, GREEN));
    assert_eq!(own(1, 0).tl2br.unwrap().style, BorderStyle::None);
    assert_eq!(own(0, 0).tl2br, line(8, BLUE));
}

/// What Word puts on the clipboard: widths in points, lines across a cell
/// under names of its own.
#[test]
fn a_cell_copied_in_word_keeps_its_lines() {
    let html = "<table><tr><td style='border:solid windowtext 1.0pt;\
         border-left:none;mso-diagonal-down:.5pt solid windowtext;\
         mso-diagonal-up:2.25pt double red'>a</td></tr></table>";
    let blocks = crate::html::from_html_blocks(html);
    let b = blocks[0].as_table().unwrap().rows[0].cells[0]
        .props
        .borders
        .clone()
        .unwrap();
    let look = |l: Option<BorderStroke>| l.map(|s| (s.style, s.size_eighth_pt, s.color));
    assert_eq!(look(b.top), Some((BorderStyle::Single, 8, None)));
    assert_eq!(b.left, None);
    assert_eq!(look(b.tl2br), Some((BorderStyle::Single, 4, None)));
    assert_eq!(look(b.tr2bl), Some((BorderStyle::Double, 18, Some(RED))));
}
