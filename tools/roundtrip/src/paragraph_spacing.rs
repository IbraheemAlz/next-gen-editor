//! Steps 90 - 92 on `paragraph_spacing.docx`
//! (`format_docx::test_fixtures::paragraph_spacing_docx`): Word's default
//! template with contextual / automatic spacing and per-attribute indents.

use super::{assert_document_xml_well_formed, entry_bytes, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{Alignment, Block, BlockPath, DocumentTree, LogicalPos, ParaProperties, Paragraph};
use format_docx::test_fixtures::{
    PARAGRAPH_SPACING_BODY, PARAGRAPH_SPACING_STYLES_XML, paragraph_spacing_docx,
};
use format_docx::{DocxArchive, write_docx};

/// Body paragraphs before the table.
const PARAGRAPHS: u32 = 12;

fn at(block: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), 0)
}

fn doc_xml(bytes: &[u8]) -> Result<String> {
    assert_document_xml_well_formed(bytes)?;
    String::from_utf8(extract_doc_xml(bytes)?).context("utf8 document.xml")
}

/// What steps 90 - 92 hold on: every paragraph's own gaps (automatic ones
/// resolved), its contextual flag and its indent `(start, first line,
/// hanging)`, in twips.
type Facts = Vec<((i32, i32), Option<bool>, (i32, i32, i32))>;

fn facts(doc: &DocumentTree) -> Facts {
    let of = |p: &Paragraph| {
        let g = p.props.gaps_twips(false);
        let i = p.props.indent;
        (
            (g.before_twips, g.after_twips),
            p.props.contextual_spacing,
            (i.start_twips, i.first_line_twips, i.hanging_twips),
        )
    };
    let mut out: Facts = Vec::new();
    for b in doc.blocks.iter() {
        match b {
            Block::Paragraph(p) => out.push(of(p)),
            Block::Table(t) => out.extend(
                t.rows
                    .iter()
                    .flat_map(|r| &r.cells)
                    .flat_map(|c| &c.blocks)
                    .filter_map(Block::as_paragraph)
                    .map(of),
            ),
        }
    }
    out
}

const NONE: (i32, i32, i32) = (0, 0, 0);

fn want() -> Facts {
    let list = |on| ((0, 160), Some(on), (720, 0, 0));
    vec![
        ((0, 160), None, NONE),
        ((360, 80), None, NONE),
        list(true),
        list(true),
        list(true),
        list(false),
        ((280, 280), None, NONE),
        ((280, 280), None, NONE),
        ((280, 120), None, NONE),
        ((0, 160), None, (720, 360, 0)),
        ((0, 160), None, (0, 360, 0)),
        ((0, 160), None, (720, 0, 0)),
        ((280, 280), None, NONE),
    ]
}

/// `doc` with its source markup dropped: every pPr regenerates from the
/// model alone.
fn bare(doc: &DocumentTree) -> DocumentTree {
    let mut out = doc.clone();
    for b in out.blocks.iter_mut() {
        if let Block::Paragraph(p) = b {
            p.source_markup = None;
            p.source_xml = None;
            p.dirty = true;
        }
    }
    out
}

/// Save `doc`; its body must hold `body`, and the re-read the same facts.
fn check(what: &str, archive: &DocxArchive, doc: &DocumentTree, body: &str) -> Result<()> {
    let bytes = write_docx(archive, doc).with_context(|| format!("{what}: save"))?;
    let xml = doc_xml(&bytes)?;
    if !xml.contains(body) {
        bail!("{what}: expected\n{body}\nin\n{xml}");
    }
    let back = read_docx(&bytes).with_context(|| format!("{what}: re-read"))?;
    if facts(&back.document) != facts(doc) {
        bail!(
            "{what}: re-read {:?}\nnot {:?}",
            facts(&back.document),
            facts(doc)
        );
    }
    Ok(())
}

