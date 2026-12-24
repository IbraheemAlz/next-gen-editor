//! Step 323 on `format_docx::test_fixtures::style_tab_stops_docx` — issue
//! #1073: a paragraph shows the tab stops of its style and its own; the file
//! says each where it was said, also after an edit of the text, of the stops
//! and of the style.

use super::{assert_document_xml_well_formed, entry_bytes, extract_doc_xml, read_docx};
use anyhow::{Context, Result, ensure};
use engine::tab_stops::shown;
use engine::{Alignment, BlockPath, DocumentTree, LogicalPos, ParaProperties, TabStopPatch};
use format_docx::test_fixtures::{STYLE_TABS, style_tab_stops_docx};
use format_docx::write_docx;

fn at(block: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), 0)
}

/// Per body paragraph, the positions of the stops it shows, in twips.
fn stops(doc: &DocumentTree) -> Vec<Vec<i32>> {
    let paragraphs = (0..STYLE_TABS.len() as u32).filter_map(|i| doc.nth_paragraph(i));
    let twips = |pt: f32| (pt * 20.0).round() as i32;
    paragraphs
        .map(|p| {
            shown(&p.props.tab_stops)
                .map(|s| twips(s.position_pt))
                .collect()
        })
        .collect()
}

pub(super) fn run_style_tabs_roundtrip() -> Result<()> {
    let source = style_tab_stops_docx();
    let archive = read_docx(&source)?;
    let doc = &archive.document;
    let page = [
        vec![4680, 9360],
        vec![1000, 9360],
        vec![4680, 8000],
        vec![4680, 9360],
        vec![9350],
        vec![4680, 9360],
        vec![],
    ];
    ensure!(stops(doc) == page, "step 323: read {:?}", stops(doc));
    let before = String::from_utf8(extract_doc_xml(&source)?).context("utf8")?;
    let save = |doc: &DocumentTree| -> Result<(String, Vec<u8>)> {
        let bytes = write_docx(&archive, doc)?;
        assert_document_xml_well_formed(&bytes)?;
        let xml = String::from_utf8(extract_doc_xml(&bytes)?).context("utf8")?;
        Ok((xml, bytes))
    };
    ensure!(save(doc)?.0 == before, "step 323: a zero-edit save");

    /* Typing: the text and nothing else. */
    let typed = (0..page.len() as u32).fold(doc.clone(), |d, i| d.insert_text(at(i), "#"));
    ensure!(
        save(&typed)?.0.replace('#', "") == before,
        "step 323: typing"
    );

    /* The right stop taken off the first paragraph's ruler. */
    let centre = doc.nth_paragraph(0).context("a paragraph")?.props.tab_stops[0];
    let only = TabStopPatch {
        position_pt: centre.position_pt,
        kind: centre.kind,
        leader: None,
    };
    let cleared = doc
        .try_set_tab_stops(at(0), at(0), vec![only])
        .context("step 323: a change")?;
    let (xml, bytes) = save(&cleared)?;
    let own = "<w:tabs><w:tab w:val=\"clear\" w:pos=\"9360\"/></w:tabs>";
    ensure!(xml.replacen(own, "", 1) == before, "step 323: a stop off");
    let again = stops(&read_docx(&bytes)?.document);
    ensure!(
        again[0] == [4680] && again[1..] == page[1..],
        "step 323: {again:?}"
    );

    /* An edit of the style leaves its stops and every paragraph alone. */
    let centred = ParaProperties {
        alignment: Some(Alignment::Center),
        ..Default::default()
    };
    let edited = doc
        .try_modify_style("Header", Some(centred), None, None, None)
        .context("step 323: the style")?;
    let (xml, bytes) = save(&edited)?;
    ensure!(xml == before, "step 323: the style's edit is in the body");
    let saved = read_docx(&bytes)?;
    let styles = entry_bytes(&saved, "word/styles.xml").context("the styles")?;
    let styles = std::str::from_utf8(styles)?.replacen("<w:jc w:val=\"center\"/>", "", 1);
    ensure!(
        Some(styles.as_bytes()) == entry_bytes(&archive, "word/styles.xml"),
        "step 323: styles.xml changed beyond the alignment"
    );
    println!("[roundtrip] step 323 OK — tab stops are saved where they are said (issue #1073)");
    Ok(())
}
