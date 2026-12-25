//! Issue #135 — `write_docx` adds the OPC plumbing for pictures inserted
//! into an OPENED document: a `word/media/*` part, a relationship with a
//! non-colliding id, and a `[Content_Types].xml` default when the
//! extension is new — while every original entry stays byte-identical.

use engine::numbering::ListSynthesisKind;
use engine::{BlockPath, DocumentTree, ImageBlob, InlineKind, LogicalPos};
use format_docx::opc::relationships::parse_relationships;
use format_docx::{DocxArchive, check_document_xml_well_formed, read_docx, write_docx};
use std::io::{Read, Write};

const FIXTURE: &[u8] = include_bytes!("fixtures/word_package_parts.docx");
const IMAGE_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";

fn entries(docx: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut a = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    (0..a.len())
        .map(|i| {
            let mut f = a.by_index(i).expect("entry");
            let mut b = Vec::new();
            f.read_to_end(&mut b).expect("read");
            (f.name().to_owned(), b)
        })
        .collect()
}

fn entry<'a>(all: &'a [(String, Vec<u8>)], name: &str) -> &'a [u8] {
    all.iter()
        .find(|(n, _)| n == name)
        .map(|(_, b)| b.as_slice())
        .unwrap_or_else(|| panic!("missing entry {name}"))
}

fn media_names(all: &[(String, Vec<u8>)]) -> Vec<&str> {
    all.iter()
        .map(|(n, _)| n.as_str())
        .filter(|n| n.starts_with("word/media/"))
        .collect()
}

/// Insert a picture at the end of paragraph 3 (`pictures ￼￼`).
fn with_inserted_picture(doc: &DocumentTree, mime: &str, bytes: &[u8]) -> DocumentTree {
    let len = doc.nth_paragraph(3).expect("paragraph 3").text.len() as u32;
    doc.insert_inline_image_at(
        LogicalPos {
            path: BlockPath::top(3),
            offset: len,
        },
        ImageBlob {
            content_type: mime.into(),
            data: bytes.to_vec().into(),
        },
        914_400,
        914_400,
    )
}

