//! Issue #636 — the rows a save adds to `[Content_Types].xml` and to a
//! part's `.rels` reach the part however the source spells its root.
//!
//! The splices used to look for the literal bytes `</Relationships>` /
//! `</Types>` and, when they were not there (a self-closing root, a prefixed
//! one, `</Relationships >`), returned the part unchanged: the saved package
//! named relationship ids nothing declared and carried parts nothing
//! reached. `opc::rows` is the one splice now.

use super::*;
use crate::opc::archive::read_docx;
use crate::opc::content_types::parse_content_types;
use crate::opc::relationships::{TargetMode, parse_relationships};
use engine::{BlockPath, ImageBlob, LogicalPos, NoteKind};
use std::io::Read;

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG_RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const PKG_TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const DOC_RELS: &str = "word/_rels/document.xml.rels";
const TYPES: &str = "[Content_Types].xml";
const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// The content types every package below declares, spelled with `prefix`.
fn type_rows(prefix: &str) -> String {
    format!(
        "<{prefix}Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <{prefix}Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <{prefix}Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>"
    )
}

fn plain_types() -> String {
    format!("<Types xmlns=\"{PKG_TYPES}\">{}</Types>", type_rows(""))
}

/// A package holding one paragraph (`hello`), with `types` and — when
/// given — `rels` as its content-types part and the main part's rels.
fn package(types: &str, rels: Option<&str>) -> Vec<u8> {
    let document = format!(
        "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:r=\"{REL}\"><w:body><w:p><w:r><w:t>hello</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"
    );
    let mut parts: Vec<(String, Vec<u8>)> = [
        (TYPES, types),
        ("_rels/.rels", DOT_RELS_XML),
        ("word/document.xml", document.as_str()),
    ]
    .map(|(n, d)| (n.to_string(), d.as_bytes().to_vec()))
    .into();
    parts.extend(rels.map(|r| (DOC_RELS.to_string(), r.as_bytes().to_vec())));
    zip_of(&parts)
}

fn zip_of(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut zip = ZipWriter::new(Cursor::new(&mut buf));
    for (name, data) in parts {
        zip.start_file(name, SimpleFileOptions::default())
            .expect("start");
        zip.write_all(data).expect("write");
    }
    zip.finish().expect("finish");
    buf
}

/// Every legal spelling of an empty relationships root, and one with rows.
fn rels_spellings() -> Vec<(&'static str, String)> {
    vec![
        (
            "self-closing",
            format!("<Relationships xmlns=\"{PKG_RELS}\"/>"),
        ),
        (
            "self-closing, spaced, declared",
            format!(
                "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<Relationships xmlns=\"{PKG_RELS}\" />\r\n"
            ),
        ),
        (
            "prefixed",
            format!("<rel:Relationships xmlns:rel=\"{PKG_RELS}\"></rel:Relationships>"),
        ),
        (
            "prefixed, self-closing",
            format!("<rel:Relationships xmlns:rel=\"{PKG_RELS}\"/>"),
        ),
        (
            "spaced end tag",
            format!("<Relationships xmlns=\"{PKG_RELS}\"></Relationships >"),
        ),
        (
            "a comment naming the end tag",
            format!(
                "<Relationships xmlns=\"{PKG_RELS}\"><!-- </Relationships> --></Relationships>"
            ),
        ),
        (
            "prefixed, with a row",
            format!(
                "<rel:Relationships xmlns:rel=\"{PKG_RELS}\"><rel:Relationship Id=\"rId7\" \
                 Type=\"{REL}/hyperlink\" Target=\"https://source.example/\" TargetMode=\"External\"/>\
                 </rel:Relationships>"
            ),
        ),
        (
            "single-quoted row",
            format!(
                "<Relationships xmlns='{PKG_RELS}'><Relationship Id='rId1' Type='{REL}/hyperlink' \
                 Target='https://source.example/' TargetMode='External'/></Relationships>"
            ),
        ),
    ]
}

fn types_spellings() -> Vec<(&'static str, String)> {
    vec![
        ("plain", plain_types()),
        (
            "prefixed",
            format!(
                "<ct:Types xmlns:ct=\"{PKG_TYPES}\">{}</ct:Types>",
                type_rows("ct:")
            ),
        ),
        (
            "spaced end tag",
            format!("<Types xmlns=\"{PKG_TYPES}\">{}</Types\n>", type_rows("")),
        ),
    ]
}

fn entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut a = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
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

fn at_end() -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(0),
        offset: 5,
    }
}

fn with_picture(doc: &DocumentTree) -> DocumentTree {
    doc.insert_inline_image_at(
        at_end(),
        ImageBlob {
            content_type: "image/png".into(),
            data: PNG.to_vec().into(),
        },
        914_400,
        914_400,
    )
}

fn with_link(doc: &DocumentTree, target: &str) -> DocumentTree {
    let mut doc = doc.clone();
    let p = doc.blocks[0].as_paragraph_mut().expect("paragraph");
    p.hyperlinks.push(Hyperlink {
        start: 0,
        end: 5,
        target: target.into(),
        ..Default::default()
    });
    p.dirty = true;
    doc
}

