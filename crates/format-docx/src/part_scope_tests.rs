//! What a story shows is a part of the package, and each story part has names
//! of its own for the parts (issue #222): a picture or an object that moved to
//! another part, or came with a paste, is the same one after a save.

use crate::media_plan::{CHART_CONTENT_TYPE, CHART_REL_TYPE};
use crate::opc::relationships::parse_relationships;
use crate::test_fixtures::{docx_with_body, part_scoped_media_docx};
use crate::{DocxArchive, build_minimal_docx, read_docx, write_docx};
use engine::{Block, DocumentTree, ImageBlob, InlineKind, InlineObject};

const BODY: &[u8] = b"\xff\xd8\xff body";
const HEADER: &[u8] = b"\xff\xd8\xff header";
const PASTED: &[u8] = b"\x89PNG\r\n\x1a\n pasted";

fn objects(blocks: &[Block]) -> Vec<InlineObject> {
    let mut out = Vec::new();
    for b in blocks {
        if let Block::Paragraph(p) = b {
            out.extend(p.inline_objects.iter().cloned());
        }
    }
    out
}

fn body(doc: &DocumentTree) -> Vec<InlineObject> {
    objects(&doc.blocks.iter().cloned().collect::<Vec<_>>())
}

fn only_part(parts: &std::collections::HashMap<String, Vec<Block>>) -> Vec<InlineObject> {
    assert_eq!(parts.len(), 1);
    objects(parts.values().next().unwrap())
}

/// The bytes the picture `object` of `doc` shows.
fn bytes_of(doc: &DocumentTree, object: &InlineObject) -> Vec<u8> {
    let InlineKind::Image {
        rel_id, media_key, ..
    } = &object.kind
    else {
        panic!("no picture: {object:?}");
    };
    doc.media[media_key.as_ref().unwrap_or(rel_id)]
        .data
        .to_vec()
}

/// Put `object` at the end of the first paragraph of `blocks`.
fn append(p: &mut engine::Paragraph, mut object: InlineObject) {
    object.at = p.text.len() as u32;
    p.text.push('\u{FFFC}');
    p.inline_objects.push(object);
    p.dirty = true;
    p.source_xml = None;
}

fn append_to_body(doc: &mut DocumentTree, object: InlineObject) {
    let Block::Paragraph(mut p) = doc.blocks[0].clone() else {
        panic!("no paragraph");
    };
    append(&mut p, object);
    doc.blocks.set(0, Block::Paragraph(p));
}

fn save_and_reopen(archive: &DocxArchive) -> DocxArchive {
    read_docx(&write_docx(archive, &archive.document).unwrap()).unwrap()
}

/// The entries of the package, the rels of the main part, the text of it.
fn main_rels(archive: &DocxArchive) -> Vec<(String, String, String)> {
    let (_, rels) = archive
        .other_entries
        .iter()
        .find(|(n, _)| n == "word/_rels/document.xml.rels")
        .unwrap();
    let rows = parse_relationships(rels).unwrap().items;
    rows.into_iter()
        .map(|r| (r.id, r.rel_type, r.target))
        .collect()
}

#[test]
fn a_header_picture_pasted_into_the_body_shows_itself_there() {
    let mut archive = read_docx(&part_scoped_media_docx(BODY, HEADER)).unwrap();
    let of_header = only_part(&archive.document.headers).remove(0);
    let InlineKind::Image { rel_id, .. } = &of_header.kind else {
        panic!();
    };
    assert_eq!(rel_id, "rId5", "in the body `rId5` is another picture");
    append_to_body(&mut archive.document, of_header);

    let again = save_and_reopen(&archive);
    let shown: Vec<_> = body(&again.document)
        .iter()
        .map(|o| bytes_of(&again.document, o))
        .collect();
    assert_eq!(shown, [BODY, HEADER]);
    let header = only_part(&again.document.headers);
    assert_eq!(bytes_of(&again.document, &header[0]), HEADER);
    /* One part per picture, as before. */
    let parts = |a: &DocxArchive| {
        let names = a.other_entries.iter().map(|(n, _)| n);
        names.filter(|n| n.starts_with("word/media/")).count()
    };
    assert_eq!(parts(&again), 2);

    let minimal = read_docx(&build_minimal_docx(&archive.document).unwrap()).unwrap();
    let shown: Vec<_> = body(&minimal.document)
        .iter()
        .map(|o| bytes_of(&minimal.document, o))
        .collect();
    assert_eq!(shown, [BODY, HEADER], "without the package");
}

