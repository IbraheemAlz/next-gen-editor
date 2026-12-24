//! Issue #1089 — a copied picture keeps its place, its border and its effects.
//! Issue #288 — a table pasted twice is no second one of the same name.

use super::clipboard_object_tests::{
    copied, ok, open, paste, recovered, saved, saying, select, select_all,
};
use super::*;
use engine::{InlineKind, InlineObject, WrapKind};
use format_docx::test_fixtures as fx;

fn pictures(e: &Engine) -> Vec<InlineObject> {
    let mut out = Vec::new();
    engine::fields::for_each_paragraph_deep(&e.undo.current().blocks, &mut |_, p| {
        out.extend(p.inline_objects.iter().cloned());
    });
    out
}

/// What is told of a picture: its place, its description, and which words of
/// its markup are left. Not its number: each has one of its own.
fn told(object: &InlineObject) -> String {
    let xml = String::from_utf8(object.source_xml.clone().unwrap_or_default()).expect("text");
    let words = ["C00000", "prstDash", "outerShdw"];
    let words: Vec<&str> = words.into_iter().filter(|w| xml.contains(w)).collect();
    let alt = object.alt_text().unwrap_or_default().text;
    let mut anchor = object.anchor.clone();
    if let Some(anchor) = &mut anchor {
        anchor.doc_pr_xml = None;
    }
    format!("{words:?} {alt:?} {anchor:?}")
}

/// The parts of the file `docx` that say what is in the document, by name:
/// all but its properties, which say when it was saved, and its styles, which
/// name the font of the session (a recovered one has none here).
fn content(docx: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut out = std::collections::BTreeMap::new();
    for i in 0..zip.len() {
        let mut part = zip.by_index(i).expect("a part");
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut part, &mut bytes).expect("its bytes");
        out.insert(part.name().to_string(), bytes);
    }
    out.retain(|name, _| !name.starts_with("docProps/") && name != "word/styles.xml");
    out
}

/// The files `a` and `b` say the same.
fn assert_same(a: &[u8], b: &[u8]) {
    let (a, b) = (content(a), content(b));
    assert!(a.keys().eq(b.keys()), "{:?} {:?}", a.keys(), b.keys());
    for (name, part) in &a {
        let text = |part: &[u8]| String::from_utf8_lossy(part).into_owned();
        let other = &b[name];
        assert!(part == other, "{name}:\n{}\n{}", text(part), text(other));
    }
}

fn document_xml(docx: &[u8]) -> String {
    let main = content(docx).remove("word/document.xml");
    String::from_utf8(main.expect("the main part")).expect("text")
}

fn stored_pictures(docx: &[u8]) -> usize {
    let parts = content(docx);
    let names = parts.keys();
    names.filter(|name| name.starts_with("word/media/")).count()
}

#[test]
fn a_picture_is_the_same_in_another_document() {
    let mut a = open(&fx::bordered_picture_docx());
    let was = told(&pictures(&a)[0]);
    assert!(was.starts_with("[\"C00000\", \"prstDash\", \"outerShdw\"] \"A flag\" Some("));
    select_all(&mut a);
    let (_, html, own) = copied(&mut a);
    /* What any program reads. */
    assert!(
        html.contains(
            " align=\"right\" style=\"float:right;margin:3.6pt 0 3.6pt 9pt;\
             border:2.6666667px dashed #c00000\""
        ),
        "{html}"
    );

    let mut b = saying("There");
    let snapshot = b.snapshot_bytes().expect("a snapshot");
    let depth = b.undo.depth();
    assert_eq!(paste(&mut b, &own), []);
    assert_eq!(b.undo.depth(), depth + 1);
    assert_eq!(told(&pictures(&b)[0]), was);
    assert_eq!(b.undo.current().media.len(), 1);
    let bytes = saved(&mut b);
    let again = open(&bytes);
    assert_eq!(told(&pictures(&again)[0]), was);
    assert_eq!(stored_pictures(&bytes), 1);

    /* The journal pastes it again, a snapshot has it. */
    let tail = vec![Command::PasteHtml {
        html: own,
        media: Vec::new(),
    }];
    let mut back = recovered(snapshot, tail);
    assert_same(&saved(&mut back), &bytes);
    let mut back = recovered(b.snapshot_bytes().expect("a snapshot"), Vec::new());
    assert_same(&saved(&mut back), &bytes);

    ok(&mut b, Command::Undo);
    assert!(pictures(&b).is_empty());
}

#[test]
fn a_second_one_beside_the_first_shares_its_bytes() {
    let mut e = open(&fx::bordered_picture_docx());
    select(&mut e, (0, 0), (0, 3));
    let (_, _, own) = copied(&mut e);
    let end = "\u{FFFC}beside it".len() as u32;
    select(&mut e, (0, end), (0, end));
    assert_eq!(paste(&mut e, &own), []);
    let [a, b] = &pictures(&e)[..] else {
        panic!("{:?}", pictures(&e));
    };
    assert_eq!(told(a), told(b));
    let bytes = saved(&mut e);
    assert_eq!(stored_pictures(&bytes), 1);
    /* Each with a number of its own (issue #1129). */
    let xml = document_xml(&bytes);
    let numbers = xml.split("<wp:docPr ").skip(1);
    let numbers = numbers.filter_map(|tag| tag.split("id=\"").nth(1)?.split('"').next());
    let numbers: std::collections::HashSet<&str> = numbers.collect();
    assert_eq!(numbers.len(), 2, "{xml}");
    let again = open(&bytes);
    let [a, b] = &pictures(&again)[..] else {
        panic!("{:?}", pictures(&again));
    };
    assert_eq!(told(a), told(b));
}

