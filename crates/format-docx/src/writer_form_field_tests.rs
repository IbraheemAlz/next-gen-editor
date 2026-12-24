//! Issue #1014 — what a user does to the look of a legacy check box or list
//! stands in the saved file, and nothing else of its runs changes.

use super::*;
use crate::opc::archive::{DocxArchive, read_docx};
use crate::test_fixtures::docx_with_body;
use crate::writer::tests::document_xml_of;
use crate::writer::write_docx;
use engine::{BlockPath, DocumentTree, LogicalPos, RevisionKind};

/// A list whose runs do not all say the same: an underlined `begin`, a code in
/// a language, no properties on `separate`, a blue `end`.
const LIST: &str = concat!(
    r#"<w:r w:rsidR="00A1"><w:rPr><w:u w:val="single" w:color="FF0000"/></w:rPr><w:fldChar w:fldCharType="begin"><w:ffData><w:name w:val="Region"/><w:enabled/><w:ddList><w:listEntry w:val="North"/><w:listEntry w:val="South"/></w:ddList></w:ffData></w:fldChar></w:r>"#,
    r#"<w:bookmarkStart w:id="7" w:name="Region"/>"#,
    r#"<w:r><w:rPr><w:kern w:val="28"/><w:lang w:val="de-DE"/></w:rPr><w:instrText xml:space="preserve"> FORMDROPDOWN </w:instrText></w:r>"#,
    r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r>"#,
    r#"<w:r><w:rPr><w:color w:val="0000FF"/><w:lang w:val="de-DE"/></w:rPr><w:fldChar w:fldCharType="end"/></w:r>"#,
    r#"<w:bookmarkEnd w:id="7"/>"#,
);

fn line(field: &str) -> String {
    format!(
        "<w:p><w:r><w:t xml:space=\"preserve\">In: </w:t></w:r>{field}\
         <w:r><w:t xml:space=\"preserve\"> side</w:t></w:r></w:p>"
    )
}

fn open(field: &str) -> DocxArchive {
    read_docx(&docx_with_body(&line(field))).expect("read")
}

