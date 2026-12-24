//! Issue #1089 — a copied picture keeps its place, its border and its effects.

use super::*;
use crate::test_fixtures::{bordered_picture_docx, framed_pictures_docx, shapes_docx};
use crate::{build_minimal_docx, read_docx, save_docx};
use engine::html_object::ObjectReader;
use engine::{Block, DocumentTree, FloatAlign, FloatOffset, ImageBlob, Paragraph, WrapKind};

const KEY: &str = "nge_img_4";

fn read(docx: &[u8]) -> DocumentTree {
    read_docx(docx).expect("a document").document
}

fn pictures(doc: &DocumentTree) -> Vec<InlineObject> {
    let blocks = doc.blocks.iter().filter_map(|b| b.as_paragraph());
    blocks.flat_map(|p| p.inline_objects.clone()).collect()
}

fn blob(doc: &DocumentTree, object: &InlineObject) -> ImageBlob {
    let InlineKind::Image {
        rel_id, media_key, ..
    } = &object.kind
    else {
        panic!("{object:?}");
    };
    doc.media[media_key.as_deref().unwrap_or(rel_id)].clone()
}

/// A new document that has the picture `blob` as [`KEY`].
fn target(blob: &ImageBlob) -> DocumentTree {
    let mut doc = DocumentTree::from_blocks([Block::Paragraph(Paragraph {
        text: "There".into(),
        ..Paragraph::default()
    })]);
    doc.media.insert(KEY.into(), blob.clone());
    doc
}

fn with(doc: &DocumentTree, object: InlineObject) -> DocumentTree {
    let mut doc = doc.clone();
    doc.blocks.push_front(Block::Paragraph(Paragraph {
        text: "\u{FFFC}".into(),
        inline_objects: vec![object],
        dirty: true,
        ..Paragraph::default()
    }));
    doc
}

fn saved(doc: &DocumentTree) -> Vec<u8> {
    let bytes = match &doc.source_package {
        Some(_) => save_docx(doc).expect("saves"),
        None => build_minimal_docx(doc).expect("saves"),
    };
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    bytes
}

fn markup(object: &InlineObject) -> String {
    String::from_utf8(object.source_xml.clone().expect("its markup")).expect("text")
}

#[test]
fn it_is_the_same_picture_in_another_document() {
    let source = read(&bordered_picture_docx());
    let was = &pictures(&source)[0];
    let blob = blob(&source, was);
    let copier = ObjectCopier::new(&source, &StoryPart::Body);
    let payload = copier.object(was).expect("its markup");
    /* The `<img>` has the bytes. */
    let part = &blob.data[blob.data.len() / 2..][..64];
    assert!(!payload.windows(64).any(|w| w == part));

    let there = target(&blob);
    let paste = ObjectPaster::new(&there);
    let now = paste.picture(&payload, KEY, &blob).expect("read");
    assert_eq!(now.anchor, was.anchor);
    let anchor = now.anchor.as_deref().expect("beside the text");
    assert_eq!(anchor.wrap, WrapKind::Square);
    let right = FloatOffset::Align(FloatAlign::Right);
    assert_eq!(anchor.position_h.offset, right);
    assert_eq!(now.alt_text().unwrap_or_default().text, "A flag");
    let InlineKind::Image { rel_id, .. } = &now.kind else {
        panic!("{now:?}");
    };
    assert_eq!(rel_id, &format!("/{KEY}"));

    /* In the file, once and twice over. */
    let mut doc = with(&there, now);
    for _ in 0..2 {
        doc = read(&saved(&doc));
        let again = &pictures(&doc)[0];
        assert_eq!(again.anchor, was.anchor);
        assert_eq!(self::blob(&doc, again).data, blob.data);
        let xml = markup(again);
        for kept in ["C00000", "prstDash", "outerShdw", "A flag"] {
            assert!(xml.contains(kept), "{kept}: {xml}");
        }
        assert!(!xml.contains("nge"), "{xml}");
    }
}

#[test]
fn a_frame_and_a_turn_come_along() {
    let source = read(&framed_pictures_docx());
    for was in &pictures(&source) {
        let blob = blob(&source, was);
        let copier = ObjectCopier::new(&source, &StoryPart::Body);
        let payload = copier.object(was).expect("its markup");
        let there = target(&blob);
        let now = ObjectPaster::new(&there).picture(&payload, KEY, &blob);
        let now = now.expect("read");
        let shown = |object: &InlineObject| match &object.kind {
            InlineKind::Image {
                width_emu,
                height_emu,
                framing,
                ..
            } => format!("{width_emu} {height_emu} {framing:?} {:?}", object.anchor),
            kind => panic!("{kind:?}"),
        };
        assert_eq!(shown(&now), shown(was));
    }
}

#[test]
fn it_stands_in_the_line_where_nothing_floats() {
    let source = read(&bordered_picture_docx());
    let was = &pictures(&source)[0];
    let blob = blob(&source, was);
    let copier = ObjectCopier::new(&source, &StoryPart::Body);
    let payload = copier.object(was).expect("its markup");
    let there = target(&blob);
    let paste = ObjectPaster::new(&there).in_line(true);
    let now = paste.picture(&payload, KEY, &blob).expect("read");
    assert_eq!(now.anchor, None);
    let again = &pictures(&read(&saved(&with(&there, now))))[0];
    assert_eq!(again.anchor, None);
    assert!(markup(again).contains("outerShdw"));
}

/// The markup is the page's word: it dresses the picture it was written for.
#[test]
fn another_picture_and_other_markup_change_nothing() {
    let source = read(&bordered_picture_docx());
    let was = &pictures(&source)[0];
    let blob = blob(&source, was);
    let copier = ObjectCopier::new(&source, &StoryPart::Body);
    let payload = copier.object(was).expect("its markup");
    let there = target(&blob);
    let paste = ObjectPaster::new(&there);
    let other = ImageBlob {
        content_type: blob.content_type.clone(),
        data: [blob.data.to_vec(), vec![0]].concat().into(),
    };
    assert_eq!(paste.picture(&payload, KEY, &other), None);
    assert_eq!(paste.picture(b"no package", KEY, &blob), None);
    /* A shape is no picture. */
    let shapes = read(&shapes_docx());
    let copier = ObjectCopier::new(&shapes, &StoryPart::Body);
    let shape = pictures(&shapes);
    let whole = |o: &&InlineObject| engine::html_object::travels_whole(&o.kind);
    let shape = shape.iter().find(whole).expect("a shape");
    let payload = copier.object(shape).expect("it travels");
    assert_eq!(paste.picture(&payload, KEY, &blob), None);
}