#[test]
fn it_can_be_changed_like_any_picture() {
    let mut a = open(&fx::bordered_picture_docx());
    select_all(&mut a);
    let (_, _, own) = copied(&mut a);
    let mut b = saying("There");
    assert_eq!(paste(&mut b, &own), []);
    let rects = |e: &mut Engine| match ok(e, Command::GetImageRects) {
        Event::ImageRects { images } => images,
        other => panic!("{other:?}"),
    };
    let image = rects(&mut b).remove(0);
    ok(
        &mut b,
        Command::ResizeImage {
            path: image.path,
            at: image.at,
            width_emu: 914_400,
            height_emu: 457_200,
            story: Vec::new(),
        },
    );
    let mut again = open(&saved(&mut b));
    let image = rects(&mut again).remove(0);
    assert_eq!((image.width_emu, image.height_emu), (914_400, 457_200));
    assert!(told(&pictures(&again)[0]).contains("outerShdw"));
    let anchor = pictures(&again)[0].anchor.clone().expect("beside the text");
    assert_eq!(anchor.wrap, WrapKind::Square);
}

/// A picture that is plain says all of itself on the element.
#[test]
fn a_picture_of_our_own_needs_no_markup() {
    let mut a = open(&fx::bordered_picture_docx());
    let mut tree = a.undo.current().clone();
    if let Some(p) = tree.blocks.get_mut(0).and_then(|b| b.as_paragraph_mut()) {
        for object in &mut p.inline_objects {
            object.anchor = None;
            object.source_xml = None;
            assert!(matches!(object.kind, InlineKind::Image { .. }));
        }
    }
    a = Engine::new_headless(tree);
    select_all(&mut a);
    let (_, html, own) = copied(&mut a);
    assert!(!html.contains("data-nge-object") && !own.contains("data-nge-object"));
}

/// Issue #288.
#[test]
fn a_table_pasted_twice_has_no_paragraph_twice() {
    let cell = |id: &str| {
        format!(
            "<w:tc><w:tcPr><w:tcW w:w=\"2000\" w:type=\"dxa\"/></w:tcPr>\
             <w:p w14:paraId=\"{id}\" w14:textId=\"77777777\" w:rsidR=\"00AA11BB\">\
             <w:r><w:t>{id}</w:t></w:r></w:p></w:tc>"
        )
    };
    let xml = format!(
        "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\"><w:body>\
         <w:p w14:paraId=\"10000001\"><w:r><w:t>Before</w:t></w:r></w:p>\
         <w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"2000\"/></w:tblGrid>\
         <w:tr w14:paraId=\"20000001\" w14:textId=\"77777777\">{}{}</w:tr>\
         <w:tr w14:paraId=\"20000002\" w14:textId=\"77777777\">{}{}</w:tr></w:tbl>\
         <w:p w14:paraId=\"10000002\"><w:r><w:t>Behind</w:t></w:r></w:p></w:body></w:document>",
        cell("30000001"),
        cell("30000002"),
        cell("30000003"),
        cell("30000004"),
    );
    let mut e = open(&fx::docx_of(&xml, &[], &[]));
    select_all(&mut e);
    let (_, _, own) = copied(&mut e);
    for _ in 0..2 {
        let last = e.undo.current().blocks.len() as u32 - 1;
        select(&mut e, (last, 0), (last, 0));
        assert_eq!(paste(&mut e, &own), []);
    }
    let out = document_xml(&saved(&mut e));
    assert_eq!(out.matches("<w:tbl>").count(), 3, "{out}");
    let mut ids: Vec<&str> = out
        .split("w14:paraId=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect();
    assert!(ids.contains(&"30000004"), "{ids:?}");
    let all = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), all, "{ids:?}");
}

/// Issue #1397 - pasted markup names its file itself, and a save took that file
/// along when another one had taken its place: whoever got the document had the
/// old picture too. Pasted into another document, and within one.
#[test]
fn a_replaced_picture_leaves_its_file_behind() {
    let new = format_pdf::test_images::png_rgba(10, 20, &[120; 800]);
    let replaced = |mut e: Engine| {
        let (block, at) = {
            let blocks = e.undo.current().blocks.iter().enumerate();
            let mut found = blocks.filter_map(|(n, block)| match block {
                engine::Block::Paragraph(p) => Some((n as u32, p.inline_objects.first()?.at)),
                _ => None,
            });
            found.next().expect("a picture")
        };
        let image = BridgeImageBlob {
            bytes: new.clone(),
            mime: "image/png".into(),
            width: 10,
            height: 20,
        };
        ok(
            &mut e,
            Command::ReplacePicture {
                path: bpos_top(block, at).path,
                at,
                image,
                story: Default::default(),
            },
        );
        saved(&mut e)
    };
    let stored = |docx: &[u8]| -> Vec<Vec<u8>> {
        let parts = content(docx).into_iter();
        let pictures = parts.filter(|(name, _)| name.starts_with("word/media/"));
        pictures.map(|(_, bytes)| bytes).collect()
    };

    let mut a = open(&fx::bordered_picture_docx());
    select(&mut a, (0, 0), (0, 3));
    let (_, _, own) = copied(&mut a);
    let mut b = saying("There");
    assert_eq!(paste(&mut b, &own), []);
    assert!(stored(&replaced(b)) == [new.clone()], "another document");

    /* Over itself, as a cut and a paste would have it. */
    assert_eq!(paste(&mut a, &own), []);
    let bytes = replaced(a);
    assert!(stored(&bytes) == [new.clone()], "the same document");
    let xml = document_xml(&bytes);
    assert!(xml.contains("C00000"), "its border stays: {xml}");
}