pub(super) fn run_paragraph_spacing_roundtrip() -> Result<()> {
    let fixture = paragraph_spacing_docx();
    let archive = read_docx(&fixture).context("read the paragraph-spacing fixture")?;
    let doc = &archive.document;
    if facts(doc) != want() {
        bail!("step 90: read {:?}\nnot {:?}", facts(doc), want());
    }
    let untouched = write_docx(&archive, doc).context("step 90: untouched save")?;
    if doc_xml(&untouched)? != doc_xml(&fixture)? {
        bail!("step 90: an untouched save drifted");
    }

    /* 90 (#818) — another property changes: the source children stay as
    they were written (contextual flag, automatic gaps), `<w:jc>` is a pure
    insertion; regenerated from the model alone nothing inherited is baked
    in either. */
    let centred = doc.set_alignment(at(0), at(PARAGRAPHS - 1), Alignment::Center);
    let jc = "<w:jc w:val=\"center\"/>";
    let (paras, table) = PARAGRAPH_SPACING_BODY
        .split_once("<w:tbl>")
        .context("the fixture's table")?;
    let body = format!(
        "{}<w:tbl>{table}",
        paras
            .replace("</w:pPr>", &format!("{jc}</w:pPr>"))
            .replacen("<w:p><w:r>", &format!("<w:p><w:pPr>{jc}</w:pPr><w:r>"), 1)
    );
    check("step 90", &archive, &centred, &body)?;
    /* The regenerated spelling of an indent is logical (`w:start`). */
    let regenerated = body
        .replace("w:left=", "w:start=")
        .replace("<w:t>", "<w:t xml:space=\"preserve\">");
    let (regenerated, _) = regenerated.split_once("<w:tbl>").context("table")?;
    check(
        "step 90 (no source)",
        &archive,
        &bare(&centred),
        regenerated,
    )?;
    println!(
        "[roundtrip] step 90 OK — contextual and automatic spacing cascade, and survive an edit beside them unspelled"
    );

    /* 91 (#819) — an indent taken to zero over a style that indents writes
    the zeros it needs and nothing else; one attribute changed respells
    only that one (the first line stays the style's). */
    let flush = doc
        .set_paragraph_indent(at(9), at(9), 0.0, 0.0, 0.0)
        .set_paragraph_indent(at(10), at(10), 18.0, 0.0, 18.0)
        .set_paragraph_indent(at(0), at(0), 0.0, 0.0, 0.0);
    let body = PARAGRAPH_SPACING_BODY
        .replace(
            "<w:pStyle w:val=\"Indented\"/></w:pPr>",
            "<w:pStyle w:val=\"Indented\"/><w:ind w:start=\"0\" w:firstLine=\"0\"/></w:pPr>",
        )
        .replace("<w:ind w:left=\"0\"/>", "<w:ind w:left=\"360\"/>");
    check("step 91", &archive, &flush, &body)?;
    println!(
        "[roundtrip] step 91 OK — indents cascade per attribute, an explicit zero is read, written and re-read"
    );

    /* 92 (#815) — the spacing command: only the gap it sets is written, the
    automatic switch goes off beside it, zero is spelled. */
    let set = |doc: &DocumentTree, block, before, after| {
        doc.try_set_paragraph_spacing(at(block), at(block), before, after)
            .with_context(|| format!("step 92: paragraph {block} did not change"))
    };
    let spaced = set(doc, 0, Some(12.0), None)?;
    let spaced = set(&spaced, 1, None, Some(0.0))?;
    let spaced = set(&spaced, 6, Some(6.0), None)?;
    let spaced = set(&spaced, 8, None, Some(9.0))?;
    let web = "<w:pStyle w:val=\"NormalWeb\"/>";
    let body = PARAGRAPH_SPACING_BODY
        .replacen(
            "<w:p><w:r>",
            "<w:p><w:pPr><w:spacing w:before=\"240\"/></w:pPr><w:r>",
            1,
        )
        .replace(
            "<w:pStyle w:val=\"Heading1\"/>",
            "<w:pStyle w:val=\"Heading1\"/><w:spacing w:after=\"0\"/>",
        )
        .replacen(
            &format!("{web}</w:pPr>"),
            &format!("{web}<w:spacing w:before=\"120\" w:beforeAutospacing=\"0\"/></w:pPr>"),
            1,
        )
        .replace("w:after=\"120\"", "w:after=\"180\"");
    check("step 92", &archive, &spaced, &body)?;
    if set(&spaced, 0, Some(12.0), None).is_ok() {
        bail!("step 92: a repeated value counts as a change");
    }

    /* 92b — the style twin: only the heading's `<w:spacing>` changes in
    `styles.xml`, `document.xml` not at all. */
    let mut patch = ParaProperties::default();
    patch.set_space_before(480);
    let styled = doc.modify_style("Heading1", Some(patch), None, None, None);
    let bytes = write_docx(&archive, &styled).context("step 92b: save")?;
    let back = read_docx(&bytes).context("step 92b: re-read")?;
    let styles = entry_bytes(&back, "word/styles.xml").context("styles.xml")?;
    let want_styles = PARAGRAPH_SPACING_STYLES_XML.replace("w:before=\"360\"", "w:before=\"480\"");
    if String::from_utf8_lossy(styles) != want_styles {
        bail!(
            "step 92b: styles.xml\n{}\nnot\n{want_styles}",
            String::from_utf8_lossy(styles)
        );
    }
    if doc_xml(&bytes)? != doc_xml(&fixture)? {
        bail!("step 92b: document.xml changed with a style edit");
    }
    println!(
        "[roundtrip] step 92 OK — space before / after: one gap written at a time, zero spelled, the automatic switch off; the style edit touches only its <w:spacing>"
    );
    Ok(())
}
