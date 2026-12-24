//! Issue #1189 — a word with a small text over it on the page that is written.

use crate::to_html;
use engine::phonetic_guide::{CLOSE, PhoneticGuide};
use engine::{Block, DocumentTree, MarkerRole, Paragraph, SourceMarker, SourceMarkup};

#[test]
fn a_guided_word_is_a_ruby_element() {
    let marker = |at, xml: Vec<u8>, role| SourceMarker {
        at,
        xml,
        role,
        ..SourceMarker::default()
    };
    let open = PhoneticGuide::over("ki<tāb", 24.0).open_xml();
    let close_xml = CLOSE.to_vec();
    let p = Paragraph {
        text: "a كتاب b".into(),
        source_markup: Some(Box::new(SourceMarkup {
            markers: vec![
                marker(2, open, MarkerRole::Open { id: 1, close_xml }),
                marker(10, CLOSE.to_vec(), MarkerRole::Close { id: 1 }),
            ],
            text_len: 12,
            ..SourceMarkup::default()
        })),
        ..Paragraph::default()
    };
    let html = to_html(&DocumentTree::from_blocks([Block::Paragraph(p)]));
    let word = "<ruby style=\"ruby-align:center\">كتاب\
                <rt lang=\"en-US\" style=\"font-size:12pt\">ki&lt;tāb</rt></ruby>";
    assert!(html.contains(word), "{html}");
}
