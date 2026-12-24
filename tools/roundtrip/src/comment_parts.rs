//! Step 330 — issues #1180 / #1181 / #386 / #1141 / #385: what a save does to
//! `comments.xml` and the parts beside it; #264: and to a header, a footer and
//! the notes when they hold comments.

use super::comments::save_both;
use super::{BARE_SECT_PR, entry_bytes, package_document_xml_with_parts, read_docx};
use anyhow::{Context, Result, ensure};
use engine::{DocumentTree, LogicalPos};
use format_docx::DocxArchive;
use format_docx::test_fixtures::{STORY_COMMENTS, story_comments_docx};

const COMMENTS: &str = "word/comments.xml";
const EXTENDED: &str = "word/commentsExtended.xml";
const IDS: &str = "word/commentsIds.xml";
const PEOPLE: &str = "word/people.xml";

/// Comment 0 has two paragraphs, 1 is an answer to it, 2 comes from a program
/// that writes no paragraph ids.
const THREE: &str = concat!(
    r#"<w:comment w:id="0" w:author="Ann" w:date="2026-01-01T09:00:00Z" w:initials="A"><w:p w14:paraId="61B76416" w14:textId="77777777"><w:r><w:t>First.</w:t></w:r></w:p>"#,
    r#"<w:p w14:paraId="7AD47A87" w14:textId="77777777"><w:r><w:t xml:space="preserve">Second </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>paragrahp</w:t></w:r><w:r><w:t>.</w:t></w:r></w:p></w:comment>"#,
    r#"<w:comment w:id="1" w:author="Bob" w:date="2026-01-02T09:00:00Z" w:initials="B"><w:p w14:paraId="16EE0D41" w14:textId="77777777"><w:r><w:t>موافق</w:t></w:r></w:p></w:comment>"#,
    r#"<w:comment w:id="2" w:author="Bob" w:date="2026-01-03T09:00:00Z"><w:p w:rsidR="00AB12CD"><w:r><w:t>No id</w:t></w:r></w:p></w:comment>"#,
);
/// Rows with an attribute of another program and a spelling of their own.
const ROWS: &str = concat!(
    r#"<w15:commentEx w15:paraId="7AD47A87" w15:done="1" x:seen="2"/>"#,
    r#"<w15:commentEx  w15:done='0' w15:paraIdParent='7AD47A87' w15:paraId='16EE0D41'></w15:commentEx>"#,
);
const DURABLE: &str = r#"<w16cid:commentsIds xmlns:w16cid="http://schemas.microsoft.com/office/word/2016/wordml/cid"><w16cid:commentId w16cid:paraId="7AD47A87" w16cid:durableId="11111111"/><w16cid:commentId w16cid:paraId="16EE0D41" w16cid:durableId="22222222"/></w16cid:commentsIds>"#;
const PERSON: &str = r#"<w15:people xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml"><w15:person w15:author="Ann"><w15:presenceInfo w15:providerId="None" w15:userId="Ann"/></w15:person></w15:people>"#;

fn comments_xml(body: &str) -> String {
    format!(
        r#"<w:comments xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" mc:Ignorable="w14">{body}</w:comments>"#
    )
}

fn extended_xml(rows: &str) -> String {
    format!(
        r#"<w15:commentsEx xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml" xmlns:x="urn:x">{rows}</w15:commentsEx>"#
    )
}

fn fixture() -> Vec<u8> {
    let anchored = |id: u32| {
        format!(
            r#"<w:p><w:commentRangeStart w:id="{id}"/><w:r><w:t>text {id}</w:t></w:r><w:commentRangeEnd w:id="{id}"/><w:r><w:commentReference w:id="{id}"/></w:r></w:p>"#
        )
    };
    let body: String = (0..3).map(anchored).collect();
    let document = format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}{BARE_SECT_PR}</w:body></w:document>"#
    );
    const TYPES: [(&str, &str); 4] = [
        (
            "comments",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments",
        ),
        (
            "commentsExtended",
            "http://schemas.microsoft.com/office/2011/relationships/commentsExtended",
        ),
        (
            "commentsIds",
            "http://schemas.microsoft.com/office/2016/09/relationships/commentsIds",
        ),
        (
            "people",
            "http://schemas.microsoft.com/office/2011/relationships/people",
        ),
    ];
    let row = |(n, (part, kind)): (usize, &(&str, &str))| {
        format!(r#"<Relationship Id="rId{n}" Type="{kind}" Target="{part}.xml"/>"#)
    };
    let rows: String = TYPES.iter().enumerate().map(row).collect();
    let rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rows}</Relationships>"#
    );
    package_document_xml_with_parts(
        &document,
        &rels,
        &[
            (COMMENTS, &comments_xml(THREE)),
            (EXTENDED, &extended_xml(ROWS)),
            (IDS, DURABLE),
            (PEOPLE, PERSON),
        ],
    )
}

/// The save of `doc` has these parts, and every other one as it was. Returns
/// what a reader finds.
fn expect(
    what: &str,
    archive: &DocxArchive,
    doc: &DocumentTree,
    changed: &[(&str, String)],
) -> Result<DocumentTree> {
    let back = read_docx(&save_both(archive, doc)?).with_context(|| format!("{what}: reopen"))?;
    for (name, source) in &archive.other_entries {
        let saved = entry_bytes(&back, name).with_context(|| format!("{what}: {name} is gone"))?;
        let expected = (changed.iter().find(|(n, _)| n == name))
            .map_or(source.as_slice(), |(_, xml)| xml.as_bytes());
        ensure!(
            saved == expected,
            "{what}: {name} reads\n{}\ninstead of\n{}",
            String::from_utf8_lossy(saved),
            String::from_utf8_lossy(expected)
        );
    }
    Ok(back.document)
}