/// Every relationship id the saved main part names is declared once, every
/// internal target is in the package, and every part but the package's own
/// plumbing has a content type of its own (never the bare `xml` default).
fn assert_package_is_closed(saved: &[u8], what: &str) {
    let all = entries(saved);
    let names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
    let mut unique = names.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), names.len(), "{what}: a part twice: {names:?}");
    let types = parse_content_types(entry(&all, TYPES)).expect("content types");
    let mut reached: Vec<String> = vec!["word/document.xml".into()];
    let rels = parse_relationships(entry(&all, DOC_RELS)).expect("rels");
    let mut ids: Vec<&str> = rels.items.iter().map(|r| r.id.as_str()).collect();
    ids.sort_unstable();
    let count = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), count, "{what}: an id twice: {ids:?}");
    for r in &rels.items {
        if r.target_mode == TargetMode::Internal {
            let part = format!("word/{}", r.target);
            assert!(
                names.contains(&part.as_str()),
                "{what}: {r:?} names no part"
            );
            reached.push(part);
        }
    }
    let xml = std::str::from_utf8(entry(&all, "word/document.xml")).expect("utf8");
    for attr in ["r:id=\"", "r:embed=\""] {
        for rest in xml.split(attr).skip(1) {
            let id = rest.split('"').next().expect("id");
            assert!(rels.by_id(id).is_some(), "{what}: {id} dangles\n{xml}");
        }
    }
    for name in names {
        if name == TYPES || name.ends_with(".rels") {
            continue;
        }
        assert!(
            reached.iter().any(|r| r == name),
            "{what}: {name} is an orphan"
        );
        let ct = types.lookup(&format!("/{name}"));
        assert!(
            ct.is_some_and(|t| t != "application/xml"),
            "{what}: {name} has content type {ct:?}"
        );
    }
}

/// A picture, a link, a comment, a footnote, Track Changes and a new list —
/// each gives the package a part and / or a row.
fn edits(doc: &DocumentTree) -> Vec<(&'static str, DocumentTree)> {
    let mut commented = doc.clone();
    commented.comment_defs.insert(
        0,
        engine::CommentDef {
            author: "A".into(),
            paragraphs: vec!["note".into()],
            resolved: true,
            ..Default::default()
        },
    );
    let mut tracked = doc.clone();
    tracked.settings.track_revisions = true;
    let all = {
        let d = with_link(&with_picture(doc), "https://new.example/?a=1&b=2");
        let (mut d, _) = d.insert_note_at(at_end(), NoteKind::Footnote);
        d.comment_defs = commented.comment_defs.clone();
        d.settings.track_revisions = true;
        d
    };
    vec![
        ("picture", with_picture(doc)),
        ("link", with_link(doc, "https://new.example/?a=1&b=2")),
        ("comment", commented),
        (
            "footnote",
            doc.insert_note_at(at_end(), NoteKind::Footnote).0,
        ),
        ("endnote", doc.insert_note_at(at_end(), NoteKind::Endnote).0),
        ("track changes", tracked),
        (
            "list",
            doc.toggle_list_on_range(
                LogicalPos::new(BlockPath::top(0), 0),
                at_end(),
                engine::numbering::ListSynthesisKind::Bullet,
            ),
        ),
        ("everything", all),
    ]
}

#[test]
fn every_new_part_is_declared_however_the_rels_root_is_spelled() {
    let mut spellings: Vec<(&str, Option<String>)> = rels_spellings()
        .into_iter()
        .map(|(n, x)| (n, Some(x)))
        .collect();
    spellings.push(("no rels part", None));
    for (name, rels) in spellings {
        let source = package(&plain_types(), rels.as_deref());
        let archive = read_docx(&source).expect("read");
        assert_eq!(
            write_docx(&archive, &archive.document)
                .map(|b| entries(&b))
                .expect("zero-edit"),
            {
                /* The writer packs the main part last. */
                let mut want = entries(&source);
                want.sort_by_key(|(n, _)| n == "word/document.xml");
                want
            },
            "{name}: a zero-edit save changed the package"
        );
        for (edit, doc) in edits(&archive.document) {
            let what = format!("{name} / {edit}");
            let saved = write_docx(&archive, &doc).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_package_is_closed(&saved, &what);
            let ui = save_docx(&doc).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_package_is_closed(&ui, &what);
            /* Every source byte is still there: rows are only added. */
            if let Some(src) = &rels {
                let out = entries(&saved);
                let out = std::str::from_utf8(entry(&out, DOC_RELS)).expect("utf8");
                if let Some(head) = src
                    .split("</")
                    .next()
                    .filter(|_| !src.contains("/>\r\n") && !src.ends_with("/>"))
                {
                    assert!(out.starts_with(head), "{what}: {out}");
                }
            }
        }
    }
}

#[test]
fn every_new_part_is_typed_however_the_content_types_root_is_spelled() {
    let rels = format!("<Relationships xmlns=\"{PKG_RELS}\"/>");
    for (name, types) in types_spellings() {
        let archive = read_docx(&package(&types, Some(&rels))).expect("read");
        for (edit, doc) in edits(&archive.document) {
            let what = format!("{name} / {edit}");
            let saved = write_docx(&archive, &doc).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_package_is_closed(&saved, &what);
        }
    }
}

