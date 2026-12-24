//! Files that say something strange open whole, and a save loses nothing of
//! them: two bodies (issue #200), an object mark among the letters (#619), a
//! field in a field's code (#408), a last section without content (#1278) and
//! a comment behind the last paragraph.

use crate::DocxArchive;
use crate::error::DocxWarning;
use crate::opc::archive::read_docx;
use crate::test_fixtures::{package_with_document_xml, zip_entries};
use crate::writer::write_docx;
use engine::{Block, DocumentTree};
use std::io::{Cursor, Read};

const ROOT: &str = concat!(
    r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
    r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
    r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
    r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" "#,
    r#"xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
);
const WIDE: &str = r#"<w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>"#;
const TALL: &str = r#"<w:pgSz w:w="11906" w:h="16838"/>"#;

fn sect(inner: &str) -> String {
    format!("<w:sectPr>{inner}</w:sectPr>")
}

fn paragraph(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

/// `rest` is everything behind the root's start tag, the end tags included.
fn read(rest: &str) -> (String, DocxArchive) {
    let xml =
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n{ROOT}{rest}");
    let archive = read_docx(&package_with_document_xml(&xml, &[])).expect("read");
    (xml, archive)
}

fn saved(archive: &DocxArchive, doc: &DocumentTree) -> (String, DocxArchive) {
    let bytes = write_docx(archive, doc).expect("write");
    let mut xml = String::new();
    zip::ZipArchive::new(Cursor::new(&bytes[..]))
        .expect("zip")
        .by_name("word/document.xml")
        .expect("document part")
        .read_to_string(&mut xml)
        .expect("utf-8");
    (xml, read_docx(&bytes).expect("read again"))
}

/// Reads, and proves that a save without an edit changes nothing.
fn read_and_saved_alike(rest: &str) -> (String, DocxArchive) {
    let (xml, archive) = read(rest);
    assert_eq!(saved(&archive, &archive.document).0, xml);
    (xml, archive)
}

fn words(doc: &DocumentTree) -> Vec<&str> {
    let paragraphs = doc.blocks.iter().filter_map(|b| b.as_paragraph());
    paragraphs.map(|p| p.text.as_str()).collect()
}

/// `(from, to, landscape)` of each section the pages are made of.
fn sections(doc: &DocumentTree) -> Vec<(u32, u32, bool)> {
    let wide = |s: &engine::Section| s.geometry.width > s.geometry.height;
    let row = |s: &engine::Section| (s.start_block, s.end_block, wide(s));
    doc.effective_sections().iter().map(row).collect()
}

#[test]
fn two_bodies_are_read_and_saved_as_one() {
    let first = format!("<w:body>{}{}</w:body>", paragraph("one"), sect(WIDE));
    let second = format!(
        "<w:body>{}{}{}</w:body>",
        paragraph("two"),
        paragraph("three"),
        sect(TALL)
    );
    let (_, archive) = read(&format!("{first}\n{second}</w:document>"));
    let doc = &archive.document;
    assert_eq!(words(doc), ["one", "two", "three"]);
    assert_eq!(sections(doc), [(0, 1, true), (1, 3, false)]);
    assert!(
        matches!(&archive.warnings[..], [DocxWarning::MalformedPart { part, repaired: true, .. }]
            if part == "word/document.xml"),
        "{:?}",
        archive.warnings
    );

    let edited = doc.insert_text(doc.end_of_document(), "!");
    for doc in [doc, &edited] {
        let (xml, again) = saved(&archive, doc);
        assert_eq!(xml.matches("<w:body>").count(), 1, "{xml}");
        assert_eq!(words(&again.document), words(doc));
        assert_eq!(sections(&again.document), sections(doc), "{xml}");
        assert_eq!(again.warnings, []);
    }
}

#[test]
fn a_second_body_without_a_section_continues_the_first() {
    let body = |text| format!("<w:body>{}</w:body>", paragraph(text));
    let (_, archive) = read(&format!("{}{}</w:document>", body("one"), body("two")));
    assert_eq!(words(&archive.document), ["one", "two"]);
    assert_eq!(archive.document.effective_sections().len(), 1);
    let (xml, again) = saved(&archive, &archive.document);
    assert!(
        xml.ends_with(&format!(
            "<w:body>{}{}</w:body></w:document>",
            paragraph("one"),
            paragraph("two")
        )),
        "{xml}"
    );
    assert_eq!(words(&again.document), ["one", "two"]);
}

/// Issue #619 — the letter is no picture: neither in the body nor in a cell.
#[test]
fn an_object_mark_among_the_letters_is_no_object() {
    let odd = paragraph("a\u{FFFC}b");
    let body = format!(
        "<w:body>{odd}<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"900\"/></w:tblGrid><w:tr><w:tc>{odd}</w:tc></w:tr></w:tbl>\
         <w:p><w:r><w:t><![CDATA[x < y]]>\u{FFFC}</w:t></w:r></w:p>{}</w:body></w:document>",
        sect(TALL)
    );
    let (_, archive) = read_and_saved_alike(&body);
    engine::check_object_marks(&archive.document).expect("one mark, one object");
    engine::check_text_offsets(&archive.document).expect("offsets");
    assert_eq!(words(&archive.document), ["ab", "x < y"]);

    /* An edited paragraph keeps its words. */
    let doc = &archive.document;
    let edited = doc.insert_text(doc.end_of_document(), "!");
    let (_, again) = saved(&archive, &edited);
    assert_eq!(words(&again.document), ["ab", "x < y!"]);
}

fn fld(kind: &str) -> String {
    format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#)
}

fn code(text: &str) -> String {
    format!(r#"<w:r><w:instrText xml:space="preserve">{text}</w:instrText></w:r>"#)
}

/// Issue #408 — `IF { MERGEFIELD Sex } …` written from the model is a field
/// with a field in its code again, not a field with braces in it.
#[test]
fn a_field_in_a_fields_code_is_written_as_a_field() {
    let field = [
        fld("begin"),
        code(" IF "),
        fld("begin"),
        code(" MERGEFIELD Sex "),
        fld("separate"),
        "<w:r><w:t>«Sex»</w:t></w:r>".to_string(),
        fld("end"),
        code(" = \"m\" \"Mr\" \"Ms\" "),
        fld("separate"),
        "<w:r><w:t>Ms</w:t></w:r>".to_string(),
        fld("end"),
    ]
    .concat();
    let body = format!(
        "<w:body><w:p>{field}</w:p>{}</w:body></w:document>",
        sect(TALL)
    );
    let (_, archive) = read_and_saved_alike(&body);
    let instruction = "IF { MERGEFIELD Sex } = \"m\" \"Mr\" \"Ms\"";

    /* A pasted copy has the model only, no source. */
    let mut doc = archive.document.clone();
    let Some(Block::Paragraph(p)) = doc.blocks.get(0) else {
        panic!("a paragraph");
    };
    let mut p = p.clone();
    assert_eq!(p.fields[0].instruction, instruction);
    p.source_xml = None;
    p.source_markup = None;
    p.fields[0].source = None;
    doc.blocks.set(0, Block::Paragraph(p));

    let (xml, again) = saved(&archive, &doc);
    assert_eq!(xml.matches("\"begin\"").count(), 2, "{xml}");
    assert_eq!(xml.matches("\"end\"").count(), 2, "{xml}");
    assert!(!xml.contains(['{', '}']), "{xml}");
    let p = again.document.blocks[0].as_paragraph().expect("p");
    assert_eq!(p.text, "Ms");
    assert_eq!(p.fields[0].instruction, instruction);
}

/// Issue #408 — a picture or a note mark inside a field's code is the code's:
/// Word does not show it, and a save leaves it where it is.
#[test]
fn what_stands_in_a_fields_code_is_not_on_the_page() {
    let picture = concat!(
        "<w:r><w:drawing><wp:inline><wp:extent cx=\"914400\" cy=\"914400\"/><wp:docPr id=\"7\" name=\"P\"/>",
        "<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">",
        "<pic:pic><pic:blipFill><a:blip r:embed=\"rId9\"/></pic:blipFill></pic:pic>",
        "</a:graphicData></a:graphic></wp:inline></w:drawing></w:r>",
    );
    let field = [
        fld("begin"),
        code(" IF 1 = 1 \""),
        picture.to_string(),
        "<w:r><w:footnoteReference w:id=\"2\"/></w:r>".to_string(),
        code("\" \"no\" "),
        fld("separate"),
        "<w:r><w:t>yes</w:t></w:r>".to_string(),
        fld("end"),
    ]
    .concat();
    let body = format!(
        "<w:body><w:p>{field}</w:p>{}</w:body></w:document>",
        sect(TALL)
    );
    let (xml, archive) = read_and_saved_alike(&body);
    let p = archive.document.blocks[0].as_paragraph().expect("p");
    assert_eq!((p.text.as_str(), p.inline_objects.len()), ("yes", 0));

    let doc = &archive.document;
    let edited = doc.insert_text(doc.end_of_document(), " or no");
    let (after, _) = saved(&archive, &edited);
    let code_of = |xml: &str| {
        let from = xml.find("\"begin\"").expect("begin");
        let to = xml.find("\"separate\"").expect("separate");
        xml[from..to].to_string()
    };
    assert_eq!(code_of(&after), code_of(&xml));
}

/// Issue #1278 — the last paragraph ends a section, and the body's own
/// `<w:sectPr>` behind it has no content: both stay, also after an edit.
#[test]
fn a_last_section_without_content_stays() {
    let ends = |text: &str, inner: &str| {
        format!(
            "<w:p><w:pPr>{}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>",
            sect(inner)
        )
    };
    for last in [sect(TALL), String::new()] {
        let body = format!("<w:body>{}{last}</w:body></w:document>", ends("one", WIDE));
        let (_, archive) = read_and_saved_alike(&body);
        let doc = &archive.document;
        assert_eq!(sections(doc), [(0, 1, true)], "the empty one makes no page");

        let edited = doc.insert_text(doc.end_of_document(), "!");
        let (xml, again) = saved(&archive, &edited);
        assert!(
            xml.ends_with(&format!("</w:p>{last}</w:body></w:document>")),
            "{xml}"
        );
        assert_eq!(xml.matches("landscape").count(), 1, "{xml}");
        assert_eq!(sections(&again.document), [(0, 1, true)]);

        /* What is written behind it stands in the last section. */
        let more = doc.split_paragraph(doc.end_of_document());
        let (xml, again) = saved(&archive, &more);
        assert_eq!(sections(&again.document), sections(&more), "{xml}");
    }
}

/// A comment or a processing instruction behind the last block stays.
#[test]
fn a_comment_at_the_end_of_the_part_stays() {
    let text = paragraph("one");
    let section = sect(TALL);
    for rest in [
        format!("<w:body>{text}{section}</w:body></w:document>\n<!-- made by hand -->"),
        format!("<w:body>{text}{section}<!-- a --></w:body><?b c?></w:document>"),
        format!("<w:body>{text}<!-- a --></w:body></w:document>"),
    ] {
        let (_, archive) = read_and_saved_alike(&rest);
        let doc = &archive.document;
        let edited = doc.insert_text(doc.end_of_document(), "!");
        let (xml, _) = saved(&archive, &edited);
        let tail = &rest[rest.find("</w:p>").expect("p")..];
        assert!(xml.ends_with(tail), "{xml}");
    }
}

fn styles(inner: &str) -> String {
    format!(
        r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">{inner}</w:styles>"#
    )
}

/// `body` beside a `word/styles.xml` that holds `inner`; what a save of
/// `edit`'s document writes into that part.
fn styles_saved(
    inner: &str,
    edit: impl Fn(&DocumentTree) -> DocumentTree,
) -> (String, DocxArchive) {
    let part = styles(inner);
    let xml = format!(
        "{ROOT}<w:body>{}{}</w:body></w:document>",
        paragraph("one"),
        sect(TALL)
    );
    let docx = package_with_document_xml(&xml, &[("word/styles.xml", part.as_bytes())]);
    let archive = read_docx(&docx).expect("read");
    let bytes = write_docx(&archive, &edit(&archive.document)).expect("write");
    let mut saved = String::new();
    zip::ZipArchive::new(Cursor::new(&bytes[..]))
        .expect("zip")
        .by_name("word/styles.xml")
        .expect("styles part")
        .read_to_string(&mut saved)
        .expect("utf-8");
    (saved, read_docx(&bytes).expect("read again"))
}

fn bold(doc: &DocumentTree, id: &str) -> DocumentTree {
    let bold = engine::SpanStyle {
        bold: Some(true),
        ..Default::default()
    };
    doc.modify_style(id, None, Some(bold), None, None)
}

/// Issue #659 — a changed style keeps what its start tag says, also where its
/// children cannot be taken apart; and an empty `<w:docDefaults/>` gets no
/// second one beside it.
#[test]
fn a_changed_style_keeps_its_own_start_tag() {
    let empty = r#"<w:style w:type="paragraph" w:customStyle="1" w:styleId="Lead"/>"#;
    let kept = r#"<w:name w:val="Lead"/><w:link w:val="LeadChar"/><w:rsid w:val="00AB12CD"/>"#;
    let noted = format!(
        r#"<w:style w:type="paragraph" w:customStyle="1" w:styleId="Lead"><!-- a --><?b?>{kept}</w:style>"#
    );
    for (style, kept) in [(empty, ""), (&noted, kept)] {
        let (saved, again) = styles_saved(style, |doc| bold(doc, "Lead"));
        assert!(saved.contains(kept), "{saved}");
        assert_eq!(saved.matches(r#"w:customStyle="1""#).count(), 1, "{saved}");
        assert_eq!(saved.matches(r#"w:styleId="Lead""#).count(), 1, "{saved}");
        assert_eq!(
            again.document.styles["Lead"].run.bold,
            Some(true),
            "{saved}"
        );
    }

    let (saved, again) = styles_saved("<w:docDefaults/>", |doc| {
        let mut doc = doc.clone();
        doc.style_run_defaults.italic = Some(true);
        doc.styles_dirty = true;
        doc
    });
    assert_eq!(saved.matches("<w:docDefaults").count(), 1, "{saved}");
    assert_eq!(again.document.style_run_defaults.italic, Some(true));
}

/// Issue #640 — a style that names no type is a paragraph's, one of a type
/// nobody knows is none; and what an earlier element of an id claimed goes
/// with it.
#[test]
fn a_style_without_a_type_is_a_paragraph_style() {
    let read = |inner: &str| crate::parts::styles::parse_styles_xml(styles(inner).as_bytes());
    let first = r#"<w:style w:styleId="Plain" w:default="1"><w:name w:val="Plain"/></w:style>"#;
    let table = read(&format!(
        r#"{first}<w:style w:type="odd" w:styleId="Odd"/>"#
    ))
    .expect("read");
    assert_eq!(
        table.by_id["Plain"].kind,
        crate::parts::styles::StyleKind::Paragraph
    );
    assert_eq!(table.default_paragraph.as_deref(), Some("Plain"));
    assert!(!table.by_id.contains_key("Odd"));

    let later = r#"<w:style w:type="character" w:styleId="Plain"/>"#;
    let table = read(&format!("{first}{later}")).expect("read");
    assert_eq!(table.default_paragraph, None);
}

/// Issue #659 — a paragraph with two `<w:jc>` shows the second; a change is
/// not undone by it.
#[test]
fn a_change_is_not_undone_by_a_repeated_child() {
    let odd = "<w:p><w:pPr><w:jc w:val=\"center\"/><w:keepNext/><w:jc w:val=\"right\"/></w:pPr><w:r><w:t>one</w:t></w:r></w:p>";
    let body = format!("<w:body>{odd}{}</w:body></w:document>", sect(TALL));
    let (_, archive) = read_and_saved_alike(&body);
    let doc = &archive.document;
    let alignment = |doc: &DocumentTree| {
        doc.blocks[0]
            .as_paragraph()
            .and_then(|p| p.props.alignment)
            .expect("alignment")
    };
    assert_eq!(alignment(doc), engine::Alignment::End);

    let at = doc.end_of_document();
    let justified = doc.set_alignment(at.clone(), at, engine::Alignment::Justify);
    let (xml, again) = saved(&archive, &justified);
    assert_eq!(
        alignment(&again.document),
        engine::Alignment::Justify,
        "{xml}"
    );
    assert_eq!(xml.matches("<w:jc ").count(), 1, "{xml}");
    assert!(xml.contains("<w:keepNext/>"), "{xml}");
}

/// Issue #640 — a toggle counts only where a save can change it.
#[test]
fn a_setting_counts_as_a_child_of_the_root_only() {
    let part = concat!(
        r#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
        r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">"#,
        r#"<mc:AlternateContent><mc:Choice Requires="w14"><w:trackRevisions/></mc:Choice></mc:AlternateContent>"#,
        r#"<w:evenAndOddHeaders/><w:footnotePr><w:numFmt w:val="lowerRoman"/></w:footnotePr>"#,
        r#"<w:compat><w:mirrorMargins/><w:doNotExpandShiftReturn/>"#,
        r#"<w:compatSetting w:name="compatibilityMode" w:uri="u" w:val="14"/></w:compat>"#,
        r#"<w:autoHyphenation/></w:settings>"#,
    );
    let read = crate::parts::settings::parse_settings_xml(part.as_bytes()).expect("read");
    assert!(!read.track_revisions && !read.mirror_margins);
    assert!(read.even_and_odd_headers && read.auto_hyphenation);
    assert!(read.do_not_expand_shift_return);
    assert_eq!(read.compatibility_mode, Some(14));
    assert!(read.footnote_props != Default::default());
}

/// A header that several ids name is read once and shown for each of them, up
/// to a bound a file cannot pass; what is left out of the model stays in the
/// file.
#[test]
fn a_header_that_many_ids_name_costs_no_more_than_a_bound() {
    let shown = |ids: usize, text: &str| {
        let body: String = (1..=ids)
            .map(|n| {
                format!(
                    "<w:p><w:pPr><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId{n}\"/>\
                     {TALL}</w:sectPr></w:pPr></w:p>"
                )
            })
            .collect();
        let xml = format!(
            "{ROOT}<w:body>{body}{}{}</w:body></w:document>",
            paragraph("end"),
            sect(TALL)
        );
        let base = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let rows: String = (1..=ids)
            .map(|n| {
                format!(
                    "<Relationship Id=\"rId{n}\" Type=\"{base}/header\" Target=\"header1.xml\"/>"
                )
            })
            .collect();
        let list = |rows: &str| {
            format!(
                "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rows}</Relationships>"
            )
        };
        let package = list(&format!(
            "<Relationship Id=\"rId1\" Type=\"{base}/officeDocument\" Target=\"word/document.xml\"/>"
        ));
        let header = format!(
            "<w:hdr xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">{}</w:hdr>",
            paragraph(text)
        );
        let docx = zip_entries(vec![
            (
                "[Content_Types].xml",
                b"<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
                  <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
                  <Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>",
            ),
            ("_rels/.rels", package.as_bytes()),
            ("word/document.xml", xml.as_bytes()),
            ("word/_rels/document.xml.rels", list(&rows).as_bytes()),
            ("word/header1.xml", header.as_bytes()),
        ]);
        let archive = read_docx(&docx).expect("read");
        assert_eq!(saved(&archive, &archive.document).0, xml);
        archive.document.headers.len()
    };
    assert_eq!(shown(5, "same"), 5);
    /* Of eleven headers of 4 MiB each, the first and seven more. */
    assert_eq!(shown(11, &"x".repeat(4 << 20)), 8);
}
