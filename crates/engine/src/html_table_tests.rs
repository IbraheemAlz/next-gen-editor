//! Issue #834 — the sides of a right-to-left table; issue #654 — markup made
//! to be slow to read.

use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::{
    Block, BorderStroke, BorderStyle, CellBorders, CellMargins, DocumentTree, Paragraph, Table,
    TableCell, TableProperties, TableRow,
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
    ];
    for page in &pages {
        let blocks = paste(page);
        assert!(blocks.len() <= 4 * MANY, "{}", &page[..40]);
        crate::html::from_html_document(page);
    }
}
