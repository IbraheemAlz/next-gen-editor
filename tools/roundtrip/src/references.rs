//! Steps 235 – 239 — what a document's text points at and is pointed at
//! from (issue #866): bookmarks, captions, cross-references and a table of
//! figures, each written as the markup and the real field Word writes.

use super::package_families::extract_part;
use super::{assert_document_xml_well_formed, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{
    BlockPath, Caption, DocumentTree, LogicalPos, PageNumFormat, StoryRef, TocCaptions, TocSwitches,
};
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

fn texts(doc: &DocumentTree) -> Vec<&str> {
    (0..doc.paragraph_count())
        .filter_map(|i| doc.nth_paragraph(i))
        .map(|p| p.text.as_str())
        .collect()
}

/// Step 236 — a caption is Word's `Caption` paragraph with a real `SEQ`
/// field.
///
/// a. The new paragraph is all a caption adds to an opened document, save
///    the number of the caption behind it and the style it needs.
/// b. Read again, both captions count on.
pub(super) fn run_caption_roundtrip() -> Result<()> {
    let label = "شكل";
    let first = "<w:p><w:r><w:t>first</w:t></w:r></w:p>";
    let fixture = package(&format!(
        "{first}<w:p><w:r><w:t xml:space=\"preserve\">{label} </w:t></w:r>\
         <w:fldSimple w:instr=\" SEQ {label} \\* ARABIC \"><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p>",
    ));
    let archive = read_docx(&fixture).context("read the caption fixture")?;
    let source = doc_xml(&fixture)?;
    let caption = Caption {
        label: label.into(),
        text: "الأول".into(),
        format: PageNumFormat::Decimal,
        above: false,
        without_label: false,
    };
    let (doc, _) = archive
        .document
        .insert_caption(&BlockPath::top(0), &caption, true, None)
        .context("a caption")?;
    for saved in [write_docx(&archive, &doc)?, save_docx(&doc)?] {
        let xml = doc_xml(&saved)?;
        let start = xml.find(first).context("the first paragraph")? + first.len();
        let end = start + xml[start..].find("</w:p>").context("the caption")? + "</w:p>".len();
        let new = &xml[start..end];
        for piece in [
            "<w:pStyle w:val=\"Caption\"/>",
            "<w:bidi/>",
            "SEQ شكل \\* ARABIC",
            "الأول",
        ] {
            if !new.contains(piece) {
                bail!("the caption has no `{piece}`:\n{new}");
            }
        }
        let rest = format!("{}{}", &xml[..start], &xml[end..]);
        if rest != source.replace("<w:t>1</w:t>", "<w:t>2</w:t>") {
            bail!("more than the numbers behind the caption changed:\n{rest}");
        }
        let styles = String::from_utf8(extract_part(&saved, "word/styles.xml")?)?;
        if !styles.contains("<w:name w:val=\"caption\"/>") {
            bail!("the style it needs was not saved");
        }

        let again = read_docx(&saved)?.document;
        if texts(&again) != ["first", "شكل 1 الأول", "شكل 2"] {
            bail!("the captions read {:?}", texts(&again));
        }
        if again.renumber_sequences().is_some() {
            bail!("an update would change numbers that are right");
        }
        let (more, _) = again
            .insert_caption(&BlockPath::top(0), &caption, true, None)
            .context("another caption")?;
        if texts(&more) != ["first", "شكل 1 الأول", "شكل 2 الأول", "شكل 3"] {
            bail!("the captions read {:?} after one more", texts(&more));
        }
    }
    println!("[roundtrip] step 236a OK — a caption is its own paragraph and field");
    println!("[roundtrip] step 236b OK — read again, the captions count on");
    Ok(())
}

/// Step 239 — a table of figures is the `TOC` field Word inserts.
///
/// a. Its field code, its entries in Word's style with their link and
///    `PAGEREF`, the captions bookmarked; nothing else moves.
/// b. Read again it is current, and lists a caption added since.
pub(super) fn run_figures_roundtrip() -> Result<()> {
    let caption = |text: &str| {
        format!(
            "<w:p><w:r><w:t xml:space=\"preserve\">Figure </w:t></w:r><w:fldSimple \
             w:instr=\" SEQ Figure \\* ARABIC \"><w:r><w:t>1</w:t></w:r></w:fldSimple><w:r>\
             <w:t xml:space=\"preserve\"> {text}</w:t></w:r></w:p>"
        )
    };
    let intro = "<w:p><w:r><w:t>intro</w:t></w:r></w:p>";
    let fixture = package(&format!("{intro}{}", caption("A chart")));
    let archive = read_docx(&fixture).context("read the captioned fixture")?;
    let figures = TocSwitches::figures(TocCaptions {
        label: "Figure".into(),
        with_number: true,
    });
    let (stub, _) = archive
        .document
        .insert_toc_at(&at(0, 5), &figures)
        .context("a place for it")?;
    let page = |_: usize| Some("1".to_owned());
    let (doc, _) = stub.regenerate_tocs(&page);
    for saved in [write_docx(&archive, &doc)?, save_docx(&doc)?] {
        let xml = doc_xml(&saved)?;
        for piece in [
            r#"TOC \h \z \c "Figure""#,
            r#"<w:pStyle w:val="TableofFigures"/>"#,
            r#"<w:hyperlink w:anchor="_Toc"#,
            r#" w:name="_Toc"#,
            "PAGEREF _Toc",
        ] {
            /* `"` may be written as itself or as its reference. */
            if !xml.replace("&quot;", "\"").contains(piece) {
                bail!("the table of figures has no `{piece}`:\n{xml}");
            }
        }
        if !xml.contains(intro) {
            bail!("the paragraph in front of it was rewritten:\n{xml}");
        }
        let styles = String::from_utf8(extract_part(&saved, "word/styles.xml")?)?;
        if !styles.contains("<w:name w:val=\"table of figures\"/>") {
            bail!("the style it needs was not saved");
        }

        let again = read_docx(&saved)?.document;
        let shown = ["intro", "Figure 1 A chart\t1", "Figure 1 A chart"];
        if texts(&again) != shown {
            bail!("it reads {:?}", texts(&again));
        }
        if again.regenerate_tocs(&page).1 {
            bail!("an update would rewrite a table that is right");
        }
        let more = Caption {
            label: "Figure".into(),
            text: "More".into(),
            format: PageNumFormat::Decimal,
            above: false,
            without_label: false,
        };
        let (more, _) = again
            .insert_caption(&BlockPath::top(2), &more, false, None)
            .context("one more caption")?;
        let (more, changed) = more.regenerate_tocs(&page);
        if !changed || texts(&more)[1..3] != ["Figure 1 A chart\t1", "Figure 2 More\t1"] {
            bail!("updated, it reads {:?}", texts(&more));
        }
    }
    println!("[roundtrip] step 239a OK — a table of figures is Word's TOC field");
    println!("[roundtrip] step 239b OK — read again, it updates from the captions");
    Ok(())
}
