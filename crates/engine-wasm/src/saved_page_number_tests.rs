//! Issue #1119 — the page number a header or footer stores in the file: it is
//! another one on every page, and Word works it out when it opens the file. So
//! a save leaves it alone in a part nobody edited.

use super::*;
use format_docx::test_fixtures::{part_scoped_media_docx, zip_entries};
use settings_toggle_tests::{entries, save};
use shared_page_tests::{apply, at_scale_1};

fn field(code: &str, stored: &str) -> String {
    let mark = |kind| format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>");
    let code = format!("<w:r><w:instrText xml:space=\"preserve\"> {code} </w:instrText></w:r>");
    let stored = format!("<w:r><w:t>{stored}</w:t></w:r>");
    [mark("begin"), code, mark("separate"), stored, mark("end")].concat()
}

/// Three pages with a header and a footer that store `page` and `count`.
fn file(page: &str, count: &str) -> Vec<u8> {
    let mut parts = entries(&part_scoped_media_docx(b"", b""));
    let mut put = |name: &str, content: String| {
        let xml = String::from_utf8(parts.remove(name).expect(name)).expect("text");
        let (head, rest) = xml.split_once("<w:p>").expect("a paragraph");
        let (_, tail) = rest.rsplit_once("</w:p>").expect("its end");
        parts.insert(name.into(), [head, &content, tail].concat().into_bytes());
    };
    let number = field("PAGE \\* MERGEFORMAT", page);
    let line = |text: &str| {
        format!("<w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
    };
    put(
        "word/document.xml",
        ["one", "two", "three"].map(line).concat(),
    );
    put("word/header1.xml", format!("<w:p>{number}</w:p>"));
    let of = "<w:r><w:t xml:space=\"preserve\"> of </w:t></w:r>";
    let count = field("NUMPAGES", count);
    put(
        "word/footer1.xml",
        format!("<w:p>{number}{of}{count}</w:p>"),
    );
    zip_entries(parts.iter().map(|(n, b)| (n.as_str(), &b[..])).collect())
}

fn opened(bytes: &[u8]) -> Engine {
    let mut e = at_scale_1(DocumentTree::from_text(""));
    let file = Command::OpenDocument {
        bytes: bytes.to_vec(),
        format: DocFormat::Docx,
        name: Some("report.docx".into()),
        defaults: None,
        limits: None,
        password: None,
    };
    apply(&mut e, file);
    e
}

/// The text of the header and of the footer in the saved file.
fn stored(e: &mut Engine) -> [String; 2] {
    let parts = entries(&save(e));
    ["word/header1.xml", "word/footer1.xml"].map(|name| {
        let xml = std::str::from_utf8(&parts[name]).expect("text");
        let text = |piece: &str| Some(piece.split_once('>')?.1.split_once("</w:t>")?.0.to_owned());
        xml.split("<w:t").skip(1).filter_map(text).collect()
    })
}

#[test]
fn a_file_that_was_only_opened_keeps_its_bytes() {
    for (page, count) in [("1", "3"), ("2", "3"), ("14", "20"), ("", "")] {
        let file = file(page, count);
        let mut e = opened(&file);
        assert!(
            entries(&save(&mut e)) == entries(&file),
            "{page} of {count}"
        );

        /* Another line of text is no reason to touch them either. */
        let (at, text) = (Some(bpos_top(0, 0)), "Page ".into());
        apply(&mut e, Command::InsertText { at, text });
        assert_eq!(stored(&mut e), [page.into(), format!("{page} of {count}")]);
    }
}

#[test]
fn an_edited_footer_gets_the_numbers_of_today() {
    let mut e = opened(&file("14", "20"));
    let (page, area, slot) = (1, bridge::HeaderFooterArea::Footer, None);
    apply(&mut e, Command::EnterHeaderFooter { page, area, slot });
    let (at, text) = (Some(bpos_top(0, 0)), "Page ".into());
    apply(&mut e, Command::InsertText { at, text });
    assert_eq!(stored(&mut e), ["14", "Page 1 of 3"]);

    apply(&mut e, Command::Undo);
    assert_eq!(stored(&mut e), ["14", "14 of 20"], "taken back");

    /* F9 is asked for. */
    apply(&mut e, Command::UpdateFields);
    assert_eq!(stored(&mut e), ["1", "1 of 3"]);
}
