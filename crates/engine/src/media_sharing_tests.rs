//! Issue #1059 - the bytes of a picture are held once, however many states of
//! the document (undo steps, story trees) name them.

use super::*;
use crate::{BlockPath, StoryRef, StoryRoot};

fn blob(bytes: usize) -> ImageBlob {
    ImageBlob {
        content_type: "image/png".into(),
        data: vec![7; bytes].into(),
    }
}

fn at(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

fn first_byte(doc: &DocumentTree) -> *const u8 {
    doc.media.values().next().expect("a picture").data.as_ptr()
}

#[test]
fn an_edit_shares_the_bytes_of_every_picture() {
    let doc = DocumentTree::from_text("one two three").insert_inline_image_at(
        at(3),
        blob(1024),
        914_400,
        914_400,
    );
    let mut undo = UndoStack::new(doc.clone(), 100);
    for i in 0..100 {
        let next = undo.current().insert_text(at(0), &i.to_string());
        undo.push(next);
    }
    assert_eq!(first_byte(&doc), first_byte(undo.current()));
}

#[test]
fn a_story_shares_them_too_and_keeps_what_an_edit_of_it_adds() {
    let mut doc =
        DocumentTree::from_text("body").insert_inline_image_at(at(4), blob(1024), 914_400, 914_400);
    doc.headers
        .insert("rId1".into(), vec![Block::Paragraph(Paragraph::default())]);
    let header = StoryRef::of(StoryRoot::Header("rId1".into()));
    let tree = doc.story_tree(&header).expect("the header");
    assert_eq!(first_byte(&doc), first_byte(&tree));

    let edited = tree.insert_inline_image_at(at(0), blob(8), 9_525, 9_525);
    let back = doc
        .with_story_edit(&header, &edited)
        .expect("the header is still there");
    let mut keys: Vec<&String> = back.media.keys().collect();
    keys.sort();
    assert_eq!(keys, ["nge_img_1", "nge_img_2"], "a key of its own");
    assert_eq!(doc.media.len(), 1, "the state before it is as it was");
}
