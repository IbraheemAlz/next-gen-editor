//! Issues #801 / #627 — character styles through a read → edit → write
//! cycle: a run holds the NAME of its style (`<w:rStyle>`), the definitions
//! are the document's (`DocumentTree::char_styles`), `styles.xml` changes
//! only where one was edited or first used, and a package made from the
//! model alone defines every style its runs name.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, CharacterStyle, LogicalPos, SpanStyle, StyleGallery};

/// `Quiet` (own children the model does not hold), `Loud` based on it, the
/// default character style, the two halves of `Lead`, a style without any
/// content, and a paragraph style.
const STYLES_XML: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
    r#"<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/></w:style>"#,
    r#"<w:style w:type="character" w:customStyle="1" w:styleId="Quiet"><w:name w:val="Quiet voice"/><w:basedOn w:val="DefaultParagraphFont"/><w:uiPriority w:val="20"/><w:qFormat/><w:rsid w:val="00AA11BB"/><w:rPr><w:i/><w:color w:val="595959" w:themeColor="text1" w:themeTint="A6"/><w:kern w:val="16"/></w:rPr></w:style>"#,
    r#"<w:style w:type="character" w:customStyle="1" w:styleId="Loud"><w:name w:val="Loud"/><w:basedOn w:val="Quiet"/><w:rPr><w:b/></w:rPr></w:style>"#,
    r#"<w:style w:type="character" w:customStyle="1" w:styleId="Bare"/>"#,
    r#"<w:style w:type="paragraph" w:customStyle="1" w:styleId="Lead"><w:name w:val="Lead"/><w:link w:val="LeadChar"/><w:rPr><w:sz w:val="28"/></w:rPr></w:style>"#,
    r#"<w:style w:type="character" w:customStyle="1" w:styleId="LeadChar"><w:name w:val="Lead Char"/><w:link w:val="Lead"/><w:rPr><w:sz w:val="28"/></w:rPr></w:style>"#,
    r#"</w:styles>"#,
);

const BODY: &str = concat!(
    r#"<w:p><w:r><w:t xml:space="preserve">plain </w:t></w:r><w:r><w:rPr><w:rStyle w:val="Quiet"/></w:rPr><w:t>quiet</w:t></w:r>"#,
    r#"<w:r><w:rPr><w:rStyle w:val="Loud"/><w:sz w:val="40"/></w:rPr><w:t xml:space="preserve"> loud</w:t></w:r></w:p>"#,
    r#"<w:p><w:pPr><w:rPr><w:rStyle w:val="Quiet"/><w:kern w:val="2"/></w:rPr></w:pPr></w:p>"#,
);

fn open() -> (String, DocxArchive) {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{BODY}<w:sectPr/></w:body></w:document>"#
    );
    let archive = read_docx(&build_docx_with_styles(STYLES_XML, &xml)).expect("read fixture");
    (xml, archive)
}

fn styles_xml_of(bytes: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    let mut f = zip.by_name("word/styles.xml").expect("styles.xml");
    let mut s = String::new();
    std::io::Read::read_to_string(&mut f, &mut s).expect("utf8");
    s
}

fn at(block: u32, offset: usize) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(block),
        offset: offset as u32,
    }
}

fn named(id: &str) -> SpanStyle {
    SpanStyle {
        char_style: Some(id.into()),
        ..SpanStyle::default()
    }
}

fn colored(rgb: [u8; 3]) -> SpanStyle {
    SpanStyle {
        color: Some([rgb[0], rgb[1], rgb[2], 0xFF]),
        ..SpanStyle::default()
    }
}

#[test]
fn the_document_holds_the_styles_and_a_run_only_the_name() {
    let (xml, archive) = open();
    let doc = &archive.document;
    let quiet = &doc.char_styles["Quiet"];
    assert_eq!(quiet.name, "Quiet voice");
    assert_eq!(quiet.based_on.as_deref(), Some("DefaultParagraphFont"));
    assert_eq!(quiet.run.italic, Some(true));
    assert_eq!(quiet.run.color, Some([0x59, 0x59, 0x59, 0xFF]));
    assert_eq!(
        quiet.gallery,
        StyleGallery {
            ui_priority: Some(20),
            q_format: true,
            ..StyleGallery::default()
        }
    );
    assert_eq!(
        doc.char_styles["Loud"].run.italic, None,
        "its own `<w:rPr>`, not its chain's"
    );
    assert!(doc.char_styles["DefaultParagraphFont"].is_default);
    assert!(!quiet.is_default);
    assert_eq!(doc.styles["Lead"].link.as_deref(), Some("LeadChar"));
    assert_eq!(doc.char_styles["LeadChar"].link.as_deref(), Some("Lead"));

    let p = doc.nth_paragraph(0).unwrap();
    assert_eq!(p.style_at(7), named("Quiet"));
    assert_eq!(
        p.style_at(13),
        SpanStyle {
            font_size: Some(20.0),
            ..named("Loud")
        }
    );
    let loud = doc.resolve_text_style(None, Some(&p.style_at(13)));
    assert_eq!(
        (loud.bold, loud.italic, loud.font_size),
        (Some(true), Some(true), Some(20.0)),
        "Loud over Quiet over the document"
    );
    let mark = doc.nth_paragraph(1).unwrap().mark_style.as_deref().unwrap();
    assert_eq!(mark.char_style.as_deref(), Some("Quiet"), "the mark's too");

    let saved = write_docx(&archive, doc).expect("write");
    assert_eq!(document_xml_of(&saved), xml, "zero-edit identity");
    assert_eq!(styles_xml_of(&saved), STYLES_XML);
}

