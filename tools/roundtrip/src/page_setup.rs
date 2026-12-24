//! Steps 100 – 102, 251 and 324 — page setup that a saved file must keep: the
//! binding gutter (issue #610, `format_docx::test_fixtures::gutter_docx`,
//! committed as `gutter_mirrored.docx`), columns of their own widths with the
//! line between and the section direction set from the editor (issue #705), a
//! column count no Word document can hold (issue #729), everything Page
//! Setup changes in one visit (issue #874), and a page's vertical alignment
//! (issue #1080).

use super::{assert_document_xml_well_formed, entry_bytes, extract_doc_xml, read_docx};
use anyhow::{Context, Result, anyhow, bail};
use engine::{
    BlockPath, ColumnDef, ColumnSpec, DocumentTree, LogicalPos, PageMargins, PageSetupChange,
    PageVAlign, PaperSize,
};
use format_docx::test_fixtures::{
    GUTTER_TEXTS, gutter_docx, package_with_sect_extra, page_margins_docx,
};
use format_docx::{save_docx, write_docx};

pub(super) fn start() -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(0),
        offset: 0,
    }
}

pub(super) fn doc_xml(bytes: &[u8]) -> Result<String> {
    String::from_utf8(extract_doc_xml(bytes)?).context("utf8 document.xml")
}

/// `xml` cut around its (only) `<w:sectPr>`: `(before, sectPr, after)`.
fn cut_sect_pr(xml: &str) -> Result<(&str, &str, &str)> {
    let from = xml.find("<w:sectPr").context("a sectPr")?;
    let close = "</w:sectPr>";
    let to = from + xml[from..].find(close).context("its end")? + close.len();
    Ok((&xml[..from], &xml[from..to], &xml[to..]))
}

/// `saved` equals `source` outside its `<w:sectPr>`, which must be `want`.
pub(super) fn only_the_section_changed(
    source: &str,
    saved: &[u8],
    want: &str,
    what: &str,
) -> Result<()> {
    assert_document_xml_well_formed(saved).with_context(|| what.to_string())?;
    let saved = doc_xml(saved)?;
    let ((a, _, b), (c, got, d)) = (cut_sect_pr(source)?, cut_sect_pr(&saved)?);
    if a != c || b != d {
        bail!("{what}: bytes outside the <w:sectPr> changed:\n{saved}");
    }
    if got != want {
        bail!("{what}:\n--- expected ---\n{want}\n--- got ---\n{got}");
    }
    Ok(())
}

/// a. `w:gutter` is read beside the margins and the text area is narrower
///    by it; the zero-edit save is byte-identical (both save paths).
/// b. New margins: the new `<w:pgMar>` still says the gutter (it used to be
///    dropped with the first margin edited), the rest of the section keeps
///    its bytes (#102) and nothing else in the package changes.
pub(super) fn run_gutter_roundtrip() -> Result<()> {
    let fixture = gutter_docx(true, false);
    let archive = read_docx(&fixture).context("read gutter fixture")?;
    let doc = &archive.document;
    let geometry = doc.body_section.geometry;
    let page = doc.effective_sections()[0].page_geometry();
    if geometry.gutter != 36.0 || geometry.margin_left != 72.0 || page.margin_left != 108.0 {
        bail!("gutter not read: {geometry:?} / {page:?}");
    }
    let source = doc_xml(&fixture)?;
    for (path, saved) in [
        ("write_docx", write_docx(&archive, doc)?),
        ("save_docx", save_docx(doc)?),
    ] {
        if doc_xml(&saved)? != source {
            bail!("{path}: the untouched gutter document drifted");
        }
    }
    println!("[roundtrip] step 100a OK — gutter read; zero-edit save byte-identical");

    let edited = doc.set_section_margins_at(start(), 72.0, 54.0, 72.0, 54.0);
    let saved = write_docx(&archive, &edited).context("write new margins")?;
    only_the_section_changed(
        &source,
        &saved,
        "<w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1080\" w:bottom=\"1440\" w:left=\"1080\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"720\"/>\
         <w:cols w:space=\"720\"/><w:docGrid w:linePitch=\"360\"/></w:sectPr>",
        "new margins",
    )?;
    let back = read_docx(&saved).context("reread new margins")?;
    if back.document.body_section.geometry != edited.body_section.geometry {
        bail!("the margins or the gutter changed on the way");
    }
    if entry_bytes(&back, "word/settings.xml") != entry_bytes(&archive, "word/settings.xml") {
        bail!("settings.xml changed with the margins");
    }
    println!("[roundtrip] step 100b OK — new margins keep the gutter");
    Ok(())
}