fn at(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

/// The document with `patch` on the field alone.
fn styled(doc: &DocumentTree, patch: SpanStyle) -> DocumentTree {
    doc.apply_style(at(4), at(7), patch)
}

fn save(archive: &DocxArchive, doc: &DocumentTree) -> (String, DocumentTree) {
    let bytes = write_docx(archive, doc).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    let again = read_docx(&bytes).expect("reopen").document;
    (document_xml_of(&bytes), again)
}

/// The style of the field's character.
fn look(doc: &DocumentTree) -> SpanStyle {
    let p = doc.nth_paragraph(0).expect("the line");
    let of = p.spans.iter().find(|s| s.start <= 4 && 4 < s.end);
    of.map(|s| s.style.clone()).unwrap_or_default()
}

fn bold() -> SpanStyle {
    SpanStyle {
        bold: Some(true),
        bold_cs: Some(true),
        ..SpanStyle::default()
    }
}

#[test]
fn a_field_that_was_only_opened_or_typed_beside_keeps_its_bytes() {
    let archive = open(LIST);
    let typed = archive.document.insert_text(at(0), "X");
    let (xml, _) = save(&archive, &typed);
    assert!(xml.contains(LIST), "{xml}");
}

#[test]
fn a_look_given_to_the_field_is_in_every_run_of_it() {
    let archive = open(LIST);
    let doc = styled(&archive.document, bold());
    let (xml, again) = save(&archive, &doc);
    /* Each run gains the two elements at their place, nothing else moves. */
    let want = LIST
        .replace(
            r#"<w:rPr><w:u w:val="single""#,
            r#"<w:rPr><w:b/><w:bCs/><w:u w:val="single""#,
        )
        .replace(
            r#"<w:rPr><w:kern w:val="28"/>"#,
            r#"<w:rPr><w:b/><w:bCs/><w:kern w:val="28"/>"#,
        )
        .replace(
            r#"<w:r><w:fldChar w:fldCharType="separate"/>"#,
            r#"<w:r><w:rPr><w:b/><w:bCs/></w:rPr><w:fldChar w:fldCharType="separate"/>"#,
        )
        .replace(
            r#"<w:rPr><w:color w:val="0000FF"/>"#,
            r#"<w:rPr><w:b/><w:bCs/><w:color w:val="0000FF"/>"#,
        );
    assert!(xml.contains(&want), "{xml}\nwanted\n{want}");
    assert_eq!(look(&again), look(&doc));
    assert_eq!(look(&again).bold, Some(true));
}

#[test]
fn a_look_taken_from_the_field_leaves_every_run_of_it() {
    let bolded = LIST.replace("<w:rPr>", "<w:rPr><w:b/><w:bCs/>").replace(
        r#"<w:r><w:fldChar w:fldCharType="separate"/>"#,
        r#"<w:r><w:rPr><w:b/><w:bCs/></w:rPr><w:fldChar w:fldCharType="separate"/>"#,
    );
    let archive = open(&bolded);
    assert_eq!(look(&archive.document).bold, Some(true));
    let mut doc = archive.document.clone();
    let mut blocks = doc.blocks.clone();
    let engine::Block::Paragraph(p) = blocks.get_mut(0).expect("the line") else {
        panic!("a paragraph");
    };
    for span in &mut p.spans {
        span.style.bold = None;
        span.style.bold_cs = None;
    }
    p.source_xml = None;
    doc.blocks = blocks;
    let (xml, again) = save(&archive, &doc);
    /* The run that said nothing else has no properties any more. */
    assert!(xml.contains(LIST), "{xml}");
    assert_eq!(look(&again).bold, None);
}

#[test]
fn a_size_a_colour_and_hidden_are_kept_like_a_words() {
    let archive = open(LIST);
    let patch = SpanStyle {
        font_size: Some(20.0),
        font_size_cs: Some(20.0),
        color: Some([255, 0, 0, 255]),
        vanish: Some(true),
        ..SpanStyle::default()
    };
    let (xml, again) = save(&archive, &styled(&archive.document, patch));
    let found = look(&again);
    assert_eq!(found.font_size, Some(20.0));
    assert_eq!(found.color, Some([255, 0, 0, 255]));
    assert_eq!(found.vanish, Some(true));
    assert_eq!(xml.matches(r#"<w:sz w:val="40"/>"#).count(), 4, "{xml}");
    assert_eq!(xml.matches("<w:vanish/>").count(), 4, "{xml}");
    /* The blue of the last run became red, it is not there twice. */
    assert_eq!(xml.matches("<w:color ").count(), 4, "{xml}");
    assert!(!xml.contains("0000FF"), "{xml}");
    /* What the change is not about. */
    assert!(xml.contains(r#"<w:u w:val="single" w:color="FF0000"/>"#));
    assert_eq!(xml.matches(r#"<w:lang w:val="de-DE"/>"#).count(), 2);
}

#[test]
fn a_tracked_look_is_a_change_that_reject_takes_back() {
    let archive = open(LIST);
    let targets = archive.document.range_targets(&at(4), &at(7));
    let doc = archive.document.tracked_apply_style_targets(
        &targets,
        bold(),
        "Reviewer",
        "2026-12-24T10:00:00Z",
    );
    let (xml, again) = save(&archive, &doc);
    assert_eq!(xml.matches("<w:rPrChange ").count(), 4, "{xml}");
    let mut ids: Vec<&str> = xml
        .split("<w:rPrChange w:id=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 4, "every record has an id of its own: {ids:?}");
    let revisions = &again.nth_paragraph(0).expect("the line").revisions;
    assert_eq!(revisions.len(), 1, "{revisions:?}");
    assert_eq!(revisions[0].kind, RevisionKind::FormatChange);
    assert_eq!((revisions[0].start, revisions[0].end), (4, 7));

    /* Decided in the reopened file, as a reviewer does it. */
    let reopened = read_docx(&write_docx(&archive, &doc).expect("write")).expect("reopen");
    let (rejected, _) = save(&reopened, &reopened.document.resolve_all_revisions(false));
    assert!(rejected.contains(LIST), "{rejected}");
    let (accepted, last) = save(&reopened, &reopened.document.resolve_all_revisions(true));
    assert!(!accepted.contains("rPrChange"), "{accepted}");
    assert_eq!(accepted.matches("<w:b/>").count(), 4, "{accepted}");
    assert_eq!(look(&last).bold, Some(true));
}

#[test]
fn the_places_of_the_properties_are_the_runs_own() {
    let xml = r#"<w:r><w:rPr><w:b/></w:rPr><w:t/></w:r><w:r/><w:ins><w:r a="1"><w:tab/></w:r></w:ins><w:r><w:rPr/></w:r>"#;
    let found: Vec<&str> = rpr_places(xml).into_iter().map(|r| &xml[r]).collect();
    assert_eq!(found, ["<w:rPr><w:b/></w:rPr>", "", "<w:rPr/>"]);
}
