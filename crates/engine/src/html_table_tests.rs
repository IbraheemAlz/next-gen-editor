//! Issue #834 — the sides of a right-to-left table; issue #654 — markup made
//! to be slow to read.

use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::{
    Block, BorderStroke, BorderStyle, CellBorders, CellMargins, DocumentTree, Paragraph, Table,
    TableCell, TableProperties, TableRow, VMergeRole,
};

fn stroke(size_eighth_pt: u16) -> Option<BorderStroke> {
    Some(BorderStroke {
        style: BorderStyle::Single,
        size_eighth_pt,
        color: Some([0xff, 0, 0, 0xff]),
        ..Default::default()
    })
}

/// One cell with a line and more room where its text begins.
fn one_sided(bidi_visual: bool) -> Table {
    let mut cell = TableCell::default();
    cell.props.borders = Some(CellBorders {
        left: stroke(24),
        ..Default::default()
    });
    cell.props.cell_margins = Some(CellMargins {
        left_twips: Some(400),
        ..Default::default()
    });
    cell.blocks = vec![Block::Paragraph(Paragraph {
        text: "a".into(),
        ..Default::default()
    })];
    Table {
        grid: vec![3000],
        props: TableProperties {
            bidi_visual,
            cell_margins: CellMargins::STOCK,
            ..Default::default()
        },
        rows: vec![TableRow {
            cells: vec![cell],
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    }
}

fn paste(html: &str) -> Vec<Block> {
    let doc = DocumentTree::from_text("");
    from_html_blocks_into(html, &mut HtmlTarget::new(&doc))
}

fn table(blocks: &[Block]) -> &Table {
    let table = blocks.iter().find_map(|b| match b {
        Block::Table(t) => Some(t),
        Block::Paragraph(_) => None,
    });
    table.expect("a table")
}

#[test]
fn a_table_begins_on_the_side_its_text_does() {
    for (rtl, side) in [(false, "left"), (true, "right")] {
        let source = one_sided(rtl);
        let doc = DocumentTree::from_blocks(vec![Block::Table(source.clone())]);
        let slice: Vec<Block> = doc.blocks.iter().cloned().collect();
        let html = to_clipboard_html(&slice, &doc).html;
        assert!(
            html.contains(&format!("border-{side}:4px solid #ff0000")),
            "{html}"
        );
        let padding = if rtl {
            "padding:0pt 20pt 0pt 5.4pt"
        } else {
            "padding:0pt 5.4pt 0pt 20pt"
        };
        assert!(html.contains(padding), "{html}");
        let back = paste(&html);
        let cell = &table(&back).rows[0].cells[0].props;
        let borders = cell.borders.as_ref().expect("its line");
        assert_eq!(borders.left, stroke(24), "{html}");
        assert_eq!(borders.right, None);
        let margins = cell.cell_margins.expect("its room");
        assert_eq!(margins.left_twips, Some(400));
    }
}

#[test]
fn a_foreign_table_that_runs_from_the_right_begins_there() {
    let html = "<div dir=\"rtl\"><table><tr><td style=\"border-right:3pt solid red\">أ</td>\
                <td>ب</td></tr></table></div>";
    let blocks = paste(html);
    let t = table(&blocks);
    assert!(t.props.bidi_visual);
    let borders = t.rows[0].cells[0].props.borders.as_ref();
    let borders = borders.expect("its line");
    assert_eq!((&borders.left, &borders.right), (&stroke(24), &None));
}

/// Each of these took time that grows with the square of its length, or
/// memory that does, in one reader or another: the test ends in seconds or
/// not at all.
#[test]
fn hostile_markup_is_read_in_one_pass() {
    const MANY: usize = 20_000;
    let many = |piece: &str| piece.repeat(MANY);
    let pages = [
        many("<table><tr><td>x</td></tr></table>"),
        many("<table>"),
        many("<table><tr><td>"),
        many("<div>") + "x" + &many("</div>"),
        many("<b>") + "x" + &many("</i>"),
        many("<b><i>x</b>"),
        many("<ul><li>x"),
        many("<script>x</script>"),
        many("<script"),
        many("<!--"),
        many("<!-- x"),
        many("<![if x]>"),
        many("<!--[if supportFields]>"),
        many("<a href=\""),
        many("<p style='"),
        many("<p>x<br>"),
        many("&amp") + &many("&"),
        many("<span data-nge-field=\"PAGE\">1"),
        many("</p>") + &many("</table>"),
        many("<tr>") + &many("<td colspan=1000 rowspan=65534>"),
        format!("<style>{}</style><p>x</p>", many(".a{")),
        format!(
            "<style>{}</style>{}",
            many(".a{color:red}"),
            many("<p class=a>")
        ),
        format!("<p style=\"{}\">x</p>", many("color:red;")),
        format!("<p class=\"{}\">x</p>", many("a ")),
        merges_to_the_end("<tr><td>x", MANY),
        merges_to_the_end("<tr>", MANY),
        merges_to_the_end("<tr><td colspan=63>x", MANY),
        format!("<style>{}{{{}}}</style><p>x", many("a,"), many("b:c;")),
        format!(
            "<style>.a{{{}:1}}</style>{}",
            many("long"),
            many("<p class=a>")
        ),
        format!(
            "<style>{}</style>{}",
            ('a'..='p').map(long_rule).collect::<String>(),
            "<b class='a b c d e f g h i j k l m n o p'></b>".repeat(MANY / 10)
        ),
        overlapping("<b>", "</b>"),
        overlapping("<div>", "</div>"),
    ];
    for page in &pages {
        let blocks = paste(page);
        assert!(blocks.len() <= 4 * MANY, "{}", &page[..40]);
        crate::html::from_html_document(page);
    }
}

/// `.a{…}`, 48 declarations of 250 bytes each.
fn long_rule(class: char) -> String {
    let value = "v".repeat(250);
    let declared: String = (0..48).map(|n| format!("{class}{n}:{value};")).collect();
    format!(".{class}{{{declared}}}")
}

/// 440 open elements, 31 `<b>` with 25,000 bytes of style in the innermost,
/// and the end of each of the 440: the style is read again for every one.
fn overlapping(open: &str, close: &str) -> String {
    let dressed = format!("<b style='{}'>", "color:red;".repeat(2_500));
    [
        open.repeat(440),
        dressed.repeat(31),
        "x".into(),
        close.repeat(440),
    ]
    .concat()
}

/// A first row whose cells 3 to 33 reach down to the end of the table, then
/// `rows` more rows: `row` is the markup of one.
fn merges_to_the_end(row: &str, rows: usize) -> String {
    format!(
        "<table><tr><td>a<td>b{}{}",
        "<td rowspan=0>".repeat(31),
        row.repeat(rows)
    )
}

/// Issue #1145 — each row here takes 32 of the 65,536 cells one paste may add
/// (the gap at column 2 and the 31 columns under the merges): row 2,049 found
/// the room used up exactly at its gap, and the reader never came back.
#[test]
fn a_table_ends_where_no_cell_may_be_added_any_more() {
    let blocks = paste(&merges_to_the_end("<tr><td>x", 5_000));
    let t = table(&blocks);
    assert_eq!(t.rows.len(), 5_001);
    /* Every cell the page has is there. */
    let written = |row: &&TableRow| {
        row.cells
            .iter()
            .any(|c| matches!(&c.blocks[..], [Block::Paragraph(p)] if p.text == "x"))
    };
    assert_eq!(t.rows.iter().filter(written).count(), 5_000);
    /* The merges reach as far as the room does, and end there. */
    assert_eq!(t.rows[2_048].cells.len(), 33);
    assert_eq!(t.rows[2_049].cells.len(), 1);
    assert_eq!(t.rows[5_000].cells.len(), 1);
}

/// The merges of a table, read cell by cell and in one pass over it.
#[test]
fn the_merges_of_a_table_are_read_in_one_pass() {
    let mut seed = 1145_u32;
    let mut below = |n: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % n
    };
    for _ in 0..200 {
        let rows = (0..below(9) + 1).map(|_| {
            let mut row = TableRow::default();
            row.props.grid_before = below(2) as u8;
            for _ in 0..below(4) + 1 {
                let mut cell = TableCell::default();
                cell.props.grid_span = below(3) as u8;
                cell.props.v_merge = match below(4) {
                    0 => VMergeRole::None,
                    1 => VMergeRole::Restart,
                    _ => VMergeRole::Continue,
                };
                row.cells.push(cell);
            }
            row
        });
        let t = Table {
            rows: rows.collect(),
            ..Default::default()
        };
        let (owners, spans) = (t.merge_owners(), t.row_spans());
        for (r, row) in t.rows.iter().enumerate() {
            for (c, start, _) in row.grid_extents() {
                assert_eq!(
                    t.owner_at_grid(r as u32, start as u32),
                    Some(owners[r][c]),
                    "row {r}, cell {c} of {t:?}"
                );
                let region = t.cell_region(r as u32, c as u32).expect("a cell");
                let tall = region.bottom - region.top + 1;
                let first = region.top == r as u32;
                assert_eq!(spans[r][c], if first { tall } else { 0 });
            }
        }
    }
    /* One merge over all of a long table: cell by cell that is a walk over
    3,600,000,000 cells. */
    let blocks = paste(&format!(
        "<table><tr><td rowspan=0>x{}",
        "<tr>".repeat(59_999)
    ));
    let spans = table(&blocks).row_spans();
    assert_eq!(
        (spans.len(), spans[0][0], spans[59_999][0]),
        (60_000, 60_000, 0)
    );
}

/// A web page's cell may hold a table and nothing else. Word's never does: a
/// file with such a cell does not open there.
#[test]
fn a_cell_ends_with_a_paragraph_behind_a_table_inside_it() {
    let blocks = paste(
        "<table><tr><td><table><tr><td>in</td></tr></table></td>\
         <td><table><tr><td>two</td></tr></table>behind</td></tr></table>",
    );
    let shape = |cell: &TableCell| -> Vec<Option<String>> {
        cell.blocks
            .iter()
            .map(|b| match b {
                Block::Paragraph(p) => Some(p.text.clone()),
                Block::Table(_) => None,
            })
            .collect()
    };
    let cells = &table(&blocks).rows[0].cells;
    assert_eq!(shape(&cells[0]), [None, Some(String::new())]);
    assert_eq!(shape(&cells[1]), [None, Some("behind".into())]);
}
