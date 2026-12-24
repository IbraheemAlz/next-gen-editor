use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::package_with_body;
use crate::writer::{build_minimal_docx, save_docx};
use engine::{Block, BlockPath, DocumentTree, ImageBlob, LogicalPos};
use std::io::{Cursor, Read};

/// The numbers of the drawings in the body, and in all other parts.
fn numbers_of(package: &[u8]) -> (Vec<u32>, Vec<u32>) {
    let mut zip = zip::ZipArchive::new(Cursor::new(package)).expect("a package");
    let (mut body, mut others) = (Vec::new(), Vec::new());
    for i in 0..zip.len() {
        let mut part = Vec::new();
        let mut entry = zip.by_index(i).expect("an entry");
        entry.read_to_end(&mut part).expect("bytes");
        let main = entry.name() == "word/document.xml";
        let list = if main { &mut body } else { &mut others };
        list.extend(numbers(&part));
    }
    (body, others)
}

fn start_of(block: u32) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(block),
        offset: 0,
    }
}

fn with_picture(doc: &DocumentTree, block: u32) -> DocumentTree {
    let blob = ImageBlob {
        content_type: "image/png".into(),
        data: b"\x89PNG\r\n\x1a\n".to_vec().into(),
    };
    doc.insert_inline_image_at(start_of(block), blob, 914_400, 914_400)
}

/// Pictures, shapes and text boxes in every story: each has its own number,
/// whatever kind it is.
#[test]
fn every_drawing_made_here_has_a_number_of_its_own() {
    let mut doc = crate::writer::drawing::tests::drawings_everywhere();
    for _ in 0..3 {
        doc = with_picture(&doc, 0);
    }
    let (doc, ..) = doc.insert_text_box_at(start_of(0), 900_000, 900_000);
    let (body, others) = numbers_of(&build_minimal_docx(&doc).expect("save"));
    assert_eq!(body, [1, 2, 3, 4]);
    let mut others = others;
    others.sort_unstable();
    assert_eq!(others, (5..14).collect::<Vec<u32>>());
}

/// A file with two drawings of the same number, as Word writes many: they stay
/// as they are, and only what is new gets a number.
#[test]
fn a_drawing_of_the_file_keeps_its_number() {
    let drawn = |id: u32| {
        format!(
            "<w:p><w:r><w:drawing><wp:inline \
             xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\">\
             <wp:extent cx=\"9\" cy=\"9\"/><wp:docPr id=\"{id}\" name=\"D\"/></wp:inline>\
             </w:drawing></w:r></w:p>"
        )
    };
    let body = ["<w:p/>".to_owned(), drawn(1), drawn(1), drawn(7)].concat();
    let doc = read_docx(&package_with_body(&body, None)).expect("read");
    let doc = doc.document;
    let saved = |doc: &DocumentTree| numbers_of(&save_docx(doc).expect("save")).0;
    assert_eq!(saved(&doc), [1, 1, 7]);
    /* Put in above them. */
    let more = with_picture(&with_picture(&doc, 0), 0);
    assert_eq!(saved(&more), [8, 9, 1, 1, 7]);
    /* A copy says what it was copied from. */
    let mut copied = more.clone();
    for block in [1, 3] {
        let block: Block = copied.blocks[block].clone();
        copied.blocks.push_back(block);
    }
    assert_eq!(saved(&copied), [8, 9, 1, 1, 7, 10, 11]);
    /* What was saved is read and saved again as it is. */
    let bytes = save_docx(&copied).expect("save");
    let again = read_docx(&bytes).expect("read").document;
    assert_eq!(saved(&again), [8, 9, 1, 1, 7, 10, 11]);
}

#[test]
fn numbers_are_read_as_markup_and_given_from_the_highest() {
    let mark = token(None);
    let mut part = format!(
        "<a:docPr id='4'/><docPr name=\"a > b id='9'\" id=\"{mark}\"/><wp:docPrX id=\"4\"/>\
         <wp:docPr/> docPr id=\"4\" </wp:docPr><wp:docPr id=\"4\"/><wp:docPr id=\"-3\"/>"
    )
    .into_bytes();
    number(
        &mut [&mut part],
        [&b"<wp:docPr id=\"6\"/>"[..]].into_iter(),
        &[],
    );
    let said = String::from_utf8(part).expect("text");
    let expected = "<a:docPr id='4'/><docPr name=\"a > b id='9'\" id=\"7\"/><wp:docPrX id=\"4\"/>\
         <wp:docPr/> docPr id=\"4\" </wp:docPr><wp:docPr id=\"8\"/><wp:docPr id=\"-3\"/>";
    assert_eq!(said, expected);
    /* Behind the last number there is: the first one nobody has. */
    let last = LAST;
    let mut full =
        format!("<wp:docPr id=\"{mark}\"/><wp:docPr id=\"{last}\"/><wp:docPr id=\"1\"/>");
    full.push_str(&format!(
        "<wp:docPr id=\"{}\"/><wp:docPr id=\"{mark}\"/>",
        last - 1
    ));
    let mut full = full.into_bytes();
    number(&mut [&mut full], std::iter::empty(), &[]);
    assert_eq!(
        numbers(&full).collect::<Vec<_>>(),
        [2, last, 1, last - 1, 3]
    );
}
