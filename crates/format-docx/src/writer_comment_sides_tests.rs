//! Issues #1181 / #386 / #1141 / #385 — what a save writes into the parts
//! beside `comments.xml`: whether a comment is resolved, whose reply it is,
//! who wrote it.

use super::*;
use crate::opc::archive::read_docx;
use std::io::{Cursor, Read, Write};

const CT: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL_2011: &str = "http://schemas.microsoft.com/office/2011/relationships";
pub(super) const EXTENDED: &str = "word/commentsExtended.xml";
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
    package_with_rels(ids, parts, &[])
}

/// [`package`] with the relationships of its parts.
pub(super) fn package_with_rels(
    ids: &[u32],
    parts: &[(&str, &str)],
    of_parts: &[(&str, &str)],
) -> DocxArchive {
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
    all.extend((parts.iter().chain(of_parts)).map(|(n, xml)| (*n, (*xml).to_owned())));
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
pub(super) fn extended(rows: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
         <w15:commentsEx xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
         xmlns:w15=\"http://schemas.microsoft.com/office/word/2012/wordml\" xmlns:x=\"urn:x\" \
         mc:Ignorable=\"w15 x\">{rows}<x:keep v=\"1\"/></w15:commentsEx>"
    )
}

pub(super) fn part(bytes: &[u8], name: &str) -> Option<String> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut s = String::new();
    z.by_name(name).ok()?.read_to_string(&mut s).unwrap();
    Some(s)
}

/// Both ways a document is saved, which write the same file.
pub(super) fn save(archive: &DocxArchive, doc: &DocumentTree) -> Vec<u8> {
    let bytes = write_docx(archive, doc).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    assert_eq!(save_docx(doc).expect("ui save"), bytes, "UI path differs");
    bytes
}

