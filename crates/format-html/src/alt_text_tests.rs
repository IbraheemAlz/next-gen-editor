//! Issue #896 - the alternative text of an exported picture.

use super::*;
use engine::{Block, InlineObject, Paragraph};

fn exported(text: &str, decorative: bool) -> String {
    let mut picture = InlineObject {
        at: 0,
        kind: InlineKind::Image {
            rel_id: "rId7".into(),
            width_emu: 95_250,
            height_emu: 95_250,
            media_key: None,
            framing: Default::default(),
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    };
    picture.set_alt_text(text, decorative);
    let mut doc = DocumentTree::default();
    doc.blocks.push_back(Block::Paragraph(Paragraph {
        text: "\u{FFFC}".into(),
        inline_objects: vec![picture],
        ..Default::default()
    }));
    to_html_fragment(&doc)
}

#[test]
fn a_picture_is_exported_with_its_description() {
    let html = exported("A \"red\" bicycle", false);
    assert!(
        html.contains("<img alt=\"A &quot;red&quot; bicycle\" width=\"10\""),
        "{html}"
    );
    /* A decorative one is passed over, whatever text it still holds. */
    let html = exported("A border", true);
    assert!(html.contains("<img alt=\"\" width=\"10\""), "{html}");
}