/// a. Word's "Left" preset with the line between, in a right-to-left
///    section: `<w:cols>` with one `<w:col>` per column adding up to the
///    text width, `<w:bidi/>`; the re-read has the same columns.
/// b. The same columns set again are no change: nothing to save.
/// c. Back to two equal columns: no `<w:col>` is left behind, the line and
///    the direction stay.
pub(super) fn run_section_columns_roundtrip() -> Result<()> {
    let fixture = gutter_docx(true, false);
    let archive = read_docx(&fixture).context("read gutter fixture")?;
    let source = doc_xml(&fixture)?;
    /* 6 in of text between the margins and the gutter. */
    let left_preset = || {
        let col = |width_pt, space_pt| ColumnDef { width_pt, space_pt };
        ColumnSpec::uneven(vec![col(120.0, 36.0), col(276.0, 0.0)], 36.0)
    };
    let edited = archive
        .document
        .try_set_section_columns_at(start(), left_preset(), Some(true))
        .context("the Left preset is a change")?
        .try_set_section_direction_at(start(), true)
        .context("the direction is a change")?;
    let saved = write_docx(&archive, &edited).context("write the Left preset")?;
    let pages = "<w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"720\"/>";
    only_the_section_changed(
        &source,
        &saved,
        &format!(
            "{pages}<w:cols w:num=\"2\" w:sep=\"1\" w:space=\"720\" w:equalWidth=\"0\">\
             <w:col w:w=\"2400\" w:space=\"720\"/><w:col w:w=\"5520\"/></w:cols>\
             <w:bidi/><w:docGrid w:linePitch=\"360\"/></w:sectPr>"
        ),
        "the Left preset",
    )?;
    let back = read_docx(&saved).context("reread the Left preset")?;
    if back.document.body_section.columns != edited.body_section.columns
        || !back.document.body_section.bidi
    {
        bail!(
            "columns changed on the way: {:?}",
            back.document.body_section
        );
    }
    println!("[roundtrip] step 101a OK — uneven columns, line and direction saved and re-read");

    let again = back
        .document
        .try_set_section_columns_at(start(), left_preset(), Some(true));
    let same_direction = back.document.try_set_section_direction_at(start(), true);
    if again.is_some() || same_direction.is_some() {
        bail!("the same columns again are a change");
    }
    println!("[roundtrip] step 101b OK — the same columns again change nothing");

    let equal = back
        .document
        .try_set_section_columns_at(start(), ColumnSpec::equal(2, 36.0), None)
        .context("equal columns are a change")?;
    let saved = write_docx(&back, &equal).context("write equal columns")?;
    only_the_section_changed(
        &source,
        &saved,
        &format!(
            "{pages}<w:cols w:num=\"2\" w:sep=\"1\" w:space=\"720\"/>\
             <w:bidi/><w:docGrid w:linePitch=\"360\"/></w:sectPr>"
        ),
        "back to equal columns",
    )?;
    println!("[roundtrip] step 101c OK — equal columns drop the width list, keep the line");
    Ok(())
}