/// `(resolved, parent)` of comment `id`.
pub(super) fn state(doc: &DocumentTree, id: u32) -> (bool, Option<u32>) {
    let def = &doc.comment_defs[&id];
    (def.resolved, def.parent_id)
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
    assert_eq!(
        state(&read_docx(&bytes).unwrap().document, 0),
        (false, None)
    );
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

/// Nothing a save writes for a file that was only opened.
fn assert_untouched(archive: &DocxArchive) {
    let bytes = save(archive, &archive.document);
    for (name, source) in &archive.other_entries {
        let saved = part(&bytes, name).expect("the part is there");
        assert_eq!(saved.as_bytes(), source.as_slice(), "{name}");
    }
}

/// Issue #386 — one of three is resolved: its row changes, in the spelling
/// the file has, and nothing else does.
#[test]
fn only_the_row_of_the_resolved_comment_changes() {
    let rows = concat!(
        r#"<w15:commentEx w15:paraId="00000001" w15:done="0" x:seen="yes"/>"#,
        r#"<w15:commentEx w15:done='0' w15:paraId='00000002'  x:seen="no"></w15:commentEx>"#,
        r#"<w15:commentEx w15:paraId="00000003"/>"#,
    );
    let three = comments(&[(0, &["00000001"]), (1, &["00000002"]), (2, &["00000003"])]);
    let archive = package(
        &[0, 1, 2],
        &[("word/comments.xml", &three), (EXTENDED, &extended(rows))],
    );
    assert_untouched(&archive);
    let two = archive.document.set_comment_resolved(1, true);
    let bytes = save(&archive, &two);
    assert_eq!(
        part(&bytes, EXTENDED).unwrap(),
        extended(&rows.replace("done='0'", "done='1'"))
    );
    assert_eq!(part(&bytes, "word/comments.xml").unwrap(), three);
    assert_eq!(part(&bytes, PEOPLE), None, "nobody new wrote anything");

    let three = save(&archive, &two.set_comment_resolved(2, true));
    let rows = rows
        .replace("done='0'", "done='1'")
        .replace(r#"00000003"/>"#, r#"00000003" w15:done="1"/>"#);
    assert_eq!(part(&three, EXTENDED).unwrap(), extended(&rows));
}

/// Issue #1141 — a row names the LAST paragraph of its comment, and so does
/// the row of an answer to it.
#[test]
fn a_comment_of_several_paragraphs_is_known_by_its_last_one() {
    let two = comments(&[
        (0, &["0000000A", "0000000B"]),
        (1, &["0000000C"]),
        (2, &["0000000D", "0000000E"]),
    ]);
    let rows = concat!(
        r#"<w15:commentEx w15:paraId="0000000B" w15:done="1"/>"#,
        r#"<w15:commentEx w15:paraId="0000000C" w15:paraIdParent="0000000B" w15:done="0"/>"#,
        r#"<w15:commentEx w15:paraId="0000000E" w15:done="0"/>"#,
    );
    let archive = package(
        &[0, 1, 2],
        &[("word/comments.xml", &two), (EXTENDED, &extended(rows))],
    );
    assert_eq!(state(&archive.document, 0), (true, None));
    assert_eq!(state(&archive.document, 1), (false, Some(0)));
    assert_untouched(&archive);

    /* Resolving another one, and an answer to it. */
    let (doc, id) = reply(&archive.document.set_comment_resolved(2, true), 2, "A");
    let bytes = save(&archive, &doc);
    let added =
        r#"<w15:commentEx w15:paraId="00000001" w15:paraIdParent="0000000E" w15:done="0"/>"#;
    let expected = rows.replace(r#"0000000E" w15:done="0"#, r#"0000000E" w15:done="1"#);
    let saved = part(&bytes, EXTENDED).unwrap();
    assert_eq!(
        saved,
        extended(&expected).replace("</w15:commentsEx>", &format!("{added}</w15:commentsEx>"))
    );
    let back = read_docx(&bytes).unwrap().document;
    assert_eq!(state(&back, id), (false, Some(2)));
    assert_eq!(state(&back, 0), (true, None));
    assert_eq!(state(&back, 1), (false, Some(0)));
}

/// A file that names the first paragraph means the comment too.
#[test]
fn a_row_that_names_another_paragraph_of_the_comment_is_read() {
    let rows = concat!(
        r#"<w15:commentEx w15:paraId="0000000A" w15:done="1"/>"#,
        r#"<w15:commentEx w15:paraId="0000000C" w15:paraIdParent="0000000A" w15:done="0"/>"#,
    );
    let archive = package(
        &[0, 1],
        &[
            (
                "word/comments.xml",
                &comments(&[(0, &["0000000A", "0000000B"]), (1, &["0000000C"])]),
            ),
            (EXTENDED, &extended(rows)),
        ],
    );
    assert_eq!(state(&archive.document, 0), (true, None));
    assert_eq!(state(&archive.document, 1), (false, Some(0)));
    assert_untouched(&archive);
    let bytes = save(&archive, &archive.document.set_comment_resolved(0, false));
    let open = rows.replace("done=\"1\"", "done=\"0\"");
    assert_eq!(part(&bytes, EXTENDED).unwrap(), extended(&open));
}

/// Two comments that each answer the other are no thread anybody can show.
#[test]
fn answers_that_go_in_a_circle_are_cut() {
    let rows = concat!(
        r#"<w15:commentEx w15:paraId="00000001" w15:paraIdParent="00000002"/>"#,
        r#"<w15:commentEx w15:paraId="00000002" w15:paraIdParent="00000001"/>"#,
        r#"<w15:commentEx w15:paraId="00000003" w15:paraIdParent="00000003"/>"#,
        r#"<w15:commentEx w15:paraId="00000004" w15:paraIdParent="7FFFFFFF"/>"#,
    );
    let four = comments(&[
        (0, &["00000001"]),
        (1, &["00000002"]),
        (2, &["00000003"]),
        (3, &["00000004"]),
    ]);
    let archive = package(
        &[0, 1, 2, 3],
        &[("word/comments.xml", &four), (EXTENDED, &extended(rows))],
    );
    let parents: Vec<_> = (0..4).map(|id| state(&archive.document, id).1).collect();
    assert_eq!(parents, [None, Some(0), None, None]);
    assert_untouched(&archive);
}

/// Issue #385 — an answer to a comment whose paragraphs have no id (Google
/// Docs, LibreOffice, Word 2010): the last of them gets one.
#[test]
fn an_answer_to_a_comment_without_ids_stays_in_its_thread() {
    let root =
        r#"<w:comments xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#;
    let body = concat!(
        r#"<w:comment w:id="0" w:author="A" w:initials="A"><w:p><w:r><w:t>one</w:t></w:r></w:p><w:p w:rsidR="00AB12CD"><w:r><w:t>two</w:t></w:r></w:p></w:comment>"#,
        r#"<w:comment w:id="1" w:author="A"><w:p><w:r><w:t>other</w:t></w:r></w:p></w:comment>"#,
        "</w:comments>",
    );
    let source = format!("{root}{body}");
    let archive = package(&[0, 1], &[("word/comments.xml", &source)]);
    let (doc, id) = reply(&archive.document, 0, "A");
    let bytes = save(&archive, &doc);
    let back = read_docx(&bytes).unwrap().document;
    assert_eq!(state(&back, id), (false, Some(0)));
    assert_eq!(state(&back, 0), (false, None));

    let saved = part(&bytes, "word/comments.xml").unwrap();
    let known = r#" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="w14">"#;
    let expected = body
        .replace(
            r#"<w:p w:rsidR="00AB12CD">"#,
            r#"<w:p w:rsidR="00AB12CD" w14:paraId="00000001" w14:textId="00000002">"#,
        )
        .replace("</w:comments>", "");
    let expected = format!("{}{expected}", root.replace('>', known));
    assert!(saved.starts_with(&expected), "{saved}\n\n{expected}");
    assert_eq!(
        part(&bytes, EXTENDED)
            .unwrap()
            .matches("<w15:commentEx ")
            .count(),
        2,
        "a row for the comment and one for its answer"
    );
}

/// The ids made here are none the package has, and the root says what they
/// are only once.
#[test]
fn a_new_id_is_not_one_the_file_uses() {
    let source =
        comments(&[(0, &["00000001"]), (1, &["00000003"])]).replace("77777777", "00000002");
    let rows = r#"<w15:commentEx w15:paraId="00000004" w15:done="1"/>"#;
    let archive = package(
        &[0, 1],
        &[("word/comments.xml", &source), (EXTENDED, &extended(rows))],
    );
    let (doc, id) = reply(&archive.document, 1, "A");
    let bytes = save(&archive, &doc);
    let saved = part(&bytes, "word/comments.xml").unwrap();
    assert!(
        saved.contains(r#"w14:paraId="00000005" w14:textId="00000006""#),
        "{saved}"
    );
    assert_eq!(saved.matches("xmlns:w14=").count(), 1);
    assert_eq!(
        state(&read_docx(&bytes).unwrap().document, id),
        (false, Some(1))
    );
}

/// Issue #386 — who writes a comment here is a person of the document, by
/// name alone.
#[test]
fn a_new_author_becomes_a_person_of_the_document() {
    let one = comments(&[(0, &["00000001"])]);
    let people = concat!(
        r#"<w15:people xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml">"#,
        r#"<w15:person w15:author="A"><w15:presenceInfo w15:providerId="None" w15:userId="A"/></w15:person>"#,
        r#"<w15:person w15:author="B &amp; &quot;C&quot;"/></w15:people>"#,
    );
    let archive = package(&[0], &[("word/comments.xml", &one), (PEOPLE, people)]);
    assert_eq!(archive.part_names.people, PEOPLE);
    for known in ["A", "B & \"C\"", ""] {
        let bytes = save(&archive, &reply(&archive.document, 0, known).0);
        assert_eq!(part(&bytes, PEOPLE).unwrap(), people, "{known}");
    }
    let bytes = save(&archive, &reply(&archive.document, 0, "سارة & \"D\"").0);
    let new = r#"<w15:person w15:author="سارة &amp; &quot;D&quot;"/></w15:people>"#;
    assert_eq!(
        part(&bytes, PEOPLE).unwrap(),
        people.replace("</w15:people>", new)
    );

    /* A package without the part gets it, with its relationship and type. */
    let bare = package(&[0], &[("word/comments.xml", &one)]);
    let bytes = save(&bare, &reply(&bare.document, 0, "D").0);
    assert!(
        part(&bytes, PEOPLE)
            .unwrap()
            .contains(r#"<w15:person w15:author="D"/>"#)
    );
    let (_, relation, kind) = &known()[3];
    assert!(
        part(&bytes, "word/_rels/document.xml.rels")
            .unwrap()
            .contains(relation)
    );
    assert!(part(&bytes, "[Content_Types].xml").unwrap().contains(kind));
    assert_eq!(read_docx(&bytes).unwrap().part_names.people, PEOPLE);
    /* Resolving is no writing. */
    let bytes = save(&bare, &bare.document.set_comment_resolved(0, true));
    assert_eq!(part(&bytes, PEOPLE), None);
}

/// A people part that is no XML is not worth a document that cannot be saved.
#[test]
fn a_damaged_people_part_stays_as_it_is() {
    let one = comments(&[(0, &["00000001"])]);
    for damaged in [
        r#"<w15:people xmlns:w15="u"><w15:person w15:author="A"></w15:people>"#,
        r#"<w15:people xmlns:w15="u">&nope;</w15:people>"#,
        "",
    ] {
        let archive = package(&[0], &[("word/comments.xml", &one), (PEOPLE, damaged)]);
        let (doc, id) = reply(&archive.document, 0, "D");
        let bytes = save(&archive, &doc);
        assert_eq!(part(&bytes, PEOPLE).unwrap(), damaged);
        assert_eq!(state(&read_docx(&bytes).unwrap().document, id).1, Some(0));
    }
}

/// Issue #1211 — a comment without a date (a `.doc` of Word 97 has none) says
/// nothing about one.
#[test]
fn a_comment_without_a_date_has_no_date_attribute() {
    let undated = |doc: &DocumentTree, to: u32| {
        let new = doc.reply_to_comment(to, "answer".into(), "A".into(), String::new());
        new.expect("a comment with that id").0
    };
    let archive = package(
        &[0],
        &[("word/comments.xml", &comments(&[(0, &["00000001"])]))],
    );
    let added = undated(&archive.document, 0);
    let mut fresh = added.clone();
    fresh.source_package = None;
    for bytes in [save(&archive, &added), build_minimal_docx(&fresh).unwrap()] {
        let saved = part(&bytes, "word/comments.xml").unwrap();
        assert!(
            saved.contains(r#"<w:comment w:id="1" w:author="A"><w:p "#),
            "{saved}"
        );
        assert!(!saved.contains(r#"w:date="""#), "{saved}");
        let back = read_docx(&bytes).unwrap().document;
        assert_eq!(back.comment_defs[&1].date, "");
        assert_eq!(back.comment_defs[&0].date, "2026-01-01T00:00:00Z");
    }
}
