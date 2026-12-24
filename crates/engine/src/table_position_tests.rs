//! Issue #1391 — a table beside the text made two tables: one keeps the place.

use crate::*;

const PLACE: &str = r#"<w:tblpPr w:vertAnchor="page" w:tblpY="2880"/>"#;
const APART: &str = r#"<w:tblOverlap w:val="never"/>"#;
const LOOK: &str = r#"<w:tblLook w:val="04A0"/>"#;

fn bag(children: &[&str]) -> Option<Box<GrabBag>> {
    let fragments = children.iter().map(|c| c.as_bytes().to_vec()).collect();
    Some(Box::new(GrabBag { fragments }))
}

fn placed() -> TableProperties {
    TableProperties {
        bidi_visual: true,
        position: Some(TablePosition {
            v_anchor: TableAnchor::Page,
            v: TableOffset::Twips(2880),
            apart: true,
            ..Default::default()
        }),
        grab_bag: bag(&[PLACE, APART, LOOK]),
        ..Default::default()
    }
}

/// `a`, a table of the rows 0 to 3 as a file with `props` brings it, `b`.
fn doc(props: TableProperties) -> DocumentTree {
    let mut doc = DocumentTree::from_text("a").insert_table(BlockPath::top(1), 4, 1);
    let mut table = doc.blocks[1].as_table().expect("the table").clone();
    let source = format!("<w:tblPr><w:bidiVisual/> {PLACE}{APART}{LOOK}</w:tblPr>");
    table.source_markup = Some(Box::new(TableSourceMarkup {
        tbl_pr: Some(SourceElement {
            xml: source.into_bytes(),
            model: props.clone(),
            ..Default::default()
        }),
        ..Default::default()
    }));
    table.props = props;
    let b = DocumentTree::from_text("b").blocks[0].clone();
    doc.blocks = [doc.blocks[0].clone(), Block::Table(table), b]
        .into_iter()
        .collect();
    doc
}

fn tables(doc: &DocumentTree) -> Vec<&Table> {
    doc.blocks.iter().filter_map(Block::as_table).collect()
}

fn cut(doc: &DocumentTree, row: u32) -> DocumentTree {
    doc.split_table(&BlockPath::top(1), row).expect("splits").0
}

fn to_text(doc: &DocumentTree, rows: (u32, u32)) -> DocumentTree {
    let out = doc.table_to_text(&BlockPath::top(1), rows, TextSeparator::Tab);
    out.expect("converts").doc
}

#[test]
fn the_part_behind_stands_in_the_flow() {
    let whole = doc(placed());
    for now in [cut(&whole, 2), to_text(&whole, (1, 2))] {
        let parts = tables(&now);
        assert_eq!(parts.len(), 2);
        let (first, behind) = (parts[0], parts[1]);
        let was = tables(&whole)[0];
        assert_eq!(first.props, was.props);
        assert_eq!(first.source_markup, was.source_markup);
        /* The rest of the look stays, in the bytes of the file too. */
        let mut look = placed();
        (look.position, look.grab_bag) = (None, bag(&[LOOK]));
        assert_eq!(behind.props, look);
        let source = behind
            .source_markup
            .as_ref()
            .and_then(|m| m.tbl_pr.as_ref());
        let source = source.expect("the bytes");
        assert_eq!(source.model, look);
        let bytes = format!("<w:tblPr><w:bidiVisual/> {LOOK}</w:tblPr>");
        assert_eq!(String::from_utf8_lossy(&source.xml), bytes);
    }
}

/// With nothing of the table in front of it, a part keeps the place.
#[test]
fn the_only_part_keeps_the_place() {
    let whole = doc(placed());
    for now in [
        cut(&whole, 0),
        to_text(&whole, (0, 1)),
        to_text(&whole, (3, 3)),
    ] {
        let parts = tables(&now);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].props, placed());
    }
}

/// A table that stood beside the text before a tracked change: a rejection
/// puts the first part back there, not both.
#[test]
fn a_rejection_does_not_bring_it_back() {
    let stamp = ReviewStamp {
        author: "A",
        date: "2026-12-24T00:00:00Z",
    };
    let record = PropsChange {
        revision: stamp.format_change(),
        before: placed(),
        grid: Vec::new(),
    };
    let now = TableProperties {
        change: Some(Box::new(record)),
        grab_bag: bag(&["<w:tblPrChange/>"]),
        ..Default::default()
    };
    let parts = cut(&doc(now), 2);
    let before = |t: &Table| t.props.change.as_ref().expect("a record").before.clone();
    let parts = tables(&parts);
    assert_eq!(before(parts[0]), placed());
    let behind = before(parts[1]);
    assert_eq!((behind.position, behind.grab_bag), (None, bag(&[LOOK])));
    /* Its bytes in the file still named the place. */
    assert_eq!(parts[1].props.grab_bag, None);
}