/// A count and a list past Word's 45 columns: 45 are laid out, the report
/// says so, the zero-edit save keeps the source bytes, and so does the
/// save of an edit elsewhere in the document.
pub(super) fn run_column_bound_roundtrip() -> Result<()> {
    let body = format!(
        "<w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
        GUTTER_TEXTS[2]
    );
    let list = "<w:col w:w=\"150\" w:space=\"40\"/>".repeat(60);
    for cols in [
        "<w:cols w:num=\"300\" w:space=\"20\"/>".to_string(),
        "<w:cols w:num=\"99999999999999999999999\" w:space=\"20\"/>".to_string(),
        format!("<w:cols w:num=\"60\" w:equalWidth=\"0\">{list}</w:cols>"),
    ] {
        let what = &cols[..cols.len().min(60)];
        let docx = package_with_sect_extra(&body, &cols);
        let archive = read_docx(&docx).with_context(|| what.to_string())?;
        let doc = &archive.document;
        let count = doc.body_section.columns.column_count();
        if count != engine::MAX_COLUMNS {
            bail!("{what}: read as {count} columns");
        }
        if !archive.warnings.iter().any(|w| w.detail().contains("45")) {
            bail!("{what}: not reported: {:?}", archive.warnings);
        }
        let source = doc_xml(&docx)?;
        if doc_xml(&write_docx(&archive, doc)?)? != source {
            bail!("{what}: the untouched document drifted");
        }
        let typed = doc.insert_text(start(), "So: ");
        let saved = doc_xml(&write_docx(&archive, &typed)?)?;
        if saved != source.replacen(">Three:", ">So: Three:", 1) {
            bail!("{what}: an edit rewrote more than its text:\n{saved}");
        }
    }
    println!("[roundtrip] step 102 OK — more than 45 columns read as 45; the bytes are kept");
    Ok(())
}

/// Step 251 — a turned page, A4 paper (issue #863), new margins, the section
/// direction and mirrored margins from ONE visit to Page Setup: the
/// `<w:sectPr>` says the first four, `settings.xml` gains exactly
/// `<w:mirrorMargins/>`, and nothing else changes. The same setup on the
/// re-read document is no change.
pub(super) fn run_page_setup_roundtrip() -> Result<()> {
    let fixture = gutter_docx(false, false);
    let archive = read_docx(&fixture).context("read gutter fixture")?;
    let change = PageSetupChange {
        landscape: Some(true),
        paper: Some(PaperSize {
            width: 595.3,
            height: 841.9,
        }),
        rtl: Some(true),
        margins: PageMargins::all(36.0, 54.0, 36.0, 90.0),
        v_align: None,
        mirror_margins: Some(true),
    };
    let set_up = |doc: &DocumentTree| {
        doc.try_set_page_setup_at(start(), &change)
            .map_err(|refused| anyhow!("{refused}"))
    };
    let edited = set_up(&archive.document)?.context("the setup is a change")?;
    let saved = write_docx(&archive, &edited).context("write the page setup")?;
    only_the_section_changed(
        &doc_xml(&fixture)?,
        &saved,
        "<w:sectPr><w:pgSz w:w=\"16838\" w:h=\"11906\" w:orient=\"landscape\"/>\
         <w:pgMar w:top=\"720\" w:right=\"1080\" w:bottom=\"720\" w:left=\"1800\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"720\"/>\
         <w:cols w:space=\"720\"/><w:bidi/><w:docGrid w:linePitch=\"360\"/></w:sectPr>",
        "one page setup",
    )?;
    let back = read_docx(&saved).context("reread the page setup")?;
    let mirrored = read_docx(&gutter_docx(true, false)).context("read the mirrored fixture")?;
    if entry_bytes(&back, "word/settings.xml") != entry_bytes(&mirrored, "word/settings.xml") {
        bail!("settings.xml did not gain exactly <w:mirrorMargins/>");
    }
    if set_up(&back.document)?.is_some() {
        bail!("the saved page setup is not the one that was made");
    }
    println!("[roundtrip] step 251 OK — one page setup: one <w:sectPr> and one setting");
    Ok(())
}

