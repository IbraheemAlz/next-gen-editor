//! Files that say something strange, in the editor: two bodies (issue #200),
//! an object mark among the letters (#619), a last section without content
//! (#1278). How they are read and written is `format-docx`'s
//! (`odd_files_tests.rs`); here they lie on pages, take an edit, an undo and a
//! save.

use super::*;
use format_docx::test_fixtures::package_with_document_xml;

const ROOT: &str =
    r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#;
const PAGE: &str = r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>"#;

fn paragraph(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

/// The document with `body` behind the root's start tag, opened; its pages are
/// `pages` before and after an edit, an undo and a save.
fn opens_as(body: &str, words: &str, pages: usize) -> Engine {
    let mut e = Engine::new_headless(DocumentTree::from_text(""));
    let open = |e: &mut Engine, bytes| {
        let event = e.apply_sync(Command::OpenDocument {
            bytes,
            format: DocFormat::Docx,
            name: None,
            defaults: None,
            limits: None,
            password: None,
        });
        assert!(matches!(event, Event::DocumentLoaded { .. }), "{event:?}");
    };
    let sound = |e: &Engine, words: &str, pages: usize| {
        assert_eq!(e.undo.current().to_plain_text(), words);
        assert_eq!(e.layout_page_count_for_fuzzing(), pages, "{words}");
        e.check_invariants_for_fuzzing().expect("invariants");
        e.check_object_marks_for_fuzzing().expect("object marks");
    };
    open(
        &mut e,
        package_with_document_xml(&format!("{ROOT}{body}</w:document>"), &[]),
    );
    sound(&e, words, pages);

    let end = to_bridge_pos(e.undo.current().end_of_document());
    e.apply_sync(Command::SetSelection {
        range: BridgeLogicalRange {
            start: end.clone(),
            end: end.clone(),
        },
        caret: end,
    });
    e.apply_sync(Command::InsertText {
        at: None,
        text: "!".into(),
    });
    sound(&e, &format!("{words}!"), pages);
    e.apply_sync(Command::SplitParagraph { at: None });
    sound(&e, &format!("{words}!\n"), pages);
    e.apply_sync(Command::Undo);
    e.apply_sync(Command::Undo);
    sound(&e, words, pages);
    e.apply_sync(Command::Redo);

    let Event::DocumentSaved { bytes, .. } = e.apply_sync(Command::SaveDocx) else {
        panic!("not saved");
    };
    open(&mut e, bytes);
    sound(&e, &format!("{words}!"), pages);
    e
}

#[test]
fn both_bodies_are_on_the_pages() {
    let second = format!("<w:body>{}{PAGE}</w:body>", paragraph("two"));
    let first = format!("<w:body>{}</w:body>", paragraph("one"));
    opens_as(&format!("{first}{second}"), "one\ntwo", 1);
    let first = format!("<w:body>{}{PAGE}</w:body>", paragraph("one"));
    opens_as(&format!("{first}{second}"), "one\ntwo", 2);
}

#[test]
fn an_object_mark_among_the_letters_shows_nothing() {
    let body = format!("<w:body>{}{PAGE}</w:body>", paragraph("a\u{FFFC}b"));
    opens_as(&body, "ab", 1);
}

#[test]
fn a_last_section_without_content_makes_no_page() {
    let ends = format!("<w:p><w:pPr>{PAGE}</w:pPr><w:r><w:t>one</w:t></w:r></w:p>");
    opens_as(&format!("<w:body>{ends}{PAGE}</w:body>"), "one", 1);
}
