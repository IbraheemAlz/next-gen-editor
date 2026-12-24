//! Issue #1147 — Update Fields with a table of contents in a table cell or a
//! text box: the pages it names, the caret in it, one undo step; and a new one
//! put into a cell.

use super::shared_page_tests::{INCH, LETTER, apply, at_scale_1, sect};
use super::*;
use format_docx::test_fixtures::settings_docx;

pub(super) fn paragraph(style: &str, text: &str) -> String {
    let style = match style {
        "" => String::new(),
        s => format!("<w:pPr><w:pStyle w:val=\"{s}\"/></w:pPr>"),
    };
    format!("<w:p>{style}<w:r><w:t>{text}</w:t></w:r></w:p>")
}

pub(super) const BREAK: &str = "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>";

fn end(kind: &str) -> String {
    format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>")
}

/// A list that says `old`, as Word writes it, `Behind` behind it.
pub(super) fn list(old: &str) -> String {
    let code =
        r#"<w:r><w:instrText xml:space="preserve"> TOC \o "1-3" \h \z \u </w:instrText></w:r>"#;
    format!(
        "<w:p>{}{code}{}<w:r><w:t>{old}</w:t></w:r></w:p><w:p>{}<w:r><w:t>Behind</w:t></w:r></w:p>",
        end("begin"),
        end("separate"),
        end("end"),
    )
}

pub(super) fn cell(inner: &str) -> String {
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"9000\" w:type=\"dxa\"/></w:tblPr><w:tblGrid><w:gridCol \
         w:w=\"9000\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"9000\" w:type=\"dxa\"/></w:tcPr>\
         {inner}</w:tc></w:tr></w:tbl>"
    )
}

/// `front`, a heading on page 2 and one on page 3.
fn open(front: &str) -> Engine {
    let body = format!(
        "{front}{BREAK}{}{BREAK}{}",
        paragraph("Heading1", "First"),
        paragraph("Heading1", "Second"),
    );
    let mut e = at_scale_1(DocumentTree::from_text(""));
    let open = Command::OpenDocument {
        bytes: settings_docx(&body, &sect("", LETTER, INCH, ""), "", ""),
        format: DocFormat::Docx,
        name: Some("contents.docx".into()),
        defaults: None,
        limits: None,
        password: None,
    };
    apply(&mut e, open);
    e
}

fn in_cell(block: u32, offset: u32) -> bridge::LogicalPos {
    let steps = vec![
        bridge::PathStep::Block { idx: 0 },
        bridge::PathStep::Cell { row: 0, col: 0 },
        bridge::PathStep::Block { idx: block },
    ];
    bridge::LogicalPos {
        path: bridge::BlockPath { steps },
        offset,
    }
}

fn cell_texts(e: &Engine) -> Vec<String> {
    let doc = e.undo.current();
    let texts = (0..).map_while(|b| {
        let p = doc.paragraph_at_path(&to_engine_pos(in_cell(b, 0)).path)?;
        Some(p.text.clone())
    });
    texts.collect()
}

fn put_caret(e: &mut Engine, at: bridge::LogicalPos) {
    let range = bridge::LogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    let select = Command::SetSelection { range, caret: at };
    apply(e, select);
}

fn caret(e: &Engine) -> bridge::LogicalPos {
    e.selection.as_ref().expect("a caret").caret.clone()
}

#[test]
fn update_fields_brings_the_list_in_a_cell_up_to_date() {
    let mut e = open(&cell(&list("Old")));
    put_caret(&mut e, in_cell(1, 3));
    let steps = e.undo.depth();
    apply(&mut e, Command::UpdateFields);
    assert_eq!(cell_texts(&e), ["First\t2", "Second\t3", "Behind"]);
    assert_eq!(caret(&e), in_cell(2, 3), "behind the text it stood behind");
    assert_eq!(e.undo.depth(), steps + 1, "one step");

    apply(&mut e, Command::UpdateFields);
    assert_eq!(e.undo.depth(), steps + 1, "nothing left to update");

    /* Text goes where the caret is, whatever place the command names. */
    let heading = bridge::LogicalPos {
        path: bridge::BlockPath::top(2),
        offset: 0,
    };
    put_caret(&mut e, heading);
    let more = Command::InsertText {
        at: None,
        text: "The ".into(),
    };
    apply(&mut e, more);
    put_caret(&mut e, in_cell(1, 2));
    apply(&mut e, Command::UpdateFields);
    assert_eq!(cell_texts(&e), ["The First\t2", "Second\t3", "Behind"]);
    assert_eq!(caret(&e), in_cell(0, 0), "in the list: at its start");

    apply(&mut e, Command::Undo);
    apply(&mut e, Command::Undo);
    apply(&mut e, Command::Undo);
    assert_eq!(cell_texts(&e), ["Old", "Behind"]);
}

#[test]
fn a_new_list_goes_into_the_cell_the_caret_is_in() {
    let mut e = open(&cell(&paragraph("", "Contents")));
    let steps = e.undo.depth();
    let insert = Command::InsertToc {
        at: Some(in_cell(0, 8)),
        switches: bridge::TocSwitches::default(),
    };
    apply(&mut e, insert);
    assert_eq!(cell_texts(&e), ["Contents", "First\t2", "Second\t3"]);
    assert_eq!(e.undo.depth(), steps + 1);
    assert_eq!(caret(&e), in_cell(2, 8), "at the end of the cell");
    apply(&mut e, Command::UpdateFields);
    assert_eq!(e.undo.depth(), steps + 1, "it is up to date");
    apply(&mut e, Command::Undo);
    assert_eq!(cell_texts(&e), ["Contents"]);
}

/// As in the body: the letters that are left stay, and nothing of the field.
#[test]
fn a_deletion_over_one_end_of_the_list_leaves_no_half_of_it() {
    let inner = paragraph("", "above") + &list("Old") + &paragraph("", "below");
    let whole = ["above", "First\t2", "Second\t3", "Behind", "below"];
    for (from, to, left) in [
        (
            (0, 4),
            (1, 2),
            ["abovrst\t2", "Second\t3", "Behind", "below"],
        ),
        ((2, 3), (3, 2), ["above", "First\t2", "Sechind", "below"]),
    ] {
        let mut e = open(&cell(&inner));
        apply(&mut e, Command::UpdateFields);
        assert_eq!(cell_texts(&e), whole);
        let range = bridge::LogicalRange {
            start: in_cell(from.0, from.1),
            end: in_cell(to.0, to.1),
        };
        let caret = range.end.clone();
        apply(&mut e, Command::SetSelection { range, caret });
        let delete = Command::DeleteAtCaret {
            forward: true,
            by_word: false,
        };
        apply(&mut e, delete);
        assert_eq!(cell_texts(&e), left);
        let doc = e.undo.current();
        assert!(doc.toc_regions().is_empty());
        let paragraphs =
            (0..).map_while(|b| doc.paragraph_at_path(&to_engine_pos(in_cell(b, 0)).path));
        let halves = paragraphs.flat_map(|p| &p.fields).filter(|f| !f.is_local());
        assert_eq!(halves.count(), 0, "{left:?}");

        apply(&mut e, Command::Undo);
        assert_eq!(cell_texts(&e), whole);
        let regions = e.undo.current().toc_regions();
        assert!(regions.len() == 1 && regions[0].closed);
    }
}
