//! What an exported frame says that stands for an object without a picture of
//! its own (issues #950 / #225).

use super::*;
use engine::drawing::{Drawing, UnsupportedDrawing};
use engine::{Block, InlineObject, Paragraph};

/// A picture that is only linked to `a <b>.png`, described as `text`.
fn exported(text: &str, decorative: bool) -> String {
    let mut frame = InlineObject {
        at: 0,
        kind: InlineKind::Image {
            rel_id: String::new(),
            width_emu: 95_250,
            height_emu: 190_500,
            media_key: None,
            framing: Default::default(),
        },
        anchor: None,
        source_xml: None,
        drawing: Some(std::sync::Arc::new(Drawing {
            file: Some("a <b>.png".into()),
            ..Drawing::unsupported(UnsupportedDrawing::LinkedPicture, 95_250, 190_500)
        })),
        look: None,
    };
    if !text.is_empty() || decorative {
        frame.set_alt_text(text, decorative);
    }
    let mut doc = DocumentTree::default();
    doc.blocks.push_back(Block::Paragraph(Paragraph {
        text: "\u{FFFC}".into(),
        inline_objects: vec![frame],
        ..Default::default()
    }));
    to_html_fragment(&doc)
}

#[test]
fn a_frame_is_called_what_somebody_called_it() {
    let html = exported("", false);
    let words = "Linked picture: a &lt;b&gt;.png";
    assert!(
        html.contains(&format!("<span role=\"img\" aria-label=\"{words}\"")),
        "{html}"
    );
    assert!(
        html.contains("width:10px;height:20px;") && html.contains(&format!(">{words}</span>")),
        "{html}"
    );
    let html = exported("The logo", false);
    assert!(
        html.contains("role=\"img\" aria-label=\"The logo\""),
        "{html}"
    );
    let html = exported("A border", true);
    assert!(html.contains("<span aria-hidden=\"true\" style="), "{html}");
    assert!(!html.contains("aria-label"), "{html}");
}
