//! Steps 230 – 233 (issue #865) — page borders, line numbers and drop caps
//! set from the editor: only the `<w:sectPr>` (or the one paragraph) they are
//! for is written, with what the file said about distances, and taking them
//! away takes the element away.

use super::page_setup::{doc_xml, only_the_section_changed, start};
use super::read_docx;
use anyhow::{Context, Result, bail};
use engine::{
    BlockPath, BorderSides, BorderStyle, DropCap, DropCapKind, DropCapSettings, DropCapSize,
    LineNumberRestart, LineNumberingPatch, LogicalPos, PageBorderScope, PageBordersPatch,
};
use format_docx::test_fixtures::{line_numbers_docx, package_with_sect_extra, page_borders_docx};
use format_docx::write_docx;

/// The start of the fixtures' section, which no change of its decoration
/// touches.
const A4: &str = "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
     <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
     w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/>";

fn sides(sides: BorderSides) -> PageBordersPatch {
    PageBordersPatch {
        sides: Some(sides),
        ..Default::default()
    }
}

/// a. A box on the first page of a two-section document: Word's 1 pt line
///    24 pt from the page's edge, on the first section only; the second
///    section keeps its bytes.
/// b. A file's own border, dashed on three sides: its colour, width and
///    distance stay.
/// c. Removed: `<w:pgBorders>` goes and nothing else.
pub(super) fn run_page_borders_roundtrip() -> Result<()> {
    let two = package_with_sect_extra(
        "<w:p><w:pPr><w:sectPr w:rsidR=\"00A1B2C3\"><w:pgSz w:w=\"12240\" w:h=\"15840\"/>\
         </w:sectPr></w:pPr><w:r><w:t>One</w:t></w:r></w:p>\
         <w:p><w:r><w:t>Two</w:t></w:r></w:p>",
        "<w:cols w:space=\"708\"/><w:docGrid w:linePitch=\"360\"/>",
    );
    let archive = read_docx(&two).context("read two sections")?;
    let source = doc_xml(&two)?;
    let edited = archive
        .document
        .try_set_page_borders_at(
            &start(),
            &sides(BorderSides::ALL),
            PageBorderScope::FirstPage,
        )
        .context("a box is a change")?;
    let saved = write_docx(&archive, &edited).context("write the box")?;
    let xml = doc_xml(&saved)?;
    let edge = |e: &str| format!("<w:{e} w:val=\"single\" w:sz=\"8\" w:space=\"24\"/>");
    let want = format!(
        "<w:pgBorders w:display=\"firstPage\" w:offsetFrom=\"page\">{}{}{}{}</w:pgBorders>",
        edge("top"),
        edge("left"),
        edge("bottom"),
        edge("right")
    );
    if xml.matches("<w:pgBorders").count() != 1 || !xml.contains(&want) {
        bail!("the box:\n--- expected ---\n{want}\n--- got ---\n{xml}");
    }
    let last = &source[source.rfind("<w:sectPr").context("the last section")?..];
    if !xml.ends_with(last) {
        bail!("the section without a border was rewritten:\n{xml}");
    }
    let back = read_docx(&saved).context("reread the box")?;
    if back.document.effective_sections()[0].page_borders
        != edited.effective_sections()[0].page_borders
    {
        bail!("the box changed on the way");
    }
    println!("[roundtrip] step 230a OK — a first-page box; the other section keeps its bytes");

    let fixture = page_borders_docx();
    let archive = read_docx(&fixture).context("read page borders")?;
    let source = doc_xml(&fixture)?;
    let dashed = PageBordersPatch {
        style: Some(BorderStyle::Dashed),
        ..sides(BorderSides {
            right: false,
            ..BorderSides::ALL
        })
    };
    let edited = archive
        .document
        .try_set_page_borders_at(&start(), &dashed, PageBorderScope::Document)
        .context("dashed is a change")?;
    let edge = |e: &str| {
        format!("<w:{e} w:val=\"dashed\" w:sz=\"24\" w:space=\"24\" w:color=\"1F3864\"/>")
    };
    only_the_section_changed(
        &source,
        &write_docx(&archive, &edited)?,
        &format!(
            "{A4}<w:pgBorders w:offsetFrom=\"page\">{}{}{}</w:pgBorders></w:sectPr>",
            edge("top"),
            edge("left"),
            edge("bottom")
        ),
        "three dashed sides",
    )?;
    println!("[roundtrip] step 230b OK — a file's border keeps its colour, width and distance");

    let none = sides(BorderSides::default());
    let removed = edited
        .try_set_page_borders_at(&start(), &none, PageBorderScope::Document)
        .context("removing is a change")?;
    only_the_section_changed(
        &source,
        &write_docx(&archive, &removed)?,
        &format!("{A4}</w:sectPr>"),
        "no page border",
    )?;
    if removed
        .try_set_page_borders_at(&start(), &none, PageBorderScope::Document)
        .is_some()
    {
        bail!("removing a border that is not there is a change");
    }
    println!("[roundtrip] step 230c OK — removing the border removes the element");
    Ok(())
}