fn image_rel_ids(doc: &DocumentTree, para: u32) -> Vec<String> {
    doc.nth_paragraph(para)
        .expect("paragraph")
        .inline_objects
        .iter()
        .filter_map(|io| match &io.kind {
            InlineKind::Image { rel_id, .. } => Some(rel_id.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn inserted_picture_gets_a_media_part_relationship_and_content_type() {
    let archive: DocxArchive = read_docx(FIXTURE).expect("read");
    let source = entries(FIXTURE);
    const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F'];
    let edited = with_inserted_picture(&archive.document, "image/jpeg", JPEG);
    let saved = write_docx(&archive, &edited).expect("write");
    check_document_xml_well_formed(&saved).expect("well-formed document.xml");
    let out = entries(&saved);

    /* Three media parts: the two originals byte-identical, the new one
    named above the highest existing `imageN`. */
    assert_eq!(
        media_names(&out),
        vec![
            "word/media/image1.png",
            "word/media/image2.png",
            "word/media/image3.jpeg"
        ]
    );
    for name in ["word/media/image1.png", "word/media/image2.png"] {
        assert_eq!(entry(&out, name), entry(&source, name), "{name}");
    }
    assert_eq!(entry(&out, "word/media/image3.jpeg"), JPEG);

    /* The rels part: every source row kept byte-identical (additive
    splice), one new image row with an id above EVERY rels part's rIdN
    (document rels top out at rId11). */
    let src_rels = std::str::from_utf8(entry(&source, "word/_rels/document.xml.rels")).unwrap();
    let out_rels = std::str::from_utf8(entry(&out, "word/_rels/document.xml.rels")).unwrap();
    let head = src_rels.strip_suffix("</Relationships>").unwrap();
    assert!(out_rels.starts_with(head), "{out_rels}");
    let rels = parse_relationships(out_rels.as_bytes()).expect("rels parse");
    assert_eq!(rels.items.len(), 12);
    let new = rels.by_id("rId12").expect("new image relationship");
    assert_eq!(new.rel_type, IMAGE_REL);
    assert_eq!(new.target, "media/image3.jpeg");
    let mut ids: Vec<&str> = rels.items.iter().map(|r| r.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 12, "relationship ids are unique");

    /* Content types gain exactly one `jpeg` default; source rows kept. */
    let src_ct = std::str::from_utf8(entry(&source, "[Content_Types].xml")).unwrap();
    let out_ct = std::str::from_utf8(entry(&out, "[Content_Types].xml")).unwrap();
    assert!(out_ct.starts_with(src_ct.strip_suffix("</Types>").unwrap()));
    assert!(out_ct.ends_with(r#"<Default Extension="jpeg" ContentType="image/jpeg"/></Types>"#));

    /* Every other sibling entry is byte-identical. */
    for (name, bytes) in &source {
        if matches!(
            name.as_str(),
            "word/document.xml" | "word/_rels/document.xml.rels" | "[Content_Types].xml"
        ) {
            continue;
        }
        assert_eq!(entry(&out, name), bytes.as_slice(), "{name} drifted");
    }

    /* The saved document references the package id, and re-reads with
    all three pictures resolvable. */
    let doc_xml = std::str::from_utf8(entry(&out, "word/document.xml")).unwrap();
    assert!(doc_xml.contains(r#"r:embed="rId12""#), "{doc_xml}");
    assert!(
        !doc_xml.contains("nge_img"),
        "engine ids never reach the file"
    );
    let reread = read_docx(&saved).expect("re-read");
    let ids = image_rel_ids(&reread.document, 3);
    assert_eq!(ids, vec!["rId9", "rId10", "rId12"]);
    /* Issue #188 — blobs are keyed by the part-resolved target path. */
    let keys: Vec<&str> = reread
        .document
        .nth_paragraph(3)
        .expect("paragraph 3")
        .inline_objects
        .iter()
        .filter_map(|io| io.kind.image_media_key())
        .collect();
    assert_eq!(keys.len(), 3);
    for key in &keys {
        assert!(reread.document.media.contains_key(*key), "{key} resolves");
    }
    assert_eq!(reread.document.media[keys[2]].data, JPEG);

    /* The live tree keeps its engine id — only the written copy renames. */
    assert!(
        image_rel_ids(&edited, 3)
            .iter()
            .any(|id| id.starts_with("nge_img_"))
    );
}

#[test]
fn inserted_png_reuses_the_existing_default_and_a_resave_is_stable() {
    let archive = read_docx(FIXTURE).expect("read");
    const PNG: &[u8] = &[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 9];
    let edited = with_inserted_picture(&archive.document, "image/png", PNG);
    let saved = write_docx(&archive, &edited).expect("write");
    let out = entries(&saved);
    let src = entries(FIXTURE);
    /* `png` is already typed — content types untouched. */
    assert_eq!(
        entry(&out, "[Content_Types].xml"),
        entry(&src, "[Content_Types].xml")
    );
    assert_eq!(
        media_names(&out),
        vec![
            "word/media/image1.png",
            "word/media/image2.png",
            "word/media/image3.png"
        ]
    );

    /* Open the saved file and save again with no edit: the picture is an
    imported one now — nothing more is added, nothing drifts. */
    let reopened = read_docx(&saved).expect("re-read");
    let resaved = write_docx(&reopened, &reopened.document).expect("resave");
    assert_eq!(entries(&resaved), out, "zero-edit resave is byte-identical");
}

#[test]
fn picture_inserted_then_deleted_is_not_written() {
    let archive = read_docx(FIXTURE).expect("read");
    let edited = with_inserted_picture(&archive.document, "image/gif", b"GIF89a");
    /* Delete the sentinel again: the blob stays in `media`, unreferenced. */
    let len = edited.nth_paragraph(3).unwrap().text.len() as u32;
    let deleted = edited.delete_range(
        LogicalPos {
            path: BlockPath::top(3),
            offset: len - 3,
        },
        LogicalPos {
            path: BlockPath::top(3),
            offset: len,
        },
    );
    assert!(!deleted.media.is_empty());
    let saved = write_docx(&archive, &deleted).expect("write");
    let out = entries(&saved);
    let src = entries(FIXTURE);
    assert_eq!(media_names(&out).len(), 2);
    for name in ["[Content_Types].xml", "word/_rels/document.xml.rels"] {
        assert_eq!(entry(&out, name), entry(&src, name), "{name}");
    }
}

/// A document made here (no source package): each picture it shows is a part
/// with its own type and one row; one that was deleted again is not there.
#[test]
fn a_document_made_here_holds_the_pictures_it_shows() {
    let mut doc = DocumentTree::from_paragraphs(["one".to_string()]);
    for mime in ["image/webp", "image/png", "image/gif"] {
        let at = LogicalPos {
            path: BlockPath::top(0),
            offset: 0,
        };
        let blob = ImageBlob {
            content_type: mime.into(),
            data: mime.as_bytes().to_vec().into(),
        };
        doc = doc.insert_inline_image_at(at, blob, 914_400, 914_400);
    }
    /* The gif stands first: it was put in last. */
    let to = |offset| LogicalPos {
        path: BlockPath::top(0),
        offset,
    };
    let doc = doc.delete_range(to(0), to(3));
    assert_eq!(doc.media.len(), 3, "undo may want it back");

    let saved = format_docx::build_minimal_docx(&doc).expect("save");
    let all = entries(&saved);
    let mut names = media_names(&all);
    names.sort_unstable();
    assert_eq!(names, ["word/media/image1.webp", "word/media/image2.png"]);
    let types = String::from_utf8_lossy(entry(&all, "[Content_Types].xml")).into_owned();
    for (extension, there) in [("png", 1), ("webp", 1), ("gif", 0)] {
        let default = format!("Extension=\"{extension}\" ContentType=\"image/{extension}\"");
        assert_eq!(types.matches(&default).count(), there, "{types}");
    }
    let rels = parse_relationships(entry(&all, "word/_rels/document.xml.rels")).expect("rels");
    assert_eq!(rels.by_type(IMAGE_REL).count(), 2);
    let back = read_docx(&saved).expect("read").document;
    assert_eq!(back.media["word/media/image1.webp"].data, b"image/webp");
    assert_eq!(back.media["word/media/image2.png"].data, b"image/png");
}

/// The file that has these entries.
fn packed(all: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in all {
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(name.as_str(), options).expect("start");
        zip.write_all(bytes).expect("write");
    }
    zip.finish().expect("finish").into_inner()
}

/// `doc` without the picture `key` in its paragraph `paragraph`.
fn without_picture(doc: &DocumentTree, paragraph: u32, key: &str) -> DocumentTree {
    let shown = &doc
        .nth_paragraph(paragraph)
        .expect("paragraph")
        .inline_objects;
    let mut shown = shown.iter();
    let picture = shown.find(|io| io.kind.image_media_key() == Some(key));
    let from = picture.expect("the picture").at;
    let at = |offset| LogicalPos {
        path: BlockPath::top(paragraph),
        offset,
    };
    doc.delete_range(at(from), at(from + '\u{FFFC}'.len_utf8() as u32))
}

const FIRST: &str = "word/media/image1.png";
const SECOND: &str = "word/media/image2.png";
const MAIN_RELS: &str = "word/_rels/document.xml.rels";

/// Issue #299 — whoever deletes a picture and sends the file does not send the
/// picture: its part and its relationship go, and nothing else changes.
#[test]
fn a_picture_deleted_from_an_opened_file_leaves_the_file() {
    let archive = read_docx(FIXTURE).expect("read");
    let source = entries(FIXTURE);
    let one = without_picture(&archive.document, 3, FIRST);
    let saved = write_docx(&archive, &one).expect("write");
    let out = entries(&saved);
    assert_eq!(media_names(&out), [SECOND]);
    let rels = parse_relationships(entry(&out, MAIN_RELS)).expect("rels");
    assert!(rels.by_id("rId9").is_none());
    assert_eq!(rels.items.len(), 10);
    for (name, bytes) in &source {
        if ![FIRST, MAIN_RELS, "word/document.xml"].contains(&name.as_str()) {
            assert_eq!(entry(&out, name), bytes.as_slice(), "{name} drifted");
        }
    }
    let reread = read_docx(&saved).expect("re-read");
    assert_eq!(image_rel_ids(&reread.document, 3), ["rId10"]);

    /* With the last PNG its content type goes. */
    let none = without_picture(&one, 3, SECOND);
    let out = entries(&write_docx(&archive, &none).expect("write"));
    assert!(media_names(&out).is_empty());
    let types = std::str::from_utf8(entry(&out, "[Content_Types].xml")).expect("text");
    assert!(!types.contains("png"), "{types}");

    /* After an Undo the next save has both again. */
    let back = entries(&write_docx(&archive, &archive.document).expect("write"));
    assert_eq!(media_names(&back), [FIRST, SECOND]);
}

/// What the text still shows somewhere stays, a deletion that is only marked
/// (review mode) stays, and so does a picture that nothing showed before.
#[test]
fn a_picture_that_is_shown_or_never_was_stays_in_the_file() {
    const LOOSE: &str = "word/media/loose.png";
    let mut source = entries(FIXTURE);
    source.push((LOOSE.into(), b"loose".to_vec()));
    let rels = source.iter_mut().find(|(n, _)| n == MAIN_RELS);
    let rels = &mut rels.expect("rels").1;
    let row = format!(
        r#"<Relationship Id="rId70" Type="{IMAGE_REL}" Target="media/loose.png"/></Relationships>"#
    );
    let with_row = String::from_utf8_lossy(rels).replace("</Relationships>", &row);
    *rels = with_row.into_bytes();
    let archive = read_docx(&packed(&source)).expect("read");

    let mut twice = archive.document.clone();
    twice.blocks.push_back(twice.blocks[3].clone());
    let once = without_picture(&twice, 3, FIRST);
    let out = entries(&write_docx(&archive, &once).expect("write"));
    assert_eq!(media_names(&out), [FIRST, SECOND, LOOSE]);

    let gone = without_picture(&archive.document, 3, FIRST);
    let out = entries(&write_docx(&archive, &gone).expect("write"));
    assert_eq!(media_names(&out), [SECOND, LOOSE]);

    let len = archive.document.nth_paragraph(3).expect("it").text.len() as u32;
    let at = |offset| LogicalPos {
        path: BlockPath::top(3),
        offset,
    };
    let (who, when) = ("Reviewer".to_string(), "2026-12-24T00:00:00Z".to_string());
    let marked = archive
        .document
        .tracked_delete_range(at(0), at(len), who, when);
    let out = entries(&write_docx(&archive, &marked).expect("write"));
    assert_eq!(media_names(&out), [FIRST, SECOND, LOOSE]);
}

/// The same for a header, whose rows are its own.
#[test]
fn a_picture_deleted_from_a_header_leaves_the_file() {
    let mut source = entries(FIXTURE);
    let text = String::from_utf8(entry(&source, "word/document.xml").to_vec()).expect("text");
    let from = text.find("<w:drawing>").expect("a drawing");
    let to = from + text[from..].find("</w:drawing>").expect("its end") + "</w:drawing>".len();
    let drawing = text[from..to].replace("rId9", "rId2");
    let spaces = r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" "#;
    for (name, bytes) in &mut source {
        let part = String::from_utf8_lossy(bytes);
        let changed = match name.as_str() {
            "word/header1.xml" => part
                .replace("<w:hdr ", &format!("<w:hdr {spaces}"))
                .replace("<w:t>Header text</w:t>", &format!("{drawing}<w:t>Header text</w:t>")),
            "word/_rels/header1.xml.rels" => part.replace(
                "</Relationships>",
                &format!(r#"<Relationship Id="rId2" Type="{IMAGE_REL}" Target="media/logo.png"/></Relationships>"#),
            ),
            _ => continue,
        };
        *bytes = changed.into_bytes();
    }
    const LOGO: &str = "word/media/logo.png";
    source.push((LOGO.into(), b"logo".to_vec()));
    let archive = read_docx(&packed(&source)).expect("read");
    let out = entries(&write_docx(&archive, &archive.document).expect("write"));
    assert_eq!(media_names(&out), [FIRST, SECOND, LOGO]);

    let mut doc = archive.document.clone();
    let header = DocumentTree::from_blocks(doc.headers["rId6"].clone());
    let header = without_picture(&header, 0, LOGO);
    doc.headers.insert("rId6".into(), header.blocks.to_vec());
    doc.hf_dirty.headers.insert("rId6".into());
    let out = entries(&write_docx(&archive, &doc).expect("write"));
    assert_eq!(media_names(&out), [FIRST, SECOND]);
    let rels = parse_relationships(entry(&out, "word/_rels/header1.xml.rels")).expect("rels");
    assert!(rels.by_id("rId2").is_none());
}

/// The picture was all that the text led to, and this save adds a header and a
/// list. The part that held its row stays for theirs: without it nothing leads
/// to the header, and its text is gone when the file is opened.
#[test]
fn what_is_new_is_led_to_when_the_last_picture_goes() {
    let archive = read_docx(include_bytes!("fixtures/text_box_pictures.docx")).expect("read");
    let mut doc = archive.document.clone();
    doc.blocks = doc.blocks.iter().take(1).cloned().collect();
    let out = entries(&write_docx(&archive, &doc).expect("write"));
    assert!(media_names(&out).is_empty());
    assert!(out.iter().all(|(name, _)| name != MAIN_RELS));

    let start = LogicalPos {
        path: BlockPath::top(0),
        offset: 0,
    };
    let header = vec![engine::Block::Paragraph(engine::Paragraph {
        text: "ترويسة".into(),
        ..Default::default()
    })];
    let doc = doc
        .toggle_list_on_range(start.clone(), start.clone(), ListSynthesisKind::Number)
        .with_updated_header_part("ngeHf1", header)
        .set_section_hf_default_ref_at(start, true, "ngeHf1");
    let saved = write_docx(&archive, &doc).expect("write");
    let rels = entries(&saved);
    let rels = parse_relationships(entry(&rels, MAIN_RELS)).expect("rels parse");
    assert!(rels.items.iter().all(|r| r.rel_type != IMAGE_REL));
    let back = read_docx(&saved).expect("re-read").document;
    let texts = back.headers.values().flatten().map(|b| match b {
        engine::Block::Paragraph(p) => p.text.clone(),
        engine::Block::Table(_) => String::new(),
    });
    assert_eq!(texts.collect::<Vec<_>>(), ["ترويسة"]);
    let first = back.nth_paragraph(0).expect("a paragraph");
    assert!(first.resolved_marker.is_some(), "the number of the list");
}

/// Issue #1443 — what else a person deletes from the text goes with it: a chart
/// with its workbook, an embedded object with its preview, a SmartArt with its
/// drawing, the address of a link. What a second chart names stays.
#[test]
fn what_is_deleted_from_the_text_leaves_the_file() {
    fn frame(uri: &str, inside: &str) -> String {
        format!(
            r#"<w:p><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="914400" cy="457200"/><wp:docPr id="40" name="Object"/><wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri="{uri}">{inside}</a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
        )
    }
    const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
    const DIAGRAM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";
    const OF_WORD: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const OF_2007: &str = "http://schemas.microsoft.com/office/2007/relationships";
    let chart = |id: &str| {
        frame(
            CHART,
            &format!(r#"<c:chart xmlns:c="{CHART}" r:id="{id}"/>"#),
        )
    };
    let paragraphs = [
        chart("rId80"),
        chart("rId81"),
        r#"<w:p><w:r><w:object><v:shape xmlns:v="urn:schemas-microsoft-com:vml" id="s1" style="width:50pt;height:50pt"><v:imagedata r:id="rId82"/></v:shape><o:OLEObject xmlns:o="urn:schemas-microsoft-com:office:office" Type="Embed" ProgID="Excel.Sheet.12" ShapeID="s1" DrawAspect="Content" ObjectID="_1" r:id="rId83"/></w:object></w:r></w:p>"#.to_string(),
        r#"<w:p><w:hyperlink r:id="rId84"><w:r><w:t>our plans</w:t></w:r></w:hyperlink></w:p>"#.to_string(),
        frame(
            DIAGRAM,
            &format!(r#"<dgm:relIds xmlns:dgm="{DIAGRAM}" r:dm="rId85" r:lo="rId86" r:qs="rId87" r:cs="rId88"/>"#),
        ),
    ];
    let rows = [
        ("rId80", OF_WORD, "chart", "charts/chart1.xml"),
        ("rId81", OF_WORD, "chart", "charts/chart2.xml"),
        ("rId82", OF_WORD, "image", "media/preview.png"),
        ("rId83", OF_WORD, "package", "embeddings/sheet.xlsx"),
        ("rId85", OF_WORD, "diagramData", "diagrams/data1.xml"),
        ("rId86", OF_WORD, "diagramLayout", "diagrams/layout1.xml"),
        (
            "rId87",
            OF_WORD,
            "diagramQuickStyle",
            "diagrams/quickStyle1.xml",
        ),
        ("rId88", OF_WORD, "diagramColors", "diagrams/colors1.xml"),
        ("rId89", OF_2007, "diagramDrawing", "diagrams/drawing1.xml"),
    ];
    let row = |(id, family, kind, target): (&str, &str, &str, &str)| {
        format!(r#"<Relationship Id="{id}" Type="{family}/{kind}" Target="{target}"/>"#)
    };
    let link = format!(
        r#"<Relationship Id="rId84" Type="{OF_WORD}/hyperlink" Target="https://example.com/plans" TargetMode="External"/>"#
    );
    let all_rows = rows.map(row).concat() + &link + "</Relationships>";
    let book = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{OF_WORD}/package" Target="../embeddings/numbers.xlsx"/></Relationships>"#
    );
    let space = format!(
        r#"<c:chartSpace xmlns:c="{CHART}"><c:chart><c:plotArea/></c:chart></c:chartSpace>"#
    );
    let data = format!(
        r#"<dgm:dataModel xmlns:dgm="{DIAGRAM}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dgm:extLst><a:ext uri="http://schemas.microsoft.com/office/drawing/2008/diagram"><dsp:dataModelExt xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" relId="rId89"/></a:ext></dgm:extLst></dgm:dataModel>"#
    );
    let mut source = entries(FIXTURE);
    for (name, bytes) in &mut source {
        let part = String::from_utf8_lossy(bytes).into_owned();
        let changed = match name.as_str() {
            "word/document.xml" => {
                let end = part.rfind("<w:sectPr").expect("the section");
                [&part[..end], &paragraphs.concat(), &part[end..]].concat()
            }
            MAIN_RELS => part.replace("</Relationships>", &all_rows),
            _ => continue,
        };
        *bytes = changed.into_bytes();
    }
    let new_parts: [(&str, &str); 12] = [
        ("word/charts/chart1.xml", space.as_str()),
        ("word/charts/_rels/chart1.xml.rels", &book),
        ("word/charts/chart2.xml", &space),
        ("word/charts/_rels/chart2.xml.rels", &book),
        ("word/embeddings/numbers.xlsx", "numbers"),
        ("word/media/preview.png", "preview"),
        ("word/embeddings/sheet.xlsx", "sheet"),
        ("word/diagrams/data1.xml", &data),
        ("word/diagrams/layout1.xml", "<layout/>"),
        ("word/diagrams/quickStyle1.xml", "<style/>"),
        ("word/diagrams/colors1.xml", "<colors/>"),
        ("word/diagrams/drawing1.xml", "<drawing/>"),
    ];
    let count = new_parts.len();
    source.extend(new_parts.map(|(name, text)| (name.to_string(), text.as_bytes().to_vec())));
    let archive = read_docx(&packed(&source)).expect("read");
    let first = archive.document.blocks.len() - paragraphs.len();

    /* Which of the new parts a save has when these paragraphs are deleted. */
    let left = |deleted: &[usize]| -> (Vec<String>, String) {
        let mut doc = archive.document.clone();
        for paragraph in deleted.iter().rev() {
            doc.blocks.remove(first + paragraph);
        }
        let out = entries(&write_docx(&archive, &doc).expect("write"));
        let is_new = |name: &str| new_parts.iter().any(|(new, _)| *new == name);
        let names = out.iter().map(|(name, _)| name.clone());
        let rels = String::from_utf8_lossy(entry(&out, MAIN_RELS)).into_owned();
        (names.filter(|name| is_new(name)).collect(), rels)
    };
    let (all, rels) = left(&[]);
    assert_eq!(all.len(), count, "nothing deleted: {all:?}");
    assert!(rels.contains("example.com/plans"));

    let (parts, rels) = left(&[0]);
    assert!(!parts.iter().any(|p| p.contains("chart1")), "{parts:?}");
    assert_eq!(parts.len(), count - 2, "the second chart has the numbers");
    assert!(!rels.contains("rId80"), "{rels}");
    let (parts, _) = left(&[0, 1]);
    assert!(
        !parts
            .iter()
            .any(|p| p.contains("chart") || p.contains("numbers"))
    );
    assert_eq!(parts.len(), count - 5, "{parts:?}");

    let (parts, _) = left(&[2]);
    assert!(
        !parts
            .iter()
            .any(|p| p.contains("sheet") || p.contains("preview"))
    );
    assert_eq!(parts.len(), count - 2, "{parts:?}");

    let (parts, rels) = left(&[3]);
    assert!(!rels.contains("example.com/plans"), "{rels}");
    assert_eq!(parts.len(), count, "a link has no part");

    let (parts, rels) = left(&[4]);
    assert!(!parts.iter().any(|p| p.contains("diagrams")), "{parts:?}");
    assert_eq!(parts.len(), count - 5, "{parts:?}");
    assert!(
        !rels.contains("rId89"),
        "the drawing its data names: {rels}"
    );
}
