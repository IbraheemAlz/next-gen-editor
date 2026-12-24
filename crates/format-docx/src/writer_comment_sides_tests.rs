//! Issues #1181 / #386 / #1141 / #385 — what a save writes into the parts
//! beside `comments.xml`: whether a comment is resolved, whose reply it is,
//! who wrote it.

use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, LogicalPos};
use std::io::{Cursor, Read, Write};

const CT: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL_2011: &str = "http://schemas.microsoft.com/office/2011/relationships";
const EXTENDED: &str = "word/commentsExtended.xml";
const PEOPLE: &str = "word/people.xml";

/// `(name, relationship type, content type)` of the parts a comment may have.
fn known() -> [(&'static str, String, String); 4] {
    [
        (
            "word/comments.xml",
            format!("{REL}/comments"),
            format!("{CT}.comments+xml"),
        ),
        (
            EXTENDED,
            format!("{REL_2011}/commentsExtended"),
            format!("{CT}.commentsExtended+xml"),
        ),
        (
            "word/commentsIds.xml",
            "http://schemas.microsoft.com/office/2016/09/relationships/commentsIds".into(),
            format!("{CT}.commentsIds+xml"),
        ),
        (
            PEOPLE,
            format!("{REL_2011}/people"),
            format!("{CT}.people+xml"),
        ),
    ]
}

/// A package whose body is one paragraph every comment of `ids` stands on,
/// with `parts` beside it, as Word declares them.
fn package(ids: &[u32], parts: &[(&str, &str)]) -> DocxArchive {
    let [mut types, mut rels, mut starts, mut ends] = [const { String::new() }; 4];
    for (name, rel_type, content_type) in known() {
        if parts.iter().any(|(n, _)| *n == name) {
            types += &format!(r#"<Override PartName="/{name}" ContentType="{content_type}"/>"#);
            let file = name.trim_start_matches("word/");
            rels += &format!(r#"<Relationship Id="x{file}" Type="{rel_type}" Target="{file}"/>"#);
        }
    }
    for id in ids {
        starts += &format!(r#"<w:commentRangeStart w:id="{id}"/>"#);
        ends += &format!(
            r#"<w:commentRangeEnd w:id="{id}"/><w:r><w:commentReference w:id="{id}"/></w:r>"#
        );
    }
    let mut all: Vec<(&str, String)> = vec![
        (
            "[Content_Types].xml",
            format!(
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="{CT}.document.main+xml"/>{types}</Types>"#
            ),
        ),
        ("_rels/.rels", DOT_RELS_XML.into()),
        (
            "word/_rels/document.xml.rels",
            format!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#
            ),
        ),
        (
            "word/document.xml",
            format!(
                r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p>{starts}<w:r><w:t>the text</w:t></w:r>{ends}</w:p><w:sectPr/></w:body></w:document>"#
            ),
        ),
    ];
    all.extend(parts.iter().map(|(n, xml)| (*n, (*xml).to_owned())));
    let mut bytes = Vec::new();
    let mut zip = ZipWriter::new(Cursor::new(&mut bytes));
    for (name, xml) in &all {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(xml.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    read_docx(&bytes).expect("read fixture")
}

/// `<w:comments>` with a comment per entry: its id, the ids of its
/// paragraphs, each of which says that id.
fn comments(of: &[(u32, &[&str])]) -> String {
    let body: String = of
        .iter()
        .map(|(id, paragraphs)| {
            let paragraphs: String = paragraphs
                .iter()
                .map(|p| {
                    format!(
                        r#"<w:p w14:paraId="{p}" w14:textId="77777777"><w:r><w:t>{p}</w:t></w:r></w:p>"#
                    )
                })
                .collect();
            format!(r#"<w:comment w:id="{id}" w:author="A" w:date="2026-01-01T00:00:00Z" w:initials="A">{paragraphs}</w:comment>"#)
        })
        .collect();
    format!(
        r#"<w:comments xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml">{body}</w:comments>"#
    )
}

/// `<w15:commentsEx>` as Word writes it, `rows` in it, and one of a program
/// nobody knows.
fn extended(rows: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
         <w15:commentsEx xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
         xmlns:w15=\"http://schemas.microsoft.com/office/word/2012/wordml\" xmlns:x=\"urn:x\" \
         mc:Ignorable=\"w15 x\">{rows}<x:keep v=\"1\"/></w15:commentsEx>"
    )
}

fn part(bytes: &[u8], name: &str) -> Option<String> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut s = String::new();
    z.by_name(name).ok()?.read_to_string(&mut s).unwrap();
    Some(s)
}

/// Both ways a document is saved, which write the same file.
fn save(archive: &DocxArchive, doc: &DocumentTree) -> Vec<u8> {
    let bytes = write_docx(archive, doc).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    assert_eq!(save_docx(doc).expect("ui save"), bytes, "UI path differs");
    bytes
}

/// `(resolved, parent)` of comment `id`.
fn state(doc: &DocumentTree, id: u32) -> (bool, Option<u32>) {
    let def = &doc.comment_defs[&id];
    (def.resolved, def.parent_id)
}

fn at(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

fn reply(doc: &DocumentTree, to: u32, author: &str) -> (DocumentTree, u32) {
    let date = "2026-12-24T00:00:00Z".to_owned();
    doc.reply_to_comment(to, "answer".into(), author.into(), date)
        .expect("a comment with that id")
}

/// Issue #1181 — "Reopen" of the only resolved comment.
#[test]
fn a_comment_that_was_reopened_is_open_in_the_file() {
    let rows = r#"<w15:commentEx w15:paraId="00000001" w15:done="1"/>"#;
    let archive = package(
        &[0],
        &[
            ("word/comments.xml", &comments(&[(0, &["00000001"])])),
            (EXTENDED, &extended(rows)),
        ],
    );
    assert_eq!(state(&archive.document, 0), (true, None));
    let bytes = save(&archive, &archive.document.set_comment_resolved(0, false));
    assert_eq!(state(&read_docx(&bytes).unwrap().document, 0), (false, None));
    assert_eq!(
        part(&bytes, EXTENDED).unwrap(),
        extended(&rows.replace("done=\"1\"", "done=\"0\"")),
        "one character of the part changes"
    );
}

/// Issue #1181 — a thread whose only reply was deleted.
#[test]
fn the_row_of_the_only_reply_goes_with_it() {
    let parent = r#"<w15:commentEx w15:paraId="00000001" w15:done="0"/>"#;
    let answer =
        r#"<w15:commentEx w15:paraId="00000002" w15:paraIdParent="00000001" w15:done="0"/>"#;
    let archive = package(
        &[0, 1],
        &[
            (
                "word/comments.xml",
                &comments(&[(0, &["00000001"]), (1, &["00000002"])]),
            ),
            (EXTENDED, &extended(&format!("{parent}{answer}"))),
        ],
    );
    assert_eq!(state(&archive.document, 1), (false, Some(0)));
    let bytes = save(&archive, &archive.document.delete_comment(1));
    assert_eq!(part(&bytes, EXTENDED).unwrap(), extended(parent));
}