#[test]
fn a_body_picture_pasted_into_the_header_gets_a_row_there() {
    let mut archive = read_docx(&part_scoped_media_docx(BODY, HEADER)).unwrap();
    let of_body = body(&archive.document).remove(0);
    let rid = archive.document.headers.keys().next().unwrap().clone();
    let blocks = archive.document.headers.get_mut(&rid).unwrap();
    let Block::Paragraph(p) = &mut blocks[0] else {
        panic!();
    };
    append(p, of_body);
    archive.document.hf_dirty.headers.insert(rid);

    let again = save_and_reopen(&archive);
    let header = only_part(&again.document.headers);
    let shown: Vec<_> = header
        .iter()
        .map(|o| bytes_of(&again.document, o))
        .collect();
    assert_eq!(shown, [HEADER, BODY]);
    assert_eq!(
        bytes_of(&again.document, &body(&again.document)[0]),
        BODY,
        "the body's own stays"
    );
}

/// `build_minimal_docx` writes a picture's key as its relationship id, and
/// the next picture put into the reopened document gets the same key.
#[test]
fn a_new_picture_is_not_the_one_whose_old_id_it_has() {
    let mut doc = DocumentTree::from_text("ab");
    /* A picture nothing shows any more: it is not written, and the first new
    one has its number. */
    let unused = ImageBlob {
        content_type: "image/png".into(),
        data: HEADER.to_vec().into(),
    };
    doc.media.insert("word/media/image1.png".into(), unused);
    let at = engine::LogicalPos {
        path: engine::BlockPath::top(0),
        offset: 1,
    };
    let picture = |doc: &DocumentTree, bytes: &[u8]| {
        let blob = ImageBlob {
            content_type: "image/png".into(),
            data: bytes.to_vec().into(),
        };
        let at = at.clone();
        doc.insert_inline_image_at(at, blob, 914_400, 914_400)
    };
    let first = picture(&doc, BODY);
    let reopened = read_docx(&build_minimal_docx(&first).unwrap()).unwrap();
    let mut archive = reopened.clone();
    archive.document = picture(&reopened.document, PASTED);
    let key = |doc: &DocumentTree| match &body(doc)[0].kind {
        InlineKind::Image { rel_id, .. } => rel_id.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(key(&first), key(&archive.document), "the same key again");

    let again = save_and_reopen(&archive);
    let shown: Vec<_> = body(&again.document)
        .iter()
        .map(|o| bytes_of(&again.document, o))
        .collect();
    assert_eq!(shown, [PASTED, BODY]);
}

/// Issue #1179 - a photo is a packed file: a save does not pack it again.
#[test]
fn a_photo_is_stored_as_it_is() {
    let photo = ImageBlob {
        content_type: "image/jpeg".into(),
        data: vec![7; 5_000].into(),
    };
    let at = engine::LogicalPos {
        path: engine::BlockPath::top(0),
        offset: 1,
    };
    let doc = DocumentTree::from_text("ab").insert_inline_image_at(at, photo, 914_400, 914_400);
    let new = build_minimal_docx(&doc).unwrap();
    let archive = read_docx(&new).unwrap();
    for file in [&new, &write_docx(&archive, &archive.document).unwrap()] {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap();
        for i in 0..zip.len() {
            let entry = zip.by_index(i).unwrap();
            let stored = entry.compression() == zip::CompressionMethod::Stored;
            assert_eq!(stored, entry.name().contains("/media/"), "{}", entry.name());
        }
    }
}

/// An object says the NAME of a part where it has an id otherwise.
fn object_naming(xml: &str) -> InlineObject {
    InlineObject {
        at: 0,
        kind: InlineKind::Image {
            rel_id: String::new(),
            width_emu: 914_400,
            height_emu: 914_400,
            media_key: None,
            framing: Default::default(),
        },
        anchor: None,
        source_xml: Some(xml.as_bytes().to_vec()),
        drawing: None,
        look: None,
    }
}

const CHART: &str = r#"<w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="/word/charts/nge_chart_1.xml"/></a:graphicData></a:graphic></wp:inline></w:drawing>"#;

#[test]
fn what_an_object_names_by_part_gets_a_row_or_a_part() {
    let source = part_scoped_media_docx(BODY, HEADER);
    let mut archive = read_docx(&source).unwrap();
    let group = r#"<w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml"><v:imagedata r:id="/word/media/image2.jpeg"/></v:shape><v:rect xmlns:v="urn:schemas-microsoft-com:vml"><v:fill r:id="/word/media/nge_img_7.png"/></v:rect></w:pict>"#;
    append_to_body(&mut archive.document, object_naming(group));
    append_to_body(&mut archive.document, object_naming(CHART));
    let media = &mut archive.document.media;
    media.insert(
        "word/media/nge_img_7.png".into(),
        ImageBlob {
            content_type: "image/png".into(),
            data: PASTED.to_vec().into(),
        },
    );
    media.insert(
        "word/charts/nge_chart_1.xml".into(),
        ImageBlob {
            content_type: CHART_CONTENT_TYPE.into(),
            data: b"<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"/>"
                .to_vec()
                .into(),
        },
    );
    for bytes in [
        write_docx(&archive, &archive.document).unwrap(),
        build_minimal_docx(&archive.document).unwrap(),
    ] {
        let again = read_docx(&bytes).unwrap();
        let rows = main_rels(&again);
        let found = body(&again.document);
        assert_eq!(found.len(), 3);
        let group = String::from_utf8(found[1].source_xml.clone().unwrap()).unwrap();
        let ids: Vec<&str> = group
            .split("r:id=\"")
            .skip(1)
            .map(|rest| rest.split('"').next().unwrap())
            .collect();
        let bytes_behind = |id: &str| {
            let (_, _, target) = rows.iter().find(|(i, ..)| i == id).unwrap();
            let name = format!("word/{target}");
            let mut entries = again.other_entries.iter();
            entries.find(|(n, _)| *n == name).unwrap().1.clone()
        };
        assert_eq!(bytes_behind(ids[0]), HEADER);
        assert_eq!(bytes_behind(ids[1]), PASTED);
        let (_, _, target) = rows.iter().find(|(_, t, _)| t == CHART_REL_TYPE).unwrap();
        assert_eq!(target, "charts/chart1.xml");
        assert_eq!(found[2].kind.chart_part(), Some("word/charts/chart1.xml"));
        let types = &again
            .other_entries
            .iter()
            .find(|(n, _)| n == "[Content_Types].xml")
            .unwrap()
            .1;
        let types = String::from_utf8_lossy(types);
        assert!(types.contains("PartName=\"/word/charts/chart1.xml\""));
        assert!(types.contains("Extension=\"png\""), "{types}");
    }
}

/// What is not a part of the document or its package leads nowhere, and the
/// file still opens.
#[test]
fn a_name_nothing_answers_to_makes_no_row() {
    let mut archive = read_docx(&docx_with_body("<w:p/>")).unwrap();
    append_to_body(&mut archive.document, object_naming(CHART));
    let again = save_and_reopen(&archive);
    assert!(
        main_rels(&again)
            .iter()
            .all(|(_, t, _)| t != CHART_REL_TYPE)
    );
    assert_eq!(body(&again.document).len(), 1);
}
