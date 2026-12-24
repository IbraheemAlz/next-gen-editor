//! Issue #398 - the direction a page gives its paragraphs, cells and tables.

use crate::html::from_html_document;
use crate::{Block, Table, TextDirection};

const RTL: Option<TextDirection> = Some(TextDirection::Rtl);
const LTR: Option<TextDirection> = Some(TextDirection::Ltr);

fn page(html: &str) -> Vec<Block> {
    from_html_document(html).blocks
}

fn direction(block: &Block) -> Option<TextDirection> {
    let p = block.as_paragraph().expect("a paragraph");
    assert_eq!(p.props.direction, p.direct_overrides.direction, "direct");
    p.props.direction
}

fn table(block: &Block) -> &Table {
    match block {
        Block::Table(t) => t,
        Block::Paragraph(p) => panic!("no table but {:?}", p.text),
    }
}

/// `auto` is the direction of the paragraph's own first letter, whatever the
/// page around it says.
#[test]
fn an_auto_paragraph_reads_its_own_letters() {
    for body in ["<body dir=rtl>", "<body dir=ltr>", "<body>"] {
        let blocks = page(&format!(
            "{body}<p dir=auto>12 - latin عربي</p><p dir=AUTO>«عربي» latin</p>\
             <div dir=auto><p>one</p><p>واحد</p><p dir=rtl>two</p></div>"
        ));
        let got: Vec<_> = blocks.iter().map(direction).collect();
        assert_eq!(got, [LTR, RTL, LTR, RTL, RTL], "{body}");
    }
    /* Without a letter it goes with the page. */
    let blocks = page("<body dir=rtl><p dir=auto>12</p>");
    assert_eq!(direction(&blocks[0]), RTL);
    let blocks = page("<p dir=auto>12</p>");
    assert_eq!(direction(&blocks[0]), None);
}

#[test]
fn a_table_and_its_cells_say_their_own_direction() {
    let blocks = page(
        "<body><table dir=rtl><tr><td>a</td><td dir=ltr>b</td><td dir=auto>c</td></tr></table>\
         <table><tr><td dir=rtl>a</td><td>b</td></tr></table>",
    );
    let cells = |t: &Table| -> Vec<_> {
        let cells = t.rows[0].cells.iter();
        cells.map(|c| direction(&c.blocks[0])).collect()
    };
    let (first, second) = (table(&blocks[0]), table(&blocks[1]));
    assert!(first.props.bidi_visual, "its first column is on the right");
    assert_eq!(cells(first), [RTL, LTR, LTR]);
    assert!(!second.props.bidi_visual);
    assert_eq!(cells(second), [RTL, None]);
}
