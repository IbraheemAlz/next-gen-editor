//! Steps 270 – 279 — breaks, columns, sections and notes through an edit and a
//! save.

use super::{assert_document_xml_well_formed, build_styled_docx, extract_doc_xml, read_docx};
use anyhow::{Context, Result, anyhow, bail};
use engine::{
    BlockPath, DocumentTree, LogicalPos, PageMargins, PageSetupChange, PaperSize, SectionScope,
};
use format_docx::opc::archive::DocxArchive;

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style></w:styles>"#;

fn open(body: &str) -> Result<(String, DocxArchive)> {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
    );
    let archive = read_docx(&build_styled_docx(STYLES_XML, &xml)).context("read")?;
    Ok((xml, archive))
}

fn save(archive: &DocxArchive, doc: &DocumentTree) -> Result<String> {
    let bytes = super::write_docx(archive, doc).context("save")?;
    assert_document_xml_well_formed(&bytes)?;
    String::from_utf8(extract_doc_xml(&bytes)?).context("utf8")
}

fn at(block: u32, offset: usize) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset as u32)
}

fn expect(step: &str, got: &str, want: &str) -> Result<()> {
    if got != want {
        bail!("{step}: saved\n{got}\nexpected\n{want}");
    }
    Ok(())
}

/// Step 270 — the breaks of a run (issue #871).
///
/// a. Untouched, the save is the source.
/// b. Typing beside a column break, or beside a break that says where the
///    next line starts (`w:clear`), only inserts: the column break used to come
///    back as a line break, the other one without its attributes.
/// c. Split at the column break and joined again: the source once more, but
///    for the run that is two now.
/// d. A column break typed here is Word's element, and the text around it
///    keeps every byte.
pub fn run_breaks_roundtrip() -> Result<()> {
    const COLUMNS: &str = r#"<w:sectPr><w:cols w:num="2" w:space="720"/></w:sectPr>"#;
    let (xml, archive) = open(&format!(
        r#"<w:p><w:r w:rsidR="00B1"><w:t>left</w:t><w:br w:type="column"/><w:t>right</w:t></w:r></w:p><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>float</w:t><w:br w:type="textWrapping" w:clear="all"/><w:t>below</w:t></w:r></w:p>{COLUMNS}"#
    ))?;
    let doc = &archive.document;
    expect("270a", &save(&archive, doc)?, &xml)?;

    for (block, offset, from, to) in [
        (0, 4, "left<", "leftX<"),
        (0, 5, "right<", "Xright<"),
        (1, 5, "float<", "floatX<"),
        (1, 8, "below<", "Xbelow<"),
    ] {
        let typed = doc.insert_text(at(block, offset), "X");
        expect("270b", &save(&archive, &typed)?, &xml.replace(from, to))?;
    }

    let joined = doc
        .split_paragraph(at(0, 4))
        .delete_range(at(0, 4), at(1, 0));
    let seam = r#"</w:r><w:r w:rsidR="00B1">"#;
    expect("270c", &save(&archive, &joined)?.replace(seam, ""), &xml)?;

    let broken = doc.insert_text(at(0, 2), "\u{E}");
    expect(
        "270d",
        &save(&archive, &broken)?,
        &xml.replace(
            "<w:t>left</w:t>",
            r#"<w:t>le</w:t><w:br w:type="column"/><w:t>ft</w:t>"#,
        ),
    )?;
    println!(
        "[roundtrip] step 270a–d OK — a column break stays one through edits, splits and joins, \
         and a break keeps its w:clear (#871)"
    );
    Ok(())
}

