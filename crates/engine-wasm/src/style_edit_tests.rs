//! "Edit style": the change is on the page at once, wherever the style is
//! used (issue #966).

use super::*;
use crate::review_record_tests::{done, open, parts, save};
use crate::story_tab_tests::apply;

fn edit(e: &mut Engine, style_id: &str, properties: BridgeStyleProperties) {
    done(apply(
        e,
        Command::ModifyStyle {
            style_id: style_id.into(),
            properties,
        },
    ));
}

fn shape(e: &Engine) -> u64 {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    layout::geometry_fingerprint(&pages)
}

/// Issue #966 — a document with a footnote, a header and a text box looks
/// after the change as it does when it is saved and opened again.
#[test]
fn an_edited_style_shows_in_notes_and_text_boxes_at_once() {
    let source = include_bytes!("../../format-docx/tests/fixtures/lists_and_headings.docx");
    let mut e = open(source);
    let was = shape(&e);
    let para_props = bridge::BridgeParaPropertiesPatch {
        alignment: Some(BridgeAlignment::Center),
        space_after_pt: Some(7.0),
        ..Default::default()
    };
    let properties = BridgeStyleProperties {
        para_props: Some(para_props),
        ..Default::default()
    };
    edit(&mut e, "Standard", properties);
    let (now, saved) = (shape(&e), save(&mut e));
    assert_ne!(now, was);
    assert_eq!(shape(&open(&saved)), now);
    /* Only the definition is written: no part that uses it. */
    let (before, after) = (parts(source), parts(&saved));
    for name in [
        "word/document.xml",
        "word/footnotes.xml",
        "word/header1.xml",
    ] {
        assert_eq!(before[name], after[name], "{name}");
    }
    apply(&mut e, Command::Undo);
    assert_eq!(shape(&e), was);
}
