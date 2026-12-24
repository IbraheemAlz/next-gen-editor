//! Issue #606 — the pages and the PDF of this tool are the editor's: there is
//! no second layout here with line heights and tables of its own.

use super::*;

fn run(body: &str, opts: EngineLayoutOpts) -> DocResult {
    let bytes = format_docx::test_fixtures::docx_with_body(body);
    run_one("made.docx", &bytes, false, None, opts, false)
}

const LAID_OUT: EngineLayoutOpts = EngineLayoutOpts {
    enabled: true,
    budget: Duration::from_secs(600),
};

/// Twenty-five rows of three cells fill one page as a table. Written below one
/// another, as the tool's own layout had them, they took three.
#[test]
fn a_table_takes_the_pages_it_has_in_the_editor() {
    let cell = "<w:tc><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc>";
    let row = format!("<w:tr>{}</w:tr>", cell.repeat(3));
    let table = format!(
        "<w:tbl><w:tblPr/><w:tblGrid>{}</w:tblGrid>{}</w:tbl><w:p/>",
        r#"<w:gridCol w:w="3000"/>"#.repeat(3),
        row.repeat(25)
    );
    let rec = run(&table, LAID_OUT);
    assert_eq!(rec.outcome, Outcome::Ok, "{:?}", rec.message);
    let pages = (rec.engine_page_count, rec.pdf_pages, rec.page_count_after);
    assert_eq!(pages, (Some(1), Some(1), Some(1)));
    assert_eq!(rec.page_count_stable, Some(true));
    assert!(rec.pdf_bytes_len.is_some_and(|len| len > 1000));
}

#[test]
fn a_run_without_layout_says_nothing_about_pages() {
    let off = EngineLayoutOpts {
        enabled: false,
        ..LAID_OUT
    };
    let rec = run("<w:p><w:r><w:t>text</w:t></w:r></w:p>", off);
    assert_eq!(rec.outcome, Outcome::Ok);
    assert_eq!(rec.plain_text_equal, Some(true));
    let pages = (rec.engine_page_count, rec.pdf_pages, rec.page_count_after);
    assert_eq!(pages, (None, None, None));
}