/// Step 324 — issue #1080: the vertical alignment is read, a change of it is
/// that one element, and back at the top the element is gone.
pub(super) fn run_vertical_alignment_roundtrip() -> Result<()> {
    let with = |extra: &str| {
        let sect = format!("<w:cols w:space=\"720\"/>{extra}<w:docGrid w:linePitch=\"360\"/>");
        package_with_sect_extra("<w:p><w:r><w:t>cover</w:t></w:r></w:p>", &sect)
    };
    let element = |v: PageVAlign| format!("<w:vAlign w:val=\"{}\"/>", v.token());
    let section = |docx: &[u8]| -> Result<String> {
        let xml = doc_xml(docx)?;
        Ok(cut_sect_pr(&xml)?.1.to_string())
    };
    for from in PageVAlign::ALL {
        let fixture = with(&element(from));
        let archive = read_docx(&fixture).context("step 324: read")?;
        let doc = &archive.document;
        if doc.body_section.v_align != from {
            bail!("step 324: {from:?} read as {:?}", doc.body_section.v_align);
        }
        let source = doc_xml(&fixture)?;
        if doc_xml(&write_docx(&archive, doc)?)? != source {
            bail!("step 324: an untouched save drifted ({from:?})");
        }
        for to in PageVAlign::ALL {
            let change = PageSetupChange {
                v_align: Some(to),
                ..PageSetupChange::default()
            };
            let edited = doc
                .try_set_page_setup_at(start(), &change)
                .map_err(|refused| anyhow!("{refused}"))?;
            let Some(edited) = edited else {
                if from != to {
                    bail!("step 324: {from:?} to {to:?} is no change");
                }
                continue;
            };
            let what = format!("step 324: {from:?} to {to:?}");
            let want = if to.is_top() {
                String::new()
            } else {
                element(to)
            };
            let saved = write_docx(&archive, &edited).with_context(|| what.clone())?;
            only_the_section_changed(&source, &saved, &section(&with(&want))?, &what)?;
            if read_docx(&saved)?.document.body_section.v_align != to {
                bail!("{what}: lost on the way");
            }
        }
    }
    println!("[roundtrip] step 324 OK — a vertical alignment changes one element of its section");
    Ok(())
}

/// Issue #872 — `<w:pgMar>` margins below zero (Word's "Exactly") are read with
/// their sign and lay the page out at their distance; a side margin set in
/// page setup, which sends the distances back, leaves them exact.
pub(super) fn run_exact_margins_roundtrip() -> Result<()> {
    let fixture = page_margins_docx(-1440, -720, 3, 0);
    let archive = read_docx(&fixture).context("step 242: read")?;
    let doc = &archive.document;
    let section = &doc.effective_sections()[0];
    let (page, exact) = (section.page_geometry(), section.exact_margins());
    if (page.margin_top, page.margin_bottom) != (72.0, 36.0) || !(exact.top && exact.bottom) {
        bail!("step 242: exact margins not read: {page:?} / {exact:?}");
    }
    let source = doc_xml(&fixture)?;
    if doc_xml(&write_docx(&archive, doc)?)? != source {
        bail!("step 242: an untouched save drifted");
    }
    let edited = doc.set_section_margins_at(start(), 72.0, 54.0, 36.0, 54.0);
    let saved = write_docx(&archive, &edited).context("step 242: save")?;
    only_the_section_changed(
        &source,
        &saved,
        "<w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId7\"/>\
         <w:pgSz w:w=\"12240\" w:h=\"15840\"/>\
         <w:pgMar w:top=\"-1440\" w:right=\"1080\" w:bottom=\"-720\" w:left=\"1080\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>",
        "step 242",
    )?;
    let back = read_docx(&saved).context("step 242: re-read")?;
    if back.document.body_section.geometry != edited.body_section.geometry {
        bail!("step 242: the page changed on the way");
    }
    println!("[roundtrip] step 242 OK — exact margins keep their sign beside a new side margin");
    Ok(())
}
