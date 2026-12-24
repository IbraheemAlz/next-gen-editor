//! Steps 235 – 239 — what a document's text points at and is pointed at
//! from (issue #866): bookmarks, captions, cross-references and a table of
//! figures, each written as the markup and the real field Word writes.

use super::{assert_document_xml_well_formed, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, DocumentTree, LogicalPos, StoryRef};
use format_docx::test_fixtures::package_with_document_xml;
use format_docx::{save_docx, write_docx};

fn package(body: &str) -> Vec<u8> {
    let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let xml =
        format!("<w:document xmlns:w=\"{ns}\"><w:body>{body}<w:sectPr/></w:body></w:document>");
    package_with_document_xml(&xml, &[])
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn doc_xml(bytes: &[u8]) -> Result<String> {
    assert_document_xml_well_formed(bytes)?;
    String::from_utf8(extract_doc_xml(bytes)?).context("utf8 document.xml")
}

/// `saved` is `source` with `added` put in, in this order, and nothing else.
fn only_added(source: &str, saved: &str, added: &[&str]) -> Result<()> {
    let mut rest = saved.to_owned();
    for piece in added {
        let i = rest
            .find(piece)
            .with_context(|| format!("`{piece}` was not written:\n{saved}"))?;
        rest.replace_range(i..i + piece.len(), "");
    }
    if rest != source {
        bail!("more than the reference changed:\n--- expected ---\n{source}\n--- got ---\n{rest}");
    }
    Ok(())
}

/// The text a bookmark marks, once saved and read again.
fn marked(bytes: &[u8], name: &str) -> Result<String> {
    let doc = read_docx(bytes)?.document;
    let (_, b) = doc
        .bookmark(name)
        .with_context(|| format!("no bookmark {name}"))?;
    let p = doc
        .paragraph_at_path(&b.start.path)
        .context("its paragraph")?;
    Ok(p.text[b.start.offset as usize..b.end.offset as usize].to_owned())
}

/// a. A bookmark over a selection is its two elements, with an id no other
///    has; the text around it, an Arabic paragraph included, is untouched.
/// b. Its text edited: the bookmark is still around it.
/// c. Deleted, the document is the one that was opened.
pub(super) fn run_bookmark_roundtrip() -> Result<()> {
    let fixture = package(
        "<w:p><w:bookmarkStart w:id=\"7\" w:name=\"Old\"/><w:r><w:t>see here</w:t></w:r>\
         <w:bookmarkEnd w:id=\"7\"/></w:p>\
         <w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t>الفصل الأول</w:t></w:r></w:p>",
    );
    let archive = read_docx(&fixture).context("read the bookmark fixture")?;
    let source = doc_xml(&fixture)?;
    let doc = &archive.document;
    let name = "الفصل_1";
    let added = doc
        .with_bookmark(&StoryRef::body(), name, &at(1, 0), &at(1, 21))
        .context("a new bookmark is a change")?;
    let start = format!("<w:bookmarkStart w:id=\"8\" w:name=\"{name}\"/>");
    let end = "<w:bookmarkEnd w:id=\"8\"/>";
    let saves = |d: &DocumentTree| -> Result<[Vec<u8>; 2]> {
        Ok([write_docx(&archive, d)?, save_docx(d)?])
    };
    for saved in saves(&added)? {
        only_added(&source, &doc_xml(&saved)?, &[&start, end])?;
        if marked(&saved, name)? != "الفصل الأول" || marked(&saved, "Old")? != "see here"
        {
            bail!("a bookmark marks something else after the save");
        }
    }
    println!("[roundtrip] step 235a OK — a new bookmark is its two elements");

    let edited = added.insert_text(at(1, 0), "هذا ");
    for saved in saves(&edited)? {
        if marked(&saved, name)? != "هذا الفصل الأول" {
            bail!("text typed at the start of a bookmark is not in it");
        }
    }
    println!("[roundtrip] step 235b OK — edited text stays bookmarked");

    let without = added.without_bookmark(name).context("it is there")?;
    for saved in saves(&without)? {
        if doc_xml(&saved)? != source {
            bail!("deleting the bookmark left something behind");
        }
    }
    println!("[roundtrip] step 235c OK — a deleted bookmark leaves nothing");
    Ok(())
}
