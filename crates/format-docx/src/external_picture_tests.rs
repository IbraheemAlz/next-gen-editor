//! Issue #225 — a picture whose file is not in the document is a frame that
//! names the file, takes the picture's space and is saved as it came.

use crate::test_fixtures::{
    EXTERNAL_PICTURES, external_picture_run, external_pictures_docx, pictures_package,
};
use crate::{
    ObjectCopier, ObjectPaster, StoryPart, build_clipboard_fragment_docx, read_docx, write_docx,
};
use engine::drawing::ShapeFill;
use engine::html_object::{ObjectReader, ObjectWriter};
use engine::{Block, BlockPath, DocumentTree, InlineKind, InlineObject, LogicalPos};

fn read(docx: &[u8]) -> DocumentTree {
    read_docx(docx).expect("reads").document
}

/// The text of a part.
fn part(docx: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).unwrap();
    std::io::read_to_string(zip.by_name(name).unwrap()).unwrap()
}

/// Every object of a story, tables included.
fn objects(blocks: &[Block]) -> Vec<InlineObject> {
    let mut out = Vec::new();
    engine::for_each_paragraph_nested(blocks, &mut |_, p| {
        out.extend(p.inline_objects.iter().cloned());
    });
    out
}

fn body(doc: &DocumentTree) -> Vec<InlineObject> {
    objects(&doc.blocks.iter().cloned().collect::<Vec<_>>())
}

fn size(object: &InlineObject) -> [i64; 2] {
    match object.kind {
        InlineKind::Image {
            width_emu,
            height_emu,
            ..
        } => [width_emu, height_emu],
        _ => panic!("no picture: {object:?}"),
    }
}

fn says(objects: &[InlineObject]) -> Vec<Option<String>> {
    objects.iter().map(InlineObject::external_picture).collect()
}

const PHOTO: &str = "Linked picture: My photo.png";
const LOGO: &str = "Linked picture: logo.png";

#[test]
fn a_picture_that_is_only_linked_is_a_frame_that_names_its_file() {
    let doc = read(&external_pictures_docx());
    let all = body(&doc);
    let named = |s: &str| Some(s.to_string());
    let want = [
        named(PHOTO),
        named(LOGO),
        None,
        named(PHOTO),
        None,
        named(LOGO),
    ];
    assert_eq!(says(&all), want);
    for object in &all {
        assert_eq!(size(object), [1_828_800, 914_400]);
    }
    assert!(all[1].is_floating() && !all[0].is_floating());
    let (_, described) = all[1].image_label().expect("a picture");
    assert_eq!(described.as_deref(), Some("The logo"));
    /* Linked and in the file: the copy in the file is what is shown. */
    assert!(all[2].drawing.is_none());
    assert_eq!(all[2].kind.image_media_key(), Some("word/media/image1.png"));
    /* In a group the box of the missing one is drawn beside the other. */
    let group = all[4].drawing.as_deref().expect("a group");
    let [linked, held] = &group.shapes[..] else {
        panic!("two pictures: {group:?}");
    };
    assert!(matches!(linked.fill, ShapeFill::None) && linked.line.is_some());
    assert!(matches!(held.fill, ShapeFill::Picture { .. }) && held.line.is_none());
    /* The header's row of the same id is another one. */
    let header = doc.headers.values().next().expect("a header");
    assert_eq!(
        says(&objects(header)),
        [named("Linked picture: header.png")]
    );
    assert_eq!(
        doc.media.len(),
        1,
        "nothing stands for a file that is missing"
    );
}

