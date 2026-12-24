//! Issue #223 — which parts of a package are pictures: what an image
//! relationship leads to, wherever it lies and however its name is spelled.

use crate::media_plan::IMAGE_REL_TYPE;
use crate::test_fixtures::{inline_picture_run, zip_entries};
use crate::{DocxArchive, read_docx, write_docx};
use engine::{Block, BlockPath, InlineKind, InlineObject, LogicalPos};

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAIN: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
type Row<'a> = (&'a str, String, &'a str);

fn row<'a>(id: &'a str, kind: &str, target: &'a str) -> Row<'a> {
    (id, format!("{REL}/{kind}"), target)
}

/// A paragraph with a picture for each row, a header with a line of text, and
/// `parts`.
fn package(rows: &[Row], parts: &[(&str, &[u8])]) -> Vec<u8> {
    let ns = format!(
        "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:r=\"{REL}\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\""
    );
    let pictures: String = rows
        .iter()
        .map(|(id, ..)| {
            let run = inline_picture_run(id);
            format!("<w:p><w:r><w:t>{id}</w:t></w:r>{run}</w:p>")
        })
        .collect();
    let document = format!(
        "<w:document {ns}><w:body>{pictures}<w:sectPr>\
         <w:headerReference w:type=\"default\" r:id=\"rId90\"/><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         </w:sectPr></w:body></w:document>"
    );
    let header = format!("<w:hdr {ns}><w:p><w:r><w:t>Head</w:t></w:r></w:p></w:hdr>");
    let rels = |rows: &[Row]| {
        let rows: String = rows
            .iter()
            .map(|(id, kind, target)| {
                format!("<Relationship Id=\"{id}\" Type=\"{kind}\" Target=\"{target}\"/>")
            })
            .collect();
        format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
             {rows}</Relationships>"
        )
    };
    let types = format!(
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"png\" ContentType=\"image/png\"/>\
         <Default Extension=\"bin\" ContentType=\"application/octet-stream\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"{MAIN}.document.main+xml\"/>\
         <Override PartName=\"/word/header1.xml\" ContentType=\"{MAIN}.header+xml\"/></Types>"
    );
    let main = rels(&[row("rId1", "officeDocument", "word/document.xml")]);
    let rows = rels(&[rows, &[row("rId90", "header", "header1.xml")]].concat());
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", main.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", rows.as_bytes()),
        ("word/header1.xml", header.as_bytes()),
    ];
    entries.extend(parts);
    zip_entries(entries)
}

/// The main part of a package.
fn main_part(docx: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).unwrap();
    std::io::read_to_string(zip.by_name("word/document.xml").unwrap()).unwrap()
}

/// The one object of the paragraph `block`.
fn object(block: &Block) -> InlineObject {
    let Block::Paragraph(p) = block else {
        panic!("no paragraph");
    };
    assert_eq!(p.inline_objects.len(), 1, "{}", p.text);
    p.inline_objects[0].clone()
}

/// The part a picture shows.
fn part_of(object: &InlineObject) -> Option<String> {
    let InlineKind::Image { media_key, .. } = &object.kind else {
        panic!("no picture: {object:?}");
    };
    media_key.clone()
}

/// The part each paragraph of the body shows.
fn shown(archive: &DocxArchive) -> Vec<Option<String>> {
    let blocks = archive.document.blocks.iter();
    blocks.map(|b| part_of(&object(b))).collect()
}

#[test]
fn a_picture_is_what_an_image_relationship_leads_to() {
    let strict = "http://purl.oclc.org/ooxml/officeDocument/relationships/image";
    let film = "http://schemas.microsoft.com/office/2007/relationships/media";
    let source = package(
        &[
            row("rId5", "image", "media/image%201.png"),
            /* Its entry is escaped, as .NET's packages write it. */
            row("rId6", "image", "media/صورة 2.png"),
            row("rId7", "image", "../pictures/photo.png"),
            ("rId8", strict.to_string(), "/word/media/plain.png"),
            row("rId9", "oleObject", "media/oleObject1.bin"),
            ("rId10", film.to_string(), "media/media1.mp4"),
            row("rId11", "image", "media/missing.png"),
        ],
        &[
            ("word/media/image 1.png", b"one"),
            ("word/media/%D8%B5%D9%88%D8%B1%D8%A9%202.png", b"two"),
            ("pictures/photo.png", b"three"),
            ("word/media/plain.png", b"four"),
            ("word/media/oleObject1.bin", b"object"),
            ("word/media/media1.mp4", b"film"),
        ],
    );
    let archive = read_docx(&source).unwrap();
    let pictures = [
        "word/media/image 1.png",
        "word/media/%D8%B5%D9%88%D8%B1%D8%A9%202.png",
        "pictures/photo.png",
        "word/media/plain.png",
    ];
    let mut want: Vec<Option<String>> = pictures.iter().map(|p| Some(p.to_string())).collect();
    want.extend([None, None, None]);
    assert_eq!(shown(&archive), want);
    let media = &archive.document.media;
    assert_eq!(media.len(), pictures.len());
    for (name, bytes) in pictures
        .iter()
        .zip([&b"one"[..], b"two", b"three", b"four"])
    {
        assert_eq!(media[*name].data.to_vec(), bytes, "{name}");
        assert_eq!(media[*name].content_type, "image/png");
    }

    /* Whatever they are, all parts are in the saved file as they came. */
    let start = LogicalPos {
        path: BlockPath::top(0),
        offset: 0,
    };
    let edited = archive.document.insert_text(start, "New ");
    for (doc, added) in [(&archive.document, ""), (&edited, "New ")] {
        let bytes = write_docx(&archive, doc).unwrap();
        let saved = read_docx(&bytes).unwrap();
        assert_eq!(saved.other_entries, archive.other_entries);
        assert_eq!(shown(&saved), want);
        assert_eq!(main_part(&bytes).replace(added, ""), main_part(&source));
    }
}

#[test]
fn a_picture_with_a_blank_in_its_name_moves_to_the_header() {
    let source = package(
        &[
            /* The part has another relationship too, and it comes first. */
            row("rId4", "oleObject", "media/image%201.png"),
            row("rId5", "image", "media/image%201.png"),
        ],
        &[("word/media/image 1.png", b"one")],
    );
    let archive = read_docx(&source).unwrap();
    assert_eq!(
        shown(&archive),
        [None, Some("word/media/image 1.png".into())]
    );

    let mut doc = archive.document.clone();
    let mut picture = object(&doc.blocks[1]);
    let mut headers = std::mem::take(&mut doc.headers);
    let Some(Block::Paragraph(p)) = headers.get_mut("rId90").map(|blocks| &mut blocks[0]) else {
        panic!("no header");
    };
    picture.at = p.text.len() as u32;
    p.text.push('\u{FFFC}');
    p.inline_objects.push(picture);
    p.dirty = true;
    p.source_xml = None;
    doc.headers = headers;
    doc.hf_dirty.headers.insert("rId90".into());

    let saved = read_docx(&write_docx(&archive, &doc).unwrap()).unwrap();
    let moved = object(&saved.document.headers["rId90"][0]);
    assert_eq!(part_of(&moved).as_deref(), Some("word/media/image 1.png"));
    let rels = saved
        .part_by_name("word/_rels/header1.xml.rels")
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .expect("the header has rows of its own");
    assert!(rels.contains("Target=\"media/image%201.png\""), "{rels}");
    assert!(rels.contains(IMAGE_REL_TYPE), "{rels}");
}