/// Every fifth line from 10, one count to the end, a quarter inch from the
/// text (`w:start` is one below the first number); then none.
pub(super) fn run_line_numbers_roundtrip() -> Result<()> {
    let fixture = package_with_sect_extra("<w:p><w:r><w:t>One</w:t></w:r></w:p>", "");
    let archive = read_docx(&fixture).context("read the plain document")?;
    let source = doc_xml(&fixture)?;
    let edited = archive
        .document
        .try_set_line_numbering_at(
            &start(),
            Some(LineNumberingPatch {
                restart: Some(LineNumberRestart::Continuous),
                count_by: Some(5),
                start_at: Some(10),
                distance_pt: Some(18.0),
            }),
        )
        .context("numbers are a change")?;
    let saved = write_docx(&archive, &edited)?;
    only_the_section_changed(
        &source,
        &saved,
        &format!(
            "{A4}<w:lnNumType w:countBy=\"5\" w:start=\"9\" w:distance=\"360\" \
             w:restart=\"continuous\"/></w:sectPr>"
        ),
        "line numbers",
    )?;
    let back = read_docx(&saved).context("reread the numbers")?;
    if back.document.body_section.line_numbering != edited.body_section.line_numbering {
        bail!("the numbering changed on the way");
    }
    let off = edited
        .try_set_line_numbering_at(&start(), None)
        .context("none is a change")?;
    if doc_xml(&write_docx(&archive, &off)?)? != source {
        bail!("no numbers: not the document it was");
    }
    println!("[roundtrip] step 231 OK — line numbers saved, re-read and taken away");
    Ok(())
}

/// "Suppress for Current Paragraph": the element goes into that paragraph's
/// `<w:pPr>` in schema order, a paragraph whose style suppresses gets
/// `w:val="0"` to be counted again, and each way back is the source bytes.
pub(super) fn run_suppressed_lines_roundtrip() -> Result<()> {
    let at = |block: u32| LogicalPos {
        path: BlockPath::top(block),
        offset: 0,
    };
    let plain = package_with_sect_extra(
        "<w:p><w:pPr><w:keepNext/><w:jc w:val=\"center\"/></w:pPr><w:r><w:t>One</w:t></w:r></w:p>\
         <w:p><w:r><w:t>Two</w:t></w:r></w:p>",
        "",
    );
    for (what, docx, block, suppress, from, to) in [
        (
            "a paragraph",
            plain,
            0,
            true,
            "<w:keepNext/><w:jc",
            "<w:keepNext/><w:suppressLineNumbers/><w:jc",
        ),
        (
            "a paragraph its style suppresses",
            line_numbers_docx(),
            5,
            false,
            "<w:pStyle w:val=\"NoNumbersChild\"/></w:pPr>",
            "<w:pStyle w:val=\"NoNumbersChild\"/><w:suppressLineNumbers w:val=\"0\"/></w:pPr>",
        ),
    ] {
        let archive = read_docx(&docx).context(what)?;
        let source = doc_xml(&docx)?;
        let edited = archive
            .document
            .try_suppress_line_numbers(at(block), at(block), suppress)
            .with_context(|| format!("{what}: not a change"))?;
        let xml = doc_xml(&write_docx(&archive, &edited)?)?;
        let want = source.replacen(from, to, 1);
        if want == source || xml != want {
            bail!("{what}:\n--- expected ---\n{want}\n--- got ---\n{xml}");
        }
        let back = edited
            .try_suppress_line_numbers(at(block), at(block), !suppress)
            .with_context(|| format!("{what}: the way back is a change"))?;
        if doc_xml(&write_docx(&archive, &back)?)? != source {
            bail!("{what}: the way back is not the source");
        }
    }
    println!("[roundtrip] step 232 OK — suppressed lines: one element in one paragraph");
    Ok(())
}

