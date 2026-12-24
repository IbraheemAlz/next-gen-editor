//! Issue #1316 — where the caret stands in a document that was just opened:
//! in its first paragraph, wherever that is.

use super::*;
use format_docx::test_fixtures::docx_with_body;

fn apply(e: &mut Engine, cmd: Command) -> Event {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut answer = Box::pin(e.apply(cmd));
    match answer.as_mut().poll(&mut cx) {
        Poll::Ready(Event::Error { message, .. }) => panic!("{message}"),
        Poll::Ready(answer) => answer,
        Poll::Pending => panic!("Engine::apply waits in a native test"),
    }
}

fn opened(body: &str) -> Engine {
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text("before"));
    let open = Command::OpenDocument {
        bytes: docx_with_body(body),
        format: DocFormat::Docx,
        name: None,
        defaults: None,
        limits: None,
        password: None,
    };
    apply(&mut e, open);
    e
}

fn paragraph(text: &str) -> String {
    format!(r#"<w:p><w:r><w:rPr><w:sz w:val="38"/></w:rPr><w:t>{text}</w:t></w:r></w:p>"#)
}

fn table(cell: &str) -> String {
    let grid = r#"<w:tblPr/><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>"#;
    format!("<w:tbl>{grid}<w:tr><w:tc>{cell}</w:tc></w:tr></w:tbl>")
}

/// A table first, a table in a table first, a document that is a table and
/// nothing else but the paragraph Word wants behind it: what is typed goes in
/// front of the first word, an arrow key moves one letter on, and the toolbar
/// shows the look of that word.
#[test]
fn typing_goes_into_the_first_cell_of_a_document_that_begins_with_a_table() {
    let inner = table(&paragraph("one")) + &paragraph("two");
    let behind = paragraph("behind");
    for body in [
        table(&paragraph("one")) + &behind,
        table(&inner) + &behind,
        table(&paragraph("one")) + "<w:p/>",
        paragraph("one") + &table(&behind),
    ] {
        let mut e = opened(&body);
        let first = e.undo.current().path_to_first_paragraph_deep();
        let first = first.expect("a paragraph");
        let evt = apply(
            &mut e,
            Command::MoveCaret {
                direction: MoveDirection::Right,
                extend: false,
            },
        );
        let Event::SelectionChanged { attrs_at_caret, .. } = evt else {
            panic!("{evt:?}");
        };
        assert_eq!(attrs_at_caret.font_size, 19.0, "{body}");
        let caret = e.selection.as_ref().expect("a caret").caret.clone();
        assert_eq!(bridge_to_engine_path(caret.path), first, "{body}");
        assert_eq!(caret.offset, 1, "{body}");

        let mut e = opened(&body);
        let text = "Z".to_owned();
        apply(&mut e, Command::InsertText { at: None, text });
        let doc = e.undo.current();
        let read = doc.paragraph_at_path(&first).map(|p| p.text.as_str());
        assert_eq!(read, Some("Zone"), "{body}");
    }
}
