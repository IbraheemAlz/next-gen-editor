//! What a file may claim: an import costs what the file is worth (issue #655),
//! and a measure past Word's limits is held to them.

use crate::DocError;
use crate::read_doc;
use crate::test_builder::{DocSpec, Encoding, Para, PieceSpec, build, prm1, sprm};

/// `chars` characters in pieces of `each`, every one of them with the same
/// 16 KB of formatting.
fn formatted_again_and_again(chars: u32, each: u32) -> Vec<u8> {
    let mut spec = DocSpec::new(vec![Para::plain(&"x".repeat(chars as usize - 1))]);
    spec.prcs = vec![sprm::italic(true).repeat(5_000)];
    let piece = PieceSpec {
        cps: each,
        encoding: Encoding::Compressed,
        prm: prm1(0),
    };
    spec.pieces = vec![piece; (chars / each) as usize];
    build(&spec)
}

#[test]
fn formatting_named_by_every_piece_is_read_a_bounded_number_of_times() {
    let whole = read_doc(&formatted_again_and_again(4_000, 4_000)).expect("one piece");
    let p = whole.document.blocks[0]
        .as_paragraph()
        .expect("a paragraph");
    assert_eq!((p.text.len(), p.spans.len()), (3_999, 1));
    assert_eq!(p.spans[0].style.italic, Some(true));
    let refused = read_doc(&formatted_again_and_again(4_000, 1)).expect_err("60 MB of formatting");
    assert!(matches!(refused, DocError::TooLarge { .. }), "{refused}");
}

#[test]
fn a_tab_grid_wider_than_a_page_is_held_to_words_limit() {
    let mut spec = DocSpec::new(vec![Para::plain("a\tb")]);
    spec.dop = vec![0xFF; 84];
    let import = read_doc(&build(&spec)).expect("opens");
    assert_eq!(import.document.settings.default_tab_stop, Some(31_680));
}
