//! What the pictures and shapes of a file may cost (issue #1162): a small file
//! can name one shape, one outline or one picture again and again.

use engine::Block;

use crate::error::DocError;
use crate::test_builder::art::{ShapeSpec, inline_picture, picture, short_points};
use crate::test_builder::{DocSpec, Para, build, run, sprm};
use crate::{DocImport, read_doc};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nand the rest of the picture";

/// A document of `count` characters, each the anchor of `shape`.
fn anchored(shape: &ShapeSpec, count: usize) -> DocSpec {
    let anchors = run(&"\u{8}".repeat(count), sprm::special(true));
    let mut spec = DocSpec::new(vec![Para::new(vec![anchors], Vec::new())]);
    spec.drawings.store = vec![picture(0xF01E, PNG)];
    let at = |cp| ShapeSpec {
        cp: cp as u32,
        ..shape.clone()
    };
    spec.drawings.shapes = vec![at(0)];
    spec.drawings.more_anchors = (1..count).map(at).collect();
    spec
}

fn objects(import: &DocImport) -> usize {
    let paragraphs = import
        .document
        .blocks
        .iter()
        .filter_map(Block::as_paragraph);
    paragraphs.map(|p| p.inline_objects.len()).sum()
}

#[track_caller]
fn is_too_large(spec: &DocSpec) {
    let bytes = build(spec);
    assert!(bytes.len() < 3 << 20, "{} bytes", bytes.len());
    match read_doc(&bytes) {
        Err(DocError::TooLarge { what, .. }) => assert!(what.contains("drawings"), "{what}"),
        other => panic!("{:?}", other.map(|i| objects(&i))),
    }
}

/// Twenty thousand anchors of one shape that text flows around: each takes the
/// outline over.
#[test]
fn an_outline_that_every_anchor_names_is_paid_for_each_time() {
    let around: Vec<(i16, i16)> = (0..16_000).map(|i| (i, i / 2)).collect();
    let shape = ShapeSpec {
        id: 5,
        props: vec![(0x4104, 1)],
        data: vec![(0x0383, short_points(&around))],
        rect: [0, 0, 500, 500],
        place: 4 << 5,
        ..ShapeSpec::default()
    };
    is_too_large(&anchored(&shape, 20_000));
    let import = read_doc(&build(&anchored(&shape, 200))).expect("a few of them open");
    assert_eq!((objects(&import), import.not_imported.len()), (200, 0));
}

#[test]
fn a_name_that_every_anchor_names_is_paid_for_each_time() {
    let shape = ShapeSpec {
        id: 5,
        props: vec![(0x4104, 1)],
        texts: vec![(0x0380, "\"".repeat(30_000)), (0x0381, "&".repeat(30_000))],
        rect: [0, 0, 500, 500],
        ..ShapeSpec::default()
    };
    is_too_large(&anchored(&shape, 20_000));
}

/// A picture in the line that many runs show is read once, however much its
/// shape says.
#[test]
fn a_picture_in_the_line_is_read_once() {
    let shape = ShapeSpec {
        props: (0..10_000).map(|i| (i, 1)).collect(),
        ..ShapeSpec::default()
    };
    let png = picture(0xF01E, PNG);
    let mut data = inline_picture((100, 100), (1000, 1000), &shape, &png);
    let second = data.len() as u32;
    data.extend(inline_picture((200, 200), (1000, 1000), &shape, &png));
    let shown = |i: u32| {
        let picture = run("\u{1}", sprm::picture(if i % 2 == 0 { 0 } else { second }));
        [picture, run("a", Vec::new())]
    };
    let text = (0..3_000).flat_map(shown).collect();
    let mut spec = DocSpec::new(vec![Para::new(text, Vec::new())]);
    spec.data = data;
    let import = read_doc(&build(&spec)).expect("imports");
    assert_eq!((objects(&import), import.not_imported.len()), (3_000, 0));
    assert_eq!(import.document.media.len(), 2);
}