/// The picture and the link are what the user would lose: they are there
/// after a reopen, whatever the root was.
#[test]
fn an_inserted_picture_and_link_survive_the_reopen() {
    const LINK: &str = "https://new.example/?q=\"a\"&b=<2>";
    for (name, rels) in rels_spellings() {
        let archive = read_docx(&package(&plain_types(), Some(&rels))).expect("read");
        let doc = with_link(&with_picture(&archive.document), LINK);
        let back = read_docx(&write_docx(&archive, &doc).expect("write")).expect("reopen");
        let p = back.document.nth_paragraph(0).expect("paragraph");
        assert_eq!(
            p.hyperlinks
                .iter()
                .map(|h| h.target.as_str())
                .collect::<Vec<_>>(),
            [LINK],
            "{name}"
        );
        let key = p
            .inline_objects
            .iter()
            .find_map(|o| match &o.kind {
                InlineKind::Image { media_key, .. } => media_key.clone(),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{name}: the picture resolves to no part"));
        assert_eq!(back.document.media[&key].data, PNG, "{name}");
    }
}

/// The reader sees the rows of a prefixed table: a link and a picture the
/// SOURCE declares there used to read as dangling and were dropped.
#[test]
fn rows_of_a_prefixed_relationships_part_are_read() {
    let rels = format!(
        "<rel:Relationships xmlns:rel=\"{PKG_RELS}\"><rel:Relationship Id=\"rId7\" \
         Type=\"{REL}/hyperlink\" Target=\"https://source.example/\" TargetMode=\"External\"/>\
         </rel:Relationships>"
    );
    let source = package(&plain_types(), Some(&rels));
    let mut parts = entries(&source);
    for (n, b) in &mut parts {
        if n == "word/document.xml" {
            *b = String::from_utf8(b.clone())
                .expect("utf8")
                .replace(
                    "<w:r><w:t>hello</w:t></w:r>",
                    "<w:hyperlink r:id=\"rId7\"><w:r><w:t>hello</w:t></w:r></w:hyperlink>",
                )
                .into_bytes();
        }
    }
    let archive = read_docx(&zip_of(&parts)).expect("read");
    let p = archive.document.nth_paragraph(0).expect("paragraph");
    assert_eq!(p.hyperlinks.len(), 1);
    assert_eq!(p.hyperlinks[0].target, "https://source.example/");
}

/// A picture row is there for its id: a source row that already names the
/// new part's path (its part is missing) must not stand in for it, and the
/// new part must not take the missing one's name.
#[test]
fn a_dangling_source_row_never_swallows_a_new_pictures_row() {
    let rels = format!(
        "<Relationships xmlns=\"{PKG_RELS}\"><Relationship Id=\"rId3\" Type=\"{REL}/image\" \
         Target=\"media/image1.png\"/></Relationships>"
    );
    let archive = read_docx(&package(&plain_types(), Some(&rels))).expect("read");
    let saved = write_docx(&archive, &with_picture(&archive.document)).expect("write");
    let all = entries(&saved);
    let out = parse_relationships(entry(&all, DOC_RELS)).expect("rels");
    assert_eq!(out.items.len(), 2);
    let new = out.by_id("rId4").expect("the new row");
    assert_eq!(new.target, "media/image2.png");
    assert_eq!(entry(&all, "word/media/image2.png"), PNG);
}

/// An id at the top of the `rIdN` range used to spin the picture plan
/// forever and overflow the link ids.
#[test]
fn the_highest_relationship_id_leaves_room_for_new_ones() {
    let rels = format!(
        "<Relationships xmlns=\"{PKG_RELS}\"><Relationship Id=\"rId4294967295\" \
         Type=\"{REL}/hyperlink\" Target=\"https://source.example/\" TargetMode=\"External\"/>\
         </Relationships>"
    );
    let archive = read_docx(&package(&plain_types(), Some(&rels))).expect("read");
    let doc = with_link(&with_picture(&archive.document), "https://new.example/");
    let all = entries(&write_docx(&archive, &doc).expect("write"));
    let out = parse_relationships(entry(&all, DOC_RELS)).expect("rels");
    assert_eq!(out.items.len(), 3);
}

/// A table with no root the scan can follow refuses the save, naming the
/// part — never a package with a dangling id. A save that adds no row
/// leaves the same part alone.
#[test]
fn a_part_without_a_readable_root_refuses_the_save() {
    for rels in ["", "<Relationships>", "<Other/>", "<!-- none -->"] {
        let archive = read_docx(&package(&plain_types(), Some(rels))).expect("read");
        write_docx(&archive, &archive.document).expect("a zero-edit save adds no row");
        let err = write_docx(&archive, &with_picture(&archive.document))
            .expect_err("the picture's row has nowhere to go");
        assert!(
            matches!(&err, DocxError::MalformedXml(d) if d.contains(DOC_RELS)),
            "{rels:?}: {err:?}"
        );
    }
}
