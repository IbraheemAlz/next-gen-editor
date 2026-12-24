//! Issue #692 — a comment whose marks a file puts between two blocks, cells
//! or rows. What follows such a mark may be a table, or nothing at all: the
//! comment stands in the paragraphs nearest to it, never on a table (where it
//! had no text and no highlight, and was lost with a restored session), and a
//! save leaves the marks where they are.

use crate::opc::archive::read_docx;
use crate::test_fixtures::package_with_document_xml;
use crate::writer::write_docx;
use engine::{DocumentTree, LogicalPos, check_text_offsets};

const START: &str = "<w:commentRangeStart w:id=\"0\"/>";
const END: &str = "<w:commentRangeEnd w:id=\"0\"/>";

fn paragraph(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

fn cell(blocks: &str) -> String {
    format!("<w:tc>{blocks}</w:tc>")
}

/// A table with the cells of its rows, `between` standing between the rows.
fn table(rows: &[&str], between: &str) -> String {
    let rows: Vec<String> = rows
        .iter()
        .map(|cells| format!("<w:tr>{cells}</w:tr>"))
        .collect();
    format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"2000\"/></w:tblGrid>{}</w:tbl>",
        rows.join(between)
    )
}

/// The document of `body`, and the bytes of its part.
fn read(body: &str) -> (Vec<u8>, DocumentTree) {
    let xml = format!(
        "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
         <w:body>{body}<w:sectPr/></w:body></w:document>"
    );
    let package = package_with_document_xml(&xml, &[]);
    let doc = read_docx(&package).expect("it opens").document;
    (package, doc)
}

/// What comment 0 is about; it stands in paragraphs.
#[track_caller]
fn about(doc: &DocumentTree) -> String {
    check_text_offsets(doc).expect("in paragraphs");
    let [range] = &doc.comment_ranges[..] else {
        panic!("{:?}", doc.comment_ranges);
    };
    doc.text_range(range.start.clone(), range.end.clone())
}

fn main_part(package: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(package)).expect("a package");
    let mut part = zip.by_name("word/document.xml").expect("its main part");
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut part, &mut xml).expect("text");
    xml
}

#[test]
fn a_comment_between_blocks_stands_in_the_paragraphs_beside_its_marks() {
    let (a, b) = (paragraph("a"), paragraph("b"));
    let one = table(&[&cell(&paragraph("one"))], "");
    let two = table(&[&cell(&paragraph("two"))], "");
    let row = cell(&paragraph("x")) + &cell(&paragraph("y"));
    let last = cell(&paragraph("z"));
    let cases = [
        ("a table", format!("{a}{START}{one}{END}{b}"), "one\n"),
        ("the last table", format!("{a}{START}{one}{END}"), "one"),
        ("tables", format!("{START}{one}{two}{END}"), "one\ntwo"),
        ("the last paragraph", format!("{a}{START}{b}{END}"), "b"),
        ("up to a table", format!("{START}{a}{END}{one}"), "a"),
        ("nothing, above a table", format!("{START}{END}{one}"), ""),
        (
            "a table in a cell",
            table(&[&cell(&format!("{a}{START}{one}{END}")), &last], ""),
            "one",
        ),
        (
            "from the end of a cell to that of the next one",
            table(
                &[&(cell(&format!("{a}{START}")) + &cell(&format!("{b}{END}")))],
                "",
            ),
            "b",
        ),
        (
            "between rows",
            format!("{}{END}{b}", table(&[&row, &last], START)),
            "z\n",
        ),
    ];
    for (what, body, says) in cases {
        let (package, doc) = read(&body);
        assert_eq!(about(&doc), says, "{what}");
        /* Not edited: the same part. */
        let archive = read_docx(&package).expect("it opens");
        let saved = write_docx(&archive, &doc).expect("it saves");
        assert_eq!(main_part(&saved), main_part(&package), "{what}");
        /* Edited where it begins: each mark stands there once. */
        let at = doc.comment_ranges[0].end.clone();
        let edited = doc.insert_text(LogicalPos::new(at.path, 0), "new ");
        let saved = write_docx(&archive, &edited).expect("it saves");
        let xml = main_part(&saved);
        assert_eq!(xml.matches("<w:commentRangeStart ").count(), 1, "{what}");
        assert_eq!(xml.matches("<w:commentRangeEnd ").count(), 1, "{what}");
        assert!(xml.contains("new "), "{what}");
        about(&read_docx(&saved).expect("it opens").document);
    }
}