/// Editing a definition: one child of one `<w:style>` changes, the text's
/// part keeps its bytes, and the runs read the new look.
#[test]
fn an_edited_definition_is_spliced_into_the_part() {
    let (xml, archive) = open();
    let doc = archive
        .document
        .try_modify_char_style("Quiet", Some(colored([0xC0, 0, 0])), None, None)
        .expect("changed");
    let bytes = write_docx(&archive, &doc).expect("write");
    assert_eq!(document_xml_of(&bytes), xml);
    let out = styles_xml_of(&bytes);
    let start = out.find("<w:color ").expect("the colour");
    let end = start + out[start..].find("/>").expect("element end") + 2;
    assert_eq!(&out[start..end], r#"<w:color w:val="C00000"/>"#);
    let source = STYLES_XML.find("<w:color ").unwrap();
    let source_end = source + STYLES_XML[source..].find("/>").unwrap() + 2;
    assert_eq!(out[..start], STYLES_XML[..source]);
    assert_eq!(
        out[end..],
        STYLES_XML[source_end..],
        "`w:kern`, `w:rsid` and every other style stay"
    );
    let back = read_docx(&bytes).expect("re-read").document;
    let quiet = back.nth_paragraph(0).unwrap().style_at(7);
    assert_eq!(quiet, named("Quiet"));
    assert_eq!(
        back.resolve_text_style(None, Some(&quiet)).color,
        Some([0xC0, 0, 0, 0xFF])
    );
}

/// A linked style is one style: the edit reaches both elements.
#[test]
fn an_edit_of_one_half_is_written_to_both() {
    let (_, archive) = open();
    let bigger = SpanStyle {
        font_size: Some(18.0),
        ..SpanStyle::default()
    };
    let doc = archive
        .document
        .try_modify_char_style("LeadChar", Some(bigger), None, None)
        .expect("changed");
    let out = styles_xml_of(&write_docx(&archive, &doc).expect("write"));
    assert_eq!(
        out,
        STYLES_XML.replace(r#"<w:sz w:val="28"/>"#, r#"<w:sz w:val="36"/>"#)
    );
}

/// A `<w:style …/>` without content has no child to splice.
#[test]
fn a_self_closing_style_is_edited() {
    let (_, archive) = open();
    let doc = archive
        .document
        .try_modify_char_style("Bare", Some(colored([1, 2, 3])), None, None)
        .expect("changed");
    let bytes = write_docx(&archive, &doc).expect("write");
    let back = read_docx(&bytes).expect("re-read").document;
    assert_eq!(back.char_styles["Bare"].run, colored([1, 2, 3]));
    assert_eq!(back.char_styles["Quiet"], doc.char_styles["Quiet"]);
    assert_eq!(styles_xml_of(&bytes).matches(r#""Bare""#).count(), 1);
}

/// A built-in style the part lacks is appended when it is used, on the
/// document's own default character style; nothing else moves.
#[test]
fn a_built_in_style_is_appended_when_it_is_used() {
    let (xml, archive) = open();
    let (doc, id) = archive.document.with_char_style_for("Strong");
    assert_eq!(id, "Strong");
    let doc = doc.apply_style(at(0, 0), at(0, 5), SpanStyle::char_style_patch(Some(&id)));
    let bytes = write_docx(&archive, &doc).expect("write");
    let appended = concat!(
        r#"<w:style w:type="character" w:styleId="Strong"><w:name w:val="Strong"/><w:basedOn w:val="DefaultParagraphFont"/>"#,
        r#"<w:uiPriority w:val="22"/><w:qFormat/><w:rPr><w:b/><w:bCs/></w:rPr></w:style></w:styles>"#,
    );
    assert_eq!(
        styles_xml_of(&bytes),
        STYLES_XML.replacen("</w:styles>", appended, 1)
    );
    assert_eq!(
        document_xml_of(&bytes),
        xml.replacen(
            r#"<w:r><w:t xml:space="preserve">plain </w:t></w:r>"#,
            r#"<w:r><w:rPr><w:rStyle w:val="Strong"/></w:rPr><w:t xml:space="preserve">plain</w:t></w:r><w:r><w:t xml:space="preserve"> </w:t></w:r>"#,
            1
        ),
        "the name alone, no copy of the look"
    );
}

/// Applying, replacing and clearing on runs and on a paragraph mark: one
/// `<w:rStyle>` or none, the direct formatting beside it untouched.
#[test]
fn a_style_is_replaced_and_cleared_on_runs_and_marks() {
    let (_, archive) = open();
    let whole = |doc: &DocumentTree, id: Option<&str>| {
        let targets = doc.range_targets_with_end_mark(&at(0, 0), &at(1, 0), true);
        doc.try_apply_style_targets(&targets, SpanStyle::char_style_patch(id))
            .expect("changed")
    };
    let loud = whole(&archive.document, Some("Loud"));
    let out = document_xml_of(&write_docx(&archive, &loud).expect("write"));
    assert_eq!(out.matches("<w:rStyle ").count(), 5, "{out}");
    assert_eq!(out.matches(r#"<w:rStyle w:val="Loud"/>"#).count(), 5);
    assert!(
        out.contains(r#"<w:rPr><w:rStyle w:val="Loud"/><w:kern w:val="2"/></w:rPr></w:pPr>"#),
        "{out}"
    );
    assert!(
        out.contains(r#"<w:rStyle w:val="Loud"/><w:sz w:val="40"/>"#),
        "{out}"
    );

    let cleared = whole(&loud, None);
    let out = document_xml_of(&write_docx(&archive, &cleared).expect("write"));
    assert!(!out.contains("w:rStyle"), "{out}");
    assert!(
        out.contains(r#"<w:rPr><w:sz w:val="40"/></w:rPr>"#),
        "{out}"
    );
    assert!(
        out.contains(r#"<w:rPr><w:kern w:val="2"/></w:rPr>"#),
        "{out}"
    );
}

/// Issue #627 — a package made from the model alone (no source package)
/// defines every `<w:rStyle>` of its text: the document's own styles, Word's
/// definition of the built-in ones, and an unknown id by its name.
#[test]
fn a_package_made_from_the_model_defines_what_its_runs_name() {
    let mut doc = DocumentTree::from_text("quiet strong odd note");
    doc.char_styles.insert(
        "Quiet".into(),
        CharacterStyle {
            id: "Quiet".into(),
            name: "Quiet voice".into(),
            run: colored([0x59, 0x59, 0x59]),
            ..CharacterStyle::default()
        },
    );
    for (start, end, id) in [(0, 5, "Quiet"), (6, 12, "Strong"), (13, 16, "Odd")] {
        doc = doc.apply_style(
            at(0, start),
            at(0, end),
            SpanStyle::char_style_patch(Some(id)),
        );
    }
    let (doc, _) = doc.insert_comment(
        at(0, 17),
        at(0, 21),
        "why".into(),
        "A".into(),
        "2026-01-01T00:00:00Z".into(),
    );
    let bytes = save_docx(&doc).expect("save");
    let xml = document_xml_of(&bytes);
    let back = read_docx(&bytes).expect("re-read").document;
    let mut names = 0;
    for piece in xml.split(r#"<w:rStyle w:val=""#).skip(1) {
        let id = piece.split('"').next().unwrap();
        assert!(back.char_styles.contains_key(id), "`{id}` dangles");
        names += 1;
    }
    assert_eq!(names, 4, "three runs and the comment's: {xml}");
    let look = |offset| {
        let own = back.nth_paragraph(0).unwrap().style_at(offset);
        back.resolve_text_style(None, Some(&own))
    };
    assert_eq!(look(1).color, Some([0x59, 0x59, 0x59, 0xFF]));
    assert_eq!(look(7).bold, Some(true), "Word's Strong");
    assert_eq!(look(14).char_style.as_deref(), Some("Odd"));
    assert_eq!(back.char_styles["Odd"].name, "Odd");
    assert_eq!(
        back.default_char_style_id().as_deref(),
        Some("DefaultParagraphFont")
    );
}

/// Issue #932 — a reader gives a package without a style part Word's look
/// for one: only a document with just that look is saved without the part.
#[test]
fn a_document_says_its_look_unless_it_is_the_one_of_a_file_without_styles() {
    let has_part = |doc: &DocumentTree| {
        let bytes = save_docx(doc).expect("save");
        let mut zip = zip::ZipArchive::new(Cursor::new(&bytes[..])).expect("zip");
        zip.by_name("word/styles.xml").is_ok()
    };
    let mut doc = DocumentTree::from_text("plain");
    assert!(has_part(&doc));
    (doc.style_defaults, doc.style_run_defaults) = engine::word_defaults::without_a_styles_part();
    assert!(!has_part(&doc));
}
