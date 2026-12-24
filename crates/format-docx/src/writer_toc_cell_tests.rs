//! Issue #1147 — a table of contents a file has in a table cell. Its field
//! ends in a later paragraph of the cell, as Word writes it.

use super::*;
use engine::{Block, PathStep};

const HOME: [PathStep; 2] = [PathStep::Block(0), PathStep::Cell { row: 0, col: 0 }];

const TAB: &str = "<w:r><w:tab/></w:r>";

fn mark(kind: &str) -> String {
    format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#)
}

fn run(text: &str) -> String {
    format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

fn p(parts: &[&str]) -> String {
    format!("<w:p>{}</w:p>", parts.concat())
}

/// A table of one cell with `blocks` in it.
fn in_a_cell(blocks: &str) -> String {
    format!(
        r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr>{blocks}</w:tc></w:tr></w:tbl>"#
    )
}

/// The page number of an entry, as Word writes it.
fn page(number: &str) -> String {
    let code = r#"<w:r><w:instrText xml:space="preserve"> PAGEREF _Toc1 \h </w:instrText></w:r>"#;
    let (begin, separate, end) = (mark("begin"), mark("separate"), mark("end"));
    [&begin, code, &separate, &run(number), &end].concat()
}

fn cell_texts(doc: &DocumentTree) -> Vec<String> {
    let Some(Block::Table(table)) = doc.blocks.front() else {
        panic!("a table");
    };
    let cell = &table.rows[0].cells[0].blocks;
    let paragraphs = cell.iter().filter_map(Block::as_paragraph);
    paragraphs.map(|p| p.text.to_string()).collect()
}

/// The cells of a file with a contents field, the texts in front of its
/// entries and behind them.
fn cells() -> Vec<(&'static str, String, &'static [&'static str], &'static str)> {
    let begin = [mark("begin"), CODE.to_owned(), mark("separate")].concat();
    let end = mark("end");
    let first = p(&[&begin, &run("Old"), TAB, &page("7")]);
    let second = p(&[&run("Older"), TAB, &page("8")]);
    vec![
        (
            "as Word",
            [first.clone(), second.clone(), p(&[&end])].concat(),
            &[],
            "",
        ),
        (
            "a title in front, text behind",
            [
                p(&[&run("Contents")]),
                first.clone(),
                p(&[&end, &run("Mine")]),
            ]
            .concat(),
            &["Contents"],
            "Mine",
        ),
        (
            "the field begins behind words",
            [
                p(&[&run("List: "), &begin, &run("Old")]),
                second,
                p(&[&end]),
            ]
            .concat(),
            &["List: "],
            "",
        ),
    ]
}

#[test]
fn update_fields_finds_the_contents_of_a_cell() {
    for (what, cell, before, behind) in cells() {
        let (xml, archive) = open(&in_a_cell(&cell));
        let doc = &archive.document;
        let regions = doc.toc_regions();
        assert_eq!(regions.len(), 1, "{what}");
        assert_eq!(regions[0].home, HOME, "{what}");
        assert!(regions[0].closed, "{what}");
        let bytes = write_docx(&archive, doc).expect("write");
        assert_eq!(document_xml_of(&bytes), xml, "{what}: untouched");

        let (updated, changed) = doc.regenerate_tocs(PAGE);
        assert!(changed, "{what}");
        let mut expected: Vec<String> = before.iter().map(|t| (*t).to_owned()).collect();
        expected.extend(["One\t1".to_owned(), "Two\t1".to_owned(), behind.to_owned()]);
        if what == "the field begins behind words" {
            expected[0] = "List: One\t1".to_owned();
            expected.remove(1);
        }
        let mut found = cell_texts(&updated);
        /* An empty paragraph closes the field, or the last entry does. */
        if behind.is_empty() && found.len() < expected.len() {
            found.push(String::new());
        }
        assert_eq!(found, expected, "{what}");
        let (again, _, _) = saved(&archive, &updated);
        assert_eq!(cell_texts(&again), cell_texts(&updated), "{what}");
        assert_eq!(again.toc_regions().len(), 1, "{what}");
        assert!(!again.regenerate_tocs(PAGE).1, "{what}: up to date");
    }
}

/// An edit in an entry, or beside the field, is all that changes.
#[test]
fn a_letter_in_the_cell_is_all_that_changes() {
    for (what, cell, _, _) in cells() {
        let (xml, archive) = open(&in_a_cell(&cell));
        let entry = archive.document.toc_regions()[0].first;
        let at = BlockPath::top(0)
            .push(PathStep::Cell { row: 0, col: 0 })
            .push(PathStep::Block(entry));
        let text = &archive.document.paragraph_at_path(&at).expect("it").text;
        let old = text.find("Old").expect("the entry") as u32;
        let typed = archive
            .document
            .insert_text(LogicalPos::new(at, old + 1), "X");
        let (again, saved_xml, _) = saved(&archive, &typed);
        assert_eq!(saved_xml, xml.replacen("Old", "OXld", 1), "{what}");
        assert!(again.toc_regions()[0].closed, "{what}");
    }
}