/// A drop cap in the second of three paragraphs: a framed paragraph with the
/// letter right in front of the text, as Word writes one; its neighbours keep
/// their bytes, and None writes the document it was, also after a save.
pub(super) fn run_drop_cap_roundtrip() -> Result<()> {
    let run =
        |rpr: &str, text: &str| format!("<w:r>{rpr}<w:t xml:space=\"preserve\">{text}</w:t></w:r>");
    let bold = "<w:rPr><w:b/><w:sz w:val=\"24\"/></w:rPr>";
    let around = ["One", "Three"].map(|t| {
        format!(
            "<w:p w:rsidR=\"00A1B2C3\"><w:pPr><w:keepNext/></w:pPr>{}</w:p>",
            run("", t)
        )
    });
    let text = format!(
        "<w:p><w:pPr><w:jc w:val=\"both\"/></w:pPr>{}{}</w:p>",
        run(bold, "Two"),
        run("", " goes on.")
    );
    let body = format!("{}{text}{}", around[0], around[1]);
    let fixture = package_with_sect_extra(&body, "");
    let archive = read_docx(&fixture).context("read three paragraphs")?;
    let source = doc_xml(&fixture)?;
    let at = BlockPath::top(1);
    let site = archive.document.drop_cap_site(&at).context("a letter")?;
    let want = DropCapSettings {
        cap: DropCap {
            kind: DropCapKind::Drop,
            lines: 3,
            h_space_pt: 5.0,
        },
        font: Default::default(),
    };
    let size = DropCapSize {
        height_twips: 828,
        half_points: 107,
        lowered: 3,
    };
    let edited = archive
        .document
        .try_set_drop_cap(&site, Some(&want), |_, _| size)
        .context("a drop cap is a change")?;
    let saved = write_docx(&archive, &edited)?;
    let xml = doc_xml(&saved)?;
    let cap = format!(
        "<w:p><w:pPr><w:keepNext/><w:framePr w:dropCap=\"drop\" w:lines=\"3\" w:hSpace=\"100\" \
         w:wrap=\"around\" w:vAnchor=\"text\" w:hAnchor=\"text\"/>\
         <w:spacing w:after=\"0\" w:line=\"828\" w:lineRule=\"exact\"/><w:jc w:val=\"both\"/>\
         <w:textAlignment w:val=\"baseline\"/></w:pPr>{}</w:p>",
        run(
            "<w:rPr><w:b/><w:position w:val=\"-3\"/><w:sz w:val=\"107\"/><w:szCs w:val=\"107\"/></w:rPr>",
            "T"
        )
    );
    let want_xml = source.replacen(&text, &format!("{cap}{}", text.replacen("Two", "wo", 1)), 1);
    if xml != want_xml {
        bail!("the drop cap:\n--- expected ---\n{want_xml}\n--- got ---\n{xml}");
    }
    let back = read_docx(&saved).context("reread the drop cap")?;
    let there = back.document.drop_cap_site(&at).context("reread")?;
    if there.current.as_ref() != Some(&want) || back.document.drop_cap_size(&there) != Some(size) {
        bail!("the drop cap changed on the way: {there:?}");
    }
    for (what, archive, doc) in [
        ("in the same session", &archive, &edited),
        ("after a save", &back, &back.document),
    ] {
        let site = doc.drop_cap_site(&at).context(what)?;
        let none = doc
            .try_set_drop_cap(&site, None, |_, _| size)
            .with_context(|| format!("none {what} is a change"))?;
        let xml = doc_xml(&write_docx(archive, &none)?)?;
        if xml != source {
            bail!("none {what}:\n--- expected ---\n{source}\n--- got ---\n{xml}");
        }
    }
    println!("[roundtrip] step 233 OK — a drop cap: one framed paragraph, and none again");
    Ok(())
}
