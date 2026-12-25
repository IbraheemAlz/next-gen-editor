//! Issue #1452 — a file whose body, header, footer, note, text box or cell ends
//! with a table: the empty paragraph Word puts behind it, and a save that says
//! nothing of it until something is in it.

use super::link_tests::package;
use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::notes_docx;
use engine::{BlockPath, LogicalPos, PathStep};

const TABLE: &str = "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"2400\"/></w:tblGrid>\
     <w:tr><w:tc><w:tcPr/><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>";

/// A table whose cell ends with a table, both without a paragraph behind them.
fn nested() -> String {
    TABLE.replace("</w:p></w:tc>", &format!("</w:p>{TABLE}</w:tc>"))
}

/// `body` in front of the document's own section.
fn document(body: &str) -> Vec<u8> {
    notes_docx(&format!("{body}<w:sectPr/>"), "", "", "", "")
}

fn part(package: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(package)).expect("zip");
    let mut file = zip.by_name(name).expect("the part");
    let mut text = String::new();
    std::io::Read::read_to_string(&mut file, &mut text).expect("text");
    text
}

fn read(source: &[u8]) -> DocumentTree {
    read_docx(source).expect("a document").document
}

fn saved(doc: &DocumentTree) -> Vec<u8> {
    save_docx(doc).expect("saved")
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// How many paragraphs `blocks` has that the file does not.
fn added(blocks: &[Block]) -> usize {
    let mut found = 0;
    engine::for_each_paragraph_nested(blocks, &mut |_, p| {
        found += usize::from(p.is_added());
        for story in p.inline_objects.iter().flat_map(|o| o.stories()) {
            found += added(&story.body);
        }
    });
    found
}

#[test]
fn every_story_and_every_cell_gets_one_and_the_file_stays_as_it_was() {
    let source = package(&nested(), false);
    let archive = read_docx(&source).expect("a document");
    let doc = &archive.document;
    let blocks: Vec<Block> = doc.blocks.iter().cloned().collect();
    /* Two cells of the body's table and of the box's, and the box itself. */
    assert_eq!(added(&blocks), 1 + 1 + 1, "the body");
    let header = doc.headers.values().next().expect("a header");
    assert_eq!(added(header), 1 + 1, "the header");
    for (name, story) in [
        ("the footer", doc.footers.values().next().expect("a footer")),
        ("a footnote", &doc.footnote_stories[&1].body),
        ("an endnote", &doc.endnote_stories[&1].body),
    ] {
        assert_eq!(added(story), 1 + 1, "{name}");
        assert!(
            story.last().and_then(Block::as_paragraph).is_some(),
            "{name}"
        );
    }
    let by_archive = write_docx(&archive, doc).expect("written");
    for (how, now) in [("the archive", by_archive), ("the tree", saved(doc))] {
        for name in ["document", "header1", "footer1", "footnotes", "endnotes"] {
            let name = format!("word/{name}.xml");
            assert_eq!(part(&now, &name), part(&source, &name), "{name} by {how}");
        }
    }
}

#[test]
fn it_is_saved_when_something_is_in_it() {
    let source = document(TABLE);
    let doc = read(&source);
    assert_eq!(doc.blocks.len(), 2);
    let before = part(&source, "word/document.xml");
    let typed = doc.insert_text(at(1, 0), "x");
    let now = part(&saved(&typed), "word/document.xml");
    let text = "<w:p><w:r><w:t xml:space=\"preserve\">x</w:t></w:r></w:p>";
    assert_eq!(now, before.replace("</w:tbl>", &format!("</w:tbl>{text}")));
    assert_eq!(read(&saved(&typed)).blocks.len(), 2, "no second one");
    /* A letter in the table is no reason to write it. */
    let cell = BlockPath::top(0).push(PathStep::Cell { row: 0, col: 0 });
    let letter = LogicalPos::new(cell.push(PathStep::Block(0)), 4);
    let now = part(&saved(&doc.insert_text(letter, "!")), "word/document.xml");
    assert!(now.contains("cell!"), "{now}");
    assert!(now.contains("</w:tbl><w:sectPr/>"), "{now}");
}

#[test]
fn an_empty_line_that_was_made_is_saved() {
    let doc = read(&document(TABLE));
    let two = doc.split_paragraph(at(1, 0));
    assert_eq!(two.blocks.len(), 3);
    assert_eq!(read(&saved(&two)).blocks.len(), 3, "Enter in it");
    let centred = doc.set_alignment(at(1, 0), at(1, 0), engine::Alignment::Center);
    let again = read(&saved(&centred));
    let last = again.blocks.last().and_then(Block::as_paragraph);
    let last = last.expect("the paragraph");
    assert!(!last.is_added(), "centred");
    assert_eq!(last.props.alignment, Some(engine::Alignment::Center));
}

/// Without the table in front of it, it is what holds the place.
#[test]
fn it_is_saved_where_no_table_is_in_front_of_it() {
    for body in [TABLE.to_owned(), nested()] {
        let mut doc = read(&document(&body));
        doc.blocks.remove(0);
        let now = part(&saved(&doc), "word/document.xml");
        assert!(now.contains("<w:body><w:p"), "{now}");
    }
    let doc = read(&document(&nested()));
    let mut table = doc.blocks[0].as_table().expect("a table").clone();
    table.dirty = true;
    table.source_xml = None;
    table.rows.get_mut(0).expect("a row").cells[0]
        .blocks
        .drain(..2);
    let mut without = doc.clone();
    without.blocks.set(0, Block::Table(table));
    let now = part(&saved(&without), "word/document.xml");
    assert!(!now.contains("cell"), "{now}");
    assert!(now.contains("</w:p></w:tc>"), "a cell needs one: {now}");
}

/// Accepting every change says nothing about it either.
#[test]
fn it_is_an_empty_line_in_the_default_style() {
    let doc = read(&document(TABLE));
    let last = doc.blocks[1].as_paragraph().expect("the paragraph");
    assert!(last.is_added() && last.text.is_empty() && last.spans.is_empty());
    assert_eq!(last.props, doc.new_paragraph().props);
    let decided = doc.resolve_all_revisions(true);
    assert_eq!(added(&decided.blocks.to_vec()), 1);
}