/// Step 271 — Page Setup for several sections (issues #998 / #974): only the
/// `<w:pgSz>` and the `<w:pgMar>` of the sections it is for change, and their
/// line numbers, columns and line grid keep their bytes (#102).
///
/// a. New margins for the whole document.
/// b. The first two sections turned: Word's own numbers for the margins of a
///    page that turns with 1000 / 1100 / 1200 / 1300 twips around the text.
/// c. The saved file turned back is the source, byte for byte.
/// d. A4 for the first two: the page keeps the way it lies and its margins.
pub fn run_page_setup_over_sections() -> Result<()> {
    const PORTRAIT: &str = r#"<w:pgSz w:w="12240" w:h="15840"/>"#;
    const LANDSCAPE: &str = r#"<w:pgSz w:w="15840" w:h="12240" w:orient="landscape"/>"#;
    let margins = |top, right, bottom, left| {
        format!(
            r#"<w:pgMar w:top="{top}" w:right="{right}" w:bottom="{bottom}" w:left="{left}" w:header="600" w:footer="500" w:gutter="0"/>"#
        )
    };
    let body = |pages: [(&str, &str); 3]| {
        let [one, two, three] = pages.map(|(size, margins)| format!("{size}{margins}"));
        format!(
            r#"<w:p><w:pPr><w:sectPr w:rsidR="00B1"><w:type w:val="continuous"/>{one}<w:lnNumType w:countBy="5"/><w:cols w:space="708"/><w:docGrid w:linePitch="312" w:type="lines"/></w:sectPr></w:pPr><w:r><w:t>one</w:t></w:r></w:p><w:p><w:pPr><w:sectPr>{two}<w:cols w:num="2" w:space="720"/></w:sectPr></w:pPr><w:r><w:t>two</w:t></w:r></w:p><w:p><w:r><w:t>three</w:t></w:r></w:p><w:sectPr>{three}<w:cols w:space="720"/></w:sectPr>"#
        )
    };
    let change = |archive: &DocxArchive, scope: SectionScope, change: PageSetupChange| {
        let edited = archive
            .document
            .try_set_page_setup_at(scope, &change)
            .map_err(|refused| anyhow!("{refused}"))?
            .context("the page setup is a change")?;
        super::write_docx(archive, &edited).context("save")
    };
    let first_two = || SectionScope::Range {
        from: at(0, 1),
        to: at(1, 2),
        with_end_mark: false,
    };
    let as_text = |bytes: &[u8]| -> Result<String> {
        String::from_utf8(extract_doc_xml(bytes)?).context("utf8")
    };

    let own = margins(1000, 1100, 1200, 1300);
    let last = margins(1440, 1440, 1440, 1440);
    let (source, archive) = open(&body([
        (PORTRAIT, &own),
        (PORTRAIT, &own),
        (PORTRAIT, &last),
    ]))?;
    let document = |pages| open(&body(pages)).map(|(xml, _)| xml);

    let narrow = margins(720, 720, 720, 720);
    let saved = change(
        &archive,
        SectionScope::Document,
        PageSetupChange {
            margins: PageMargins::all(36.0, 36.0, 36.0, 36.0),
            ..PageSetupChange::default()
        },
    )?;
    expect(
        "271a",
        &as_text(&saved)?,
        &document([(PORTRAIT, &narrow); 3])?,
    )?;

    let turn = |landscape| PageSetupChange {
        landscape: Some(landscape),
        ..PageSetupChange::default()
    };
    let turned = margins(1300, 1000, 1100, 1200);
    let saved = change(&archive, first_two(), turn(true))?;
    expect(
        "271b",
        &as_text(&saved)?,
        &document([
            (LANDSCAPE, &turned),
            (LANDSCAPE, &turned),
            (PORTRAIT, &last),
        ])?,
    )?;

    let lying = read_docx(&saved).context("reread")?;
    let back = change(&lying, first_two(), turn(false))?;
    expect("271c", &as_text(&back)?, &source)?;

    let a4 = PageSetupChange {
        paper: Some(PaperSize {
            width: 595.3,
            height: 841.9,
        }),
        ..PageSetupChange::default()
    };
    const A4_LANDSCAPE: &str = r#"<w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>"#;
    expect(
        "271d",
        &as_text(&change(&lying, first_two(), a4)?)?,
        &document([
            (A4_LANDSCAPE, &turned),
            (A4_LANDSCAPE, &turned),
            (PORTRAIT, &last),
        ])?,
    )?;
    println!(
        "[roundtrip] step 271a–d OK — Page Setup over several sections changes their page and \
         nothing else, and a page turned back is the source (#998, #974)"
    );
    Ok(())
}
