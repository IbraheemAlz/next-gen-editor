//! Issue #1123 — `PAGE \* ROMAN` on the page: in the body, in a footer and in
//! a text box, and what F9 stores for each. How every switch writes a number is
//! in `engine`'s `field_number_tests`.

use super::box_field_tests::{boxes, screen, with_box, with_fields};
use super::live_field_tests::painted_lines;
use super::page_number_commands_tests::shown_with;
use super::shared_page_tests::apply;
use super::*;

/// Eleven pages counted from 4 in letters, so page 11 is `N`.
fn book() -> DocumentTree {
    let line = r"{PAGE|1} is {PAGE \* ROMAN|1} of {NUMPAGES \* alphabetic|1}";
    let boxed = vec![with_fields(r"({PAGE \* roman|1})")];
    let last = with_box(with_fields(line), boxed, 2);
    let mut doc = DocumentTree::from_text(&"\u{000C}".repeat(10));
    doc.blocks.push_back(engine::Block::Paragraph(last));
    doc.body_section.page_num = engine::PageNumType {
        start: Some(4),
        format: engine::PageNumFormat::UpperLetter,
        chapter: None,
    };
    let footer = with_fields(r#"{PAGE \# "000"|1} {PAGE|1}"#);
    doc.with_updated_footer_part("f", vec![engine::Block::Paragraph(footer)])
        .set_section_hf_ref_at(
            engine::LogicalPos::new(engine::BlockPath::top(0), 0),
            false,
            engine::HeaderFooterRole::Default,
            Some("f"),
        )
}

#[test]
fn a_number_is_written_as_its_switch_says_wherever_it_stands() {
    let mut e = tests::test_engine_with_doc(book());
    let footers = (4..=14).zip('D'..='N').map(|(n, c)| format!("{n:03} {c}"));
    let foot = bridge::HeaderFooterArea::Footer;
    assert_eq!(shown_with(&e, foot, false), footers.collect::<Vec<_>>());
    let last = screen(&e).pop().expect("a page");
    let line = last.blocks.last().and_then(LayoutBlock::as_paragraph);
    let source = e.undo.current().nth_paragraph(1).expect("the line").clone();
    let said = painted_lines(line.expect("the line"), &source).concat();
    assert_eq!(said.replace('\u{FFFC}', ""), "N is XIV of k");
    assert_eq!(boxes(&last.floats), ["(xiv)"]);

    apply(&mut e, Command::UpdateFields);
    let doc = e.undo.current();
    let line = doc.nth_paragraph(1).expect("the line");
    assert_eq!(line.text.replace('\u{FFFC}', ""), "N is XIV of k");
    let boxed = line.inline_objects[0].stories().next().expect("a box");
    let boxed = boxed.body[0].as_paragraph().expect("text");
    assert_eq!(boxed.text, "(xiv)");
    let foot = doc.footers["f"][0].as_paragraph().expect("text");
    assert_eq!(foot.text, "004 D");
}

/// A number with an ending has that of the text's language, a count too.
#[test]
fn a_page_and_a_count_have_the_same_language() {
    let mut doc = DocumentTree::from_text("one\u{000C}two");
    doc.style_run_defaults.lang = Some(Box::new(engine::Lang {
        val: Some("de-DE".into()),
        ..Default::default()
    }));
    let line = with_fields(r"{PAGE \* Ordinal|1} {NUMPAGES \* Ordinal|1}");
    let doc = doc
        .with_updated_footer_part("f", vec![engine::Block::Paragraph(line)])
        .set_section_hf_ref_at(
            engine::LogicalPos::new(engine::BlockPath::top(0), 0),
            false,
            engine::HeaderFooterRole::Default,
            Some("f"),
        );
    let e = tests::test_engine_with_doc(doc);
    let foot = bridge::HeaderFooterArea::Footer;
    assert_eq!(shown_with(&e, foot, false), ["1. 2.", "2. 2."]);
}