fn state(doc: &DocumentTree, id: u32) -> Option<(bool, Option<u32>)> {
    doc.comment_defs.get(&id).map(|d| (d.resolved, d.parent_id))
}

/// a. Untouched: every part byte for byte. The rows name the LAST paragraph of
///    a comment.
/// b. One of three reopened, or resolved: its row alone changes, one attribute.
/// c. A word of the second paragraph corrected: that word changes.
/// d. An answer to a comment without paragraph ids by somebody new: the
///    thread, its state and the person are there after reopening.
/// e. Comments in a header, a footer, notes and text boxes: untouched, byte
///    for byte; one deleted, its marks are gone from its part, its text stays.
pub(super) fn run_comment_parts_roundtrip() -> Result<()> {
    let archive = read_docx(&fixture()).context("step 330: read")?;
    let doc = &archive.document;
    expect("step 330a", &archive, doc, &[])?;
    ensure!(
        [0, 1, 2].map(|id| state(doc, id))
            == [
                Some((true, None)),
                Some((false, Some(0))),
                Some((false, None))
            ],
        "step 330a: the threads read otherwise"
    );
    println!("[roundtrip] step 330a OK — threads by the last paragraph, every comment part kept");

    let reopened = doc.set_comment_resolved(0, false);
    let rows = ROWS.replace(r#"done="1""#, r#"done="0""#);
    let back = expect(
        "step 330b",
        &archive,
        &reopened,
        &[(EXTENDED, extended_xml(&rows))],
    )?;
    ensure!(
        state(&back, 0) == Some((false, None)),
        "step 330b: still resolved"
    );
    println!("[roundtrip] step 330b OK — a comment reopened changes one attribute of its row");

    let words = doc
        .edit_comment(0, "First.\nSecond paragraph.")
        .context("step 330c: another text")?;
    let fixed = comments_xml(&THREE.replace("paragrahp", "paragraph"));
    let back = expect("step 330c", &archive, &words, &[(COMMENTS, fixed)])?;
    ensure!(
        back.comment_defs[&0].paragraphs == ["First.", "Second paragraph."],
        "step 330c: the text reads otherwise"
    );
    println!("[roundtrip] step 330c OK — a corrected word of a comment is all that changes");

    let (answered, id) = doc
        .reply_to_comment(2, "ok".into(), "سارة".into(), "2026-12-24T00:00:00Z".into())
        .context("step 330d: a reply")?;
    let back = read_docx(&save_both(&archive, &answered)?).context("step 330d: reopen")?;
    ensure!(
        state(&back.document, id) == Some((false, Some(2)))
            && state(&back.document, 1) == Some((false, Some(0))),
        "step 330d: the threads changed"
    );
    let text = |name: &str| {
        let bytes = entry_bytes(&back, name).with_context(|| format!("step 330d: {name}"));
        bytes.map(|b| String::from_utf8_lossy(b).into_owned())
    };
    let named = THREE.replace(
        r#"<w:p w:rsidR="00AB12CD">"#,
        r#"<w:p w:rsidR="00AB12CD" w14:paraId="00000001" w14:textId="00000002">"#,
    );
    let source = comments_xml(&named);
    ensure!(
        text(COMMENTS)?.starts_with(source.trim_end_matches("</w:comments>")),
        "step 330d: more than an id was added to the comments that were there"
    );
    ensure!(text(EXTENDED)?.contains(ROWS), "step 330d: a row changed");
    let person = PERSON.replace(
        "</w15:people>",
        r#"<w15:person w15:author="سارة"/></w15:people>"#,
    );
    ensure!(text(PEOPLE)? == person, "step 330d: people.xml");
    println!("[roundtrip] step 330d OK — an answer to a comment without ids keeps its thread");
    run_story_comments()
}

fn run_story_comments() -> Result<()> {
    let archive = read_docx(&story_comments_docx()).context("step 330e: read")?;
    let doc = &archive.document;
    let same = expect("step 330e", &archive, doc, &[])?;
    let marked = |doc: &DocumentTree, id: u32| {
        let (story, start, end) = doc.comment_place(id)?;
        let tree = if story.is_body() {
            doc.clone()
        } else {
            doc.story_tree(&story)?
        };
        Some(tree.text_range(start, end))
    };
    for (id, words) in STORY_COMMENTS {
        let found = marked(&same, id);
        ensure!(
            found.as_deref() == Some(words),
            "step 330e: comment {id} is on {found:?}, not on {words:?}"
        );
    }

    let (story, start, _) = doc.comment_place(1).context("step 330e: its place")?;
    let header = doc.story_tree(&story).context("step 330e: the header")?;
    let typed = header.insert_text(LogicalPos::new(start.path, 0), "see ");
    let edited = doc.with_story_edit(&story, &typed);
    let edited = edited.context("step 330e: an edit")?.delete_comment(8);
    let saved = read_docx(&save_both(&archive, &edited)?).context("step 330e: reopen")?;
    for (id, words) in STORY_COMMENTS {
        let expected = (id != 8).then_some(words);
        let found = marked(&saved.document, id);
        ensure!(
            found.as_deref() == expected,
            "step 330e: comment {id} is on {found:?} after the edit, not on {expected:?}"
        );
    }
    let part = entry_bytes(&saved, "word/header1.xml").context("step 330e: the header")?;
    let part = String::from_utf8_lossy(part);
    ensure!(
        !part.contains(r#"w:id="8""#) && part.contains(">cell<"),
        "step 330e: the deleted comment's marks are still there, or its text is not"
    );
    println!("[roundtrip] step 330e OK — comments of headers, footers, notes and text boxes stay");
    Ok(())
}
