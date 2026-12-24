//! Step 317 — issues #1050 / #1051: Insert > Page Numbers and what other
//! programs write for a page number.
//!
//! A number goes into one header or footer part and nowhere else; a field
//! without a stored result is saved as it came.

use super::{assert_document_xml_well_formed, read_docx, zip_entries};
use anyhow::{Context, Result, ensure};
use engine::DocumentTree;
use engine::page_numbers::{NewPageNumber, NumberPlace};
use format_docx::test_fixtures;
use std::collections::BTreeMap;

type Parts = BTreeMap<String, Vec<u8>>;

const FOOTER: &str = "word/footer1.xml";

/// Word for the web's own footer: the field has no result.
const WEB_FOOTER: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
    r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r>"#,
    r#"<w:r><w:instrText xml:space="preserve">PAGE</w:instrText></w:r>"#,
    r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r>"#,
    r#"<w:r><w:fldChar w:fldCharType="end"/></w:r></w:p></w:ftr>"#,
);

fn save(archive: &format_docx::DocxArchive, doc: &DocumentTree) -> Result<Parts> {
    let bytes = format_docx::write_docx(archive, doc).context("step 317: write")?;
    assert_document_xml_well_formed(&bytes)?;
    Ok(zip_entries(&bytes)?.into_iter().collect())
}

fn changed(a: &Parts, b: &Parts) -> Vec<String> {
    let names: std::collections::BTreeSet<_> = a.keys().chain(b.keys()).collect();
    names
        .into_iter()
        .filter(|n| a.get(*n) != b.get(*n))
        .cloned()
        .collect()
}

pub(crate) fn run_page_numbers_roundtrip() -> Result<()> {
    let plain = test_fixtures::part_scoped_media_docx(b"body", b"header");
    let mut parts: Parts = zip_entries(&plain)?.into_iter().collect();
    parts.insert(FOOTER.to_owned(), WEB_FOOTER.as_bytes().to_vec());
    let entries = parts.iter().map(|(n, b)| (n.as_str(), b.as_slice()));
    let bytes = test_fixtures::zip_entries(entries.collect());
    let archive = read_docx(&bytes).context("step 317: read")?;
    let doc = &archive.document;
    ensure!(
        doc.has_page_numbers_in(&doc.effective_sections()),
        "step 317: a number without a stored result is none"
    );
    let same = save(&archive, doc)?;
    ensure!(
        changed(&parts, &same).is_empty(),
        "step 317: a save without an edit changed {:?}",
        changed(&parts, &same)
    );

    /* Another place replaces it; the header keeps its picture. */
    let mut new = NewPageNumber {
        header: false,
        place: NumberPlace::Right,
        with_count: true,
        role: engine::HeaderFooterRole::Default,
        rtl: false,
    };
    let moved = doc
        .try_insert_page_numbers(&new, None, None)
        .context("step 317: the footer has another number now")?;
    let after = save(&archive, &moved)?;
    let names = changed(&parts, &after);
    let allowed = [
        FOOTER,
        "[Content_Types].xml",
        "word/_rels/document.xml.rels",
        "word/styles.xml",
    ];
    ensure!(
        names.iter().all(|n| allowed.contains(&n.as_str())),
        "step 317: a page number in the footer changed {names:?}"
    );
    let footer = String::from_utf8(after[FOOTER].clone())?;
    ensure!(
        footer.matches("PAGE").count() == 2 && footer.contains(">NUMPAGES<"),
        "step 317: one number with the page count, got {footer}"
    );

    /* It reads back as the same number, and comes out again. */
    let entries = after.iter().map(|(n, b)| (n.as_str(), b.as_slice()));
    let back = read_docx(&test_fixtures::zip_entries(entries.collect()))?.document;
    ensure!(
        back.try_insert_page_numbers(&new, None, None).is_none(),
        "step 317: the saved number is another one"
    );
    new.header = true;
    let both = moved
        .try_insert_page_numbers(&new, None, None)
        .context("step 317: the header has none yet")?;
    let none = both
        .try_remove_page_numbers(None, None)
        .context("step 317: two numbers to remove")?;
    ensure!(!none.has_page_numbers_in(&none.effective_sections()));
    const HEADER: &str = "word/header1.xml";
    let content = |part: &[u8]| -> String {
        let xml = String::from_utf8_lossy(part);
        xml.split_once("<w:p>")
            .map_or("", |(_, rest)| rest)
            .to_owned()
    };
    let header = save(&archive, &none)?;
    let (header, own) = (content(&header[HEADER]), content(&parts[HEADER]));
    ensure!(
        header == own,
        "step 317: the header changed from {own} to {header}"
    );
    println!(
        "[roundtrip] step 317 OK — a page number changes its own part only, and comes out again"
    );
    Ok(())
}
