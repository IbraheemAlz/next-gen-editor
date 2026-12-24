//! Issue #1147 — a table of contents a file has in a table cell. Its field
//! ends in a later paragraph of the cell, as Word writes it.

use super::*;
use crate::error::DocxWarning;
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

/// A table of one row with a cell of each of `cells`.
fn table(cells: &[&str]) -> String {
    let column = r#"<w:gridCol w:w="4000"/>"#.repeat(cells.len());
    let cell = |blocks: &&str| {
        format!(r#"<w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr>{blocks}</w:tc>"#)
    };
    let cells: String = cells.iter().map(cell).collect();
    format!("<w:tbl><w:tblPr/><w:tblGrid>{column}</w:tblGrid><w:tr>{cells}</w:tr></w:tbl>")
}

/// The beginning of the field, up to its result.
fn begin() -> String {
    [mark("begin"), CODE.to_owned(), mark("separate")].concat()
}

/// The page number of an entry, as Word writes it.
fn page(number: &str) -> String {
    let code = r#"<w:r><w:instrText xml:space="preserve"> PAGEREF _Toc1 \h </w:instrText></w:r>"#;
    let (begin, separate, end) = (mark("begin"), mark("separate"), mark("end"));
    [&begin, code, &separate, &run(number), &end].concat()
}

/// An old entry, `front` before it.
fn entry(front: &str, name: &str) -> String {
    p(&[front, &run(name), TAB, &page("7")])
}

/// The same as Word writes it with `\h`: all of it one link.
fn linked(front: &str, name: &str) -> String {
    let hidden = "<w:r><w:rPr><w:webHidden/></w:rPr><w:tab/></w:r>";
    let link = format!(
        r#"<w:hyperlink w:anchor="_Toc1" w:history="1">{}{hidden}{}</w:hyperlink>"#,
        run(name),
        page("7")
    );
    p(&[front, &link])
}

/// `blocks` as Word's gallery puts a table of contents in.
fn in_a_control(blocks: &str) -> String {
    format!(
        "<w:sdt><w:sdtPr><w:id w:val=\"77\"/><w:docPartObj><w:docPartGallery \
         w:val=\"Table of Contents\"/><w:docPartUnique/></w:docPartObj></w:sdtPr>\
         <w:sdtContent>{blocks}</w:sdtContent></w:sdt>"
    )
}

/// The texts of the cell `home` leads to.
fn texts_at(doc: &DocumentTree, home: &[PathStep]) -> Vec<String> {
    let at = |b: u32| BlockPath {
        steps: home.iter().copied().chain([PathStep::Block(b)]).collect(),
    };
    let there = (0..).map_while(|b| doc.block_at(&at(b)));
    let paragraphs = there.filter_map(Block::as_paragraph);
    paragraphs.map(|p| p.text.to_string()).collect()
}

/// What a cell of a file holds, and its texts after an update.
fn cells() -> Vec<(&'static str, String, Vec<&'static str>)> {
    let (begin, end) = (begin(), mark("end"));
    let words = p(&[&run("Contents")]);
    let old = entry(&begin, "Old") + &entry("", "Older");
    let links = linked(&begin, "Old") + &linked("", "Older");
    vec![
        (
            "as Word",
            [&old, &p(&[&end])].map(String::as_str).concat(),
            vec!["One\t1", "Two\t1", ""],
        ),
        (
            "a title in front, text behind",
            [&words, &old, &p(&[&end, &run("Mine")])]
                .map(String::as_str)
                .concat(),
            vec!["Contents", "One\t1", "Two\t1", "Mine"],
        ),
        (
            "the field begins behind words",
            p(&[&run("List: "), &begin, &run("Old")]) + &entry("", "Older") + &p(&[&end]),
            vec!["List: One\t1", "Two\t1", ""],
        ),
        (
            "links in the control of the gallery",
            in_a_control(&[&words, &links, &p(&[&end])].map(String::as_str).concat()) + "<w:p/>",
            vec!["Contents", "One\t1", "Two\t1", "", ""],
        ),
    ]
}

#[test]
fn update_fields_finds_the_contents_of_a_cell() {
    for (what, cell, new) in cells() {
        let (xml, archive) = open(&table(&[&cell]));
        let doc = &archive.document;
        let regions = doc.toc_regions();
        assert_eq!(regions.len(), 1, "{what}");
        assert_eq!(regions[0].home, HOME, "{what}");
        assert!(regions[0].closed, "{what}");
        let bytes = write_docx(&archive, doc).expect("write");
        assert_eq!(document_xml_of(&bytes), xml, "{what}: untouched");

        let (updated, changed) = doc.regenerate_tocs(PAGE);
        assert!(changed, "{what}");
        assert_eq!(texts_at(&updated, &HOME), new, "{what}");
        let (again, xml, _) = saved(&archive, &updated);
        assert_eq!(texts_at(&again, &HOME), new, "{what}");
        assert_eq!(again.toc_regions().len(), 1, "{what}");
        assert!(!again.regenerate_tocs(PAGE).1, "{what}: up to date");
        /* The control still holds the list, and nothing else. */
        let held = xml.split_once("<w:sdtContent>");
        let held = held.and_then(|(_, rest)| rest.split_once("</w:sdtContent>"));
        assert_eq!(held.is_some(), cell.contains("<w:sdt>"), "{what}");
        if let Some((held, rest)) = held {
            for text in [">Contents<", ">One<", ">Two<", "\"end\""] {
                assert!(held.contains(text), "{what}: {text} in {held}");
            }
            assert!(rest.starts_with("</w:sdt><w:p/></w:tc>"), "{rest}");
        }
    }
}

/// An edit in an entry, or beside the field, is all that changes.
#[test]
fn a_letter_in_the_cell_is_all_that_changes() {
    for (what, cell, _) in cells() {
        let (xml, archive) = open(&table(&[&cell]));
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

/// Who opens such a file is told of nothing: no mark of the list was ignored.
/// What is wrong beside it or in it is said, once.
#[test]
fn a_list_that_is_read_whole_is_nothing_to_tell() {
    let told = |cell: &str| open(&table(&[cell])).1.warnings;
    for (what, cell, _) in cells() {
        assert_eq!(told(&cell), [], "{what}");
    }
    let end = p(&[&mark("end")]);
    let list = entry(&begin(), "Old") + &end;
    let stray = DocxWarning::StrayFieldChar { kind: "end".into() };
    assert_eq!(told(&(list.clone() + &end)), [stray.clone()]);
    assert_eq!(told(&(end.clone() + &list)), [stray.clone()]);
    let inside = entry(&begin(), "Old") + &p(&[&mark("end"), &mark("end")]);
    assert_eq!(told(&inside), [stray]);
    let odd = list.replacen("<w:p>", r#"<w:p><w:pPr><w:ind w:left="wide"/></w:pPr>"#, 1);
    let found = told(&odd);
    assert_eq!(found.len(), 1, "{found:?}");
}

/// A list begins in the paragraph another one ends in, and one stands in a
/// table in the cell.
#[test]
fn two_lists_in_a_cell_and_one_in_a_table_in_it() {
    let end = mark("end");
    let second = p(&[&end, &begin(), &run("Gone")]);
    let inner = table(&[&(entry(&begin(), "Old") + &p(&[&end]))]);
    let cell = [
        &entry(&begin(), "Old"),
        &second,
        &p(&[&end]),
        &inner,
        "<w:p/>",
    ]
    .concat();
    let (xml, archive) = open(&table(&[&cell]));
    let doc = &archive.document;
    let deep = [&HOME[..], &[PathStep::Block(3), HOME[1]]].concat();
    let found = |doc: &DocumentTree| -> Vec<(Vec<PathStep>, u32, u32, bool)> {
        let regions = doc.toc_regions().into_iter();
        regions
            .map(|r| (r.home, r.first, r.last, r.closed))
            .collect()
    };
    let here = HOME.to_vec();
    assert_eq!(
        found(doc),
        [
            (here.clone(), 0, 1, true),
            (here.clone(), 1, 2, true),
            (deep.clone(), 0, 1, true)
        ]
    );
    let bytes = write_docx(&archive, doc).expect("write");
    assert_eq!(document_xml_of(&bytes), xml, "untouched");

    let (updated, _) = doc.regenerate_tocs(PAGE);
    let (again, _, _) = saved(&archive, &updated);
    for doc in [&updated, &again] {
        let texts = texts_at(doc, &HOME);
        assert_eq!(texts[..4], ["One\t1", "Two\t1", "One\t1", "Two\t1"]);
        let table = doc.toc_regions().pop().expect("the inner one").home;
        assert_eq!(texts_at(doc, &table), ["One\t1", "Two\t1", ""]);
    }
    assert!(!again.regenerate_tocs(PAGE).1, "up to date");
}

/// What ends in another cell, or never, or behind a table is no list: it stays
/// markup, and no edit loses it.
#[test]
fn a_field_that_leaves_its_cell_stays_as_the_file_has_it() {
    let old = entry(&begin(), "Old") + &p(&[&run("More")]);
    let end = p(&[&mark("end"), &run("Behind")]);
    let between = table(&["<w:p/>"]);
    for (what, table) in [
        ("in another cell", table(&[&old, &end])),
        ("never", table(&[&old, "<w:p/>"])),
        (
            "behind a table",
            table(&[&[&old, &between, &end].map(String::as_str).concat()]),
        ),
    ] {
        let (xml, archive) = open(&table);
        assert!(archive.document.toc_regions().is_empty(), "{what}");
        let at = BlockPath::top(0)
            .push(PathStep::Cell { row: 0, col: 0 })
            .push(PathStep::Block(0));
        let typed = archive.document.insert_text(LogicalPos::new(at, 1), "X");
        let bytes = write_docx(&archive, &typed).expect("write");
        assert_eq!(
            document_xml_of(&bytes),
            xml.replacen("Old", "OXld", 1),
            "{what}"
        );
    }
}