#[test]
fn the_link_is_saved_as_it_came() {
    let source = external_pictures_docx();
    let archive = read_docx(&source).unwrap();
    let main = part(&source, "word/document.xml");
    let start = LogicalPos {
        path: BlockPath::top(0),
        offset: 0,
    };
    let typed = archive.document.insert_text(start, "New ");
    let photo = body(&archive.document)[0].at;
    let small = [914_400, 457_200];
    let resized = archive
        .document
        .try_resize_inline_image_at(&BlockPath::top(0), photo, small[0], small[1])
        .expect("another size");
    let count = |xml: &str, what: &str| xml.matches(what).count();
    for doc in [&archive.document, &typed, &resized] {
        let bytes = write_docx(&archive, doc).unwrap();
        for name in [
            "word/_rels/document.xml.rels",
            "word/_rels/header1.xml.rels",
        ] {
            assert_eq!(part(&bytes, name), part(&source, name));
        }
        let xml = part(&bytes, "word/document.xml");
        assert_eq!(
            count(&xml, "r:link=\"rId10\""),
            count(&main, "r:link=\"rId10\"")
        );
        let again = read(&bytes);
        assert_eq!(says(&body(&again)), says(&body(&archive.document)));
    }
    let xml = |doc| part(&write_docx(&archive, doc).unwrap(), "word/document.xml");
    assert_eq!(xml(&archive.document), main);
    assert_eq!(xml(&typed).replace("New ", ""), main);
    /* The size is the one thing a resize changes: the frame's, the picture's. */
    let changed = xml(&resized);
    let (cx, cy) = (
        "cx=\"914400\" cy=\"457200\"",
        "cx=\"1828800\" cy=\"914400\"",
    );
    assert_eq!(count(&changed, cx), 2, "{changed}");
    assert_eq!(changed.replacen(cx, cy, 2), main);
    assert_eq!(
        size(&body(&read(&write_docx(&archive, &resized).unwrap()))[0]),
        small
    );
}

/// An address in what is pasted would be one a page chose, for Word to fetch:
/// none is copied, and none is taken.
#[test]
fn no_address_crosses_the_clipboard() {
    let doc = read(&external_pictures_docx());
    let copier = ObjectCopier::new(&doc, &StoryPart::Body);
    let all = body(&doc);
    for object in all.iter().filter(|o| o.external_picture().is_some()) {
        assert!(copier.object(object).is_none(), "{object:?}");
    }
    /* A group goes along, with the box of the picture that stays. */
    let group = copier.object(&all[4]).expect("a group");
    assert!(!part(&group, "word/document.xml").contains("r:link"));
    assert!(!part(&group, "word/_rels/document.xml.rels").contains("External"));
    let other = DocumentTree::default();
    let pasted = ObjectPaster::new(&other).object(&group, &|_| false);
    let pasted = pasted.expect("a group").object;
    let shapes = &pasted.drawing.as_deref().expect("drawn").shapes;
    assert!(matches!(shapes[0].fill, ShapeFill::None) && shapes[0].line.is_some());
    assert!(matches!(shapes[1].fill, ShapeFill::Picture { .. }));
    /* A package that says it is a copy. */
    let run = external_picture_run("r:link=\"rId10\"", [914_400, 914_400], "", false);
    let image = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
    let rows = [("rId10", image, "file://server.example/x.png", true)];
    let forged = pictures_package(&format!("<w:p>{run}</w:p>"), "<w:p/>", &rows, &[]);
    let pasted = ObjectPaster::new(&other).object(&forged, &|_| false);
    let bytes = pasted.and_then(|p| p.object.source_xml).unwrap_or_default();
    let xml = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(!xml.contains("r:link") && !xml.contains("server"), "{xml}");
}

/// The flavour for programs that read `.docx`: whatever an object names has a
/// row there, or Word calls the file damaged.
#[test]
fn the_fragment_names_the_address_it_points_to() {
    let doc = read(&external_pictures_docx());
    let cut = doc.clipboard_fragment(doc.blocks.iter().take(2).cloned().collect(), Vec::new());
    let package = doc.source_package.as_deref();
    let bytes = build_clipboard_fragment_docx(&cut, package, &StoryPart::Body).unwrap();
    assert_eq!(says(&body(&read(&bytes))), says(&body(&doc)[..2]));
    let rels = part(&bytes, "word/_rels/document.xml.rels");
    for address in &EXTERNAL_PICTURES[..2] {
        let row = format!(
            "Target=\"{}\" TargetMode=\"External\"",
            address.replace('&', "&amp;")
        );
        assert_eq!(rels.matches(&row).count(), 1, "{row}: {rels}");
    }
}
