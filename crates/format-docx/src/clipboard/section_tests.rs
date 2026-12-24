//! Issue #1207 — the section breaks of a copy, between two documents and
//! through the file.

use super::*;
use crate::clipboard::{ObjectCopier, ObjectPaster, StoryPart};
use crate::test_fixtures::flag_png;
use crate::{build_minimal_docx, read_docx, save_docx};
use engine::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html_with};
use engine::{
    Block, BlockPath, ColumnSpec, DocumentTree, ImageBlob, InlineKind, InlineObject, LogicalPos,
    Paragraph, SectionType,
};

fn text(p: &str) -> Block {
    Block::Paragraph(Paragraph::typed(p))
}

fn names(rid: &str) -> HeaderFooterRefs {
    HeaderFooterRefs {
        default: Some(rid.into()),
        ..Default::default()
    }
}

fn page(width: f32, height: f32) -> PageGeometry {
    PageGeometry {
        width,
        height,
        ..PageGeometry::a4()
    }
}

fn ending(p: &str, section: SectionProps) -> Block {
    let mut p = Paragraph::typed(p);
    p.section_end = Some(Box::new(section));
    Block::Paragraph(p)
}

/// "A one" with a header that holds a picture, "A two" landscape in two
/// columns from right to left, "A three".
fn source() -> DocumentTree {
    let mut doc = DocumentTree::from_blocks(vec![
        ending(
            "A one",
            SectionProps {
                geometry: page(400.0, 500.0),
                header_refs: names("rIdA"),
                ..Default::default()
            },
        ),
        ending(
            "A two",
            SectionProps {
                geometry: page(500.0, 400.0),
                columns: ColumnSpec {
                    count: 2,
                    ..Default::default()
                },
                bidi: true,
                ..Default::default()
            },
        ),
        text("A three"),
    ]);
    doc.body_section.section_type = SectionType::Continuous;
    let mut head = Paragraph::typed("HEAD A \u{FFFC}");
    head.inline_objects = vec![InlineObject {
        at: 7,
        kind: InlineKind::Image {
            rel_id: "rIdP".into(),
            width_emu: 127_000,
            height_emu: 127_000,
            media_key: Some("flag".into()),
            framing: Default::default(),
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    }];
    doc.media.insert(
        "flag".into(),
        ImageBlob {
            data: flag_png().into(),
            content_type: "image/png".into(),
        },
    );
    doc.headers
        .insert("rIdA".into(), vec![Block::Paragraph(head)]);
    doc
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn copied(doc: &DocumentTree, from: LogicalPos, to: LogicalPos) -> String {
    let blocks = doc.slice_blocks(from, to);
    let copier = ObjectCopier::new(doc, &StoryPart::Body);
    to_clipboard_html_with(&blocks, doc, &copier, &[], &|| doc.note_markers()).html
}

fn pasted(doc: &DocumentTree, at: LogicalPos, html: &str) -> DocumentTree {
    let paster = ObjectPaster::new(doc);
    let mut target = HtmlTarget::new(doc)
        .with_object_reader(&paster)
        .taking_breaks(true);
    let blocks = from_html_blocks_into(html, &mut target);
    let adopted = target.finish();
    let mut into = doc.clone();
    into.media.extend(adopted.media);
    into.with_pasted_bands(adopted.bands)
        .paste_fragment(at, &blocks, None)
        .0
}

fn saved(doc: &DocumentTree) -> DocumentTree {
    let bytes = match &doc.source_package {
        Some(_) => save_docx(doc).expect("saves"),
        None => build_minimal_docx(doc).expect("saves"),
    };
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    read_docx(&bytes).expect("reads").document
}

/// Each section: its first paragraph, the size of its pages, its columns, how
/// it begins, and the text of the header it names itself.
fn told(doc: &DocumentTree) -> Vec<String> {
    let one = |s: &engine::Section| {
        let first = doc.blocks[s.start_block as usize].as_paragraph().unwrap();
        let head = s.header_refs.default.as_ref().map(|rid| {
            let blocks = &doc.headers[rid.as_str()];
            blocks[0].as_paragraph().unwrap().text.clone()
        });
        format!(
            "{} | {}x{} | {} {} | {} | {}",
            first.text,
            s.geometry.width,
            s.geometry.height,
            s.columns.count,
            s.bidi,
            s.section_type.token(),
            head.unwrap_or_default(),
        )
    };
    doc.effective_sections().iter().map(one).collect()
}

#[test]
fn between_two_documents_and_through_the_file() {
    let from = source();
    let html = copied(&from, at(0, 0), at(2, 3));
    let mut there = DocumentTree::from_blocks(vec![text("B one")]);
    there.body_section.geometry = page(450.0, 450.0);
    there.body_section.header_refs = names("rIdB");
    there.headers.insert("rIdB".into(), vec![text("HEAD B")]);
    let there = saved(&there);
    let out = pasted(&there, at(0, 5), &html);
    let want = [
        "B oneA one | 400x500 | 1 false | nextPage | HEAD A \u{FFFC}",
        "A two | 500x400 | 2 true | nextPage | ",
        "A t | 450x450 | 1 false | continuous | HEAD B",
    ];
    assert_eq!(told(&out), want);
    let again = saved(&out);
    assert_eq!(told(&again), want);
    /* The picture is in the header there, with its bytes. */
    let rid = again.effective_sections()[0].header_refs.default.clone();
    let head = again.headers[rid.unwrap().as_str()][0]
        .as_paragraph()
        .unwrap();
    let key = head.inline_objects[0].kind.image_media_key().unwrap();
    assert_eq!(&again.media[key].data[..], &flag_png()[..]);
}

#[test]
fn a_header_the_document_has_is_not_there_twice() {
    let doc = saved(&source());
    let html = copied(&doc, at(0, 0), at(2, 7));
    let out = pasted(&doc, at(2, 7), &html);
    assert_eq!(out.headers.len(), 1);
    assert_eq!(out.effective_sections().len(), 5);
    /* A copy of one section says it once, however many show it. */
    let bands = html.matches("data-nge-header=").count();
    assert_eq!(bands, 1, "{html}");
}

#[test]
fn the_page_goes_along_and_nothing_else() {
    let markup = "<w:sectPr w:rsidR=\"00AA11BB\" xmlns:x=\"urn:x\">\
        <w:headerReference w:type=\"default\" r:id=\"rId7\"/>\
        <w:footnotePr><w:numFmt w:val=\"lowerRoman\"/><x:odd/></w:footnotePr>\
        <w:type w:val=\"continuous\"/>\
        <w:pgSz w:w=\"9000\" w:h=\"7000\" w:orient=\"landscape\" x:y=\"z\"/>\
        <w:pgBorders w:offsetFrom=\"page\"><w:top w:val=\"custom\" r:id=\"rId9\"/>\
        <w:left w:val=\"single\" w:sz=\"8\" w:space=\"4\" w:color=\"FF0000\"/></w:pgBorders>\
        <w:lnNumType w:countBy=\"5\"/><w:formProt/>\
        <w:cols w:num=\"2\"><w:col w:w=\"100\"/><w:evil><w:col/></w:evil></w:cols>\
        <w:printerSettings r:id=\"rId3\"/>\
        <w:sectPrChange w:id=\"1\" w:author=\"A\"><w:sectPr><w:cols w:num=\"3\"/></w:sectPr>\
        </w:sectPrChange></w:sectPr>";
    let left = filtered(markup.as_bytes()).unwrap();
    assert_eq!(
        String::from_utf8(left).unwrap(),
        "<w:sectPr><w:footnotePr><w:numFmt w:val=\"lowerRoman\"/></w:footnotePr>\
         <w:pgSz w:w=\"9000\" w:h=\"7000\" w:orient=\"landscape\"/>\
         <w:pgBorders w:offsetFrom=\"page\">\
         <w:left w:val=\"single\" w:sz=\"8\" w:space=\"4\" w:color=\"FF0000\"/></w:pgBorders>\
         <w:lnNumType w:countBy=\"5\"/><w:cols w:num=\"2\"><w:col w:w=\"100\"/></w:cols>\
         </w:sectPr>"
    );
    let section = arriving(markup.as_bytes()).unwrap();
    assert_eq!(section.geometry.width, 450.0);
    assert_eq!(section.columns.count, 2);
    assert!(section.header_refs.is_empty() && section.change.is_none());
}

#[test]
fn what_is_no_section_is_none() {
    let many = format!("<w:sectPr>{}</w:sectPr>", "<w:bidi/>".repeat(1000));
    let deep = format!("<w:sectPr>{}", "<w:cols>".repeat(1000));
    let refused = [
        "",
        "text",
        "<w:p/>",
        "<w:sectPr>",
        "<w:sectPr><w:pgSz w:w=\"1\"",
        "<w:sectPr><w:pgSz></w:cols></w:sectPr>",
        "<!DOCTYPE x [<!ENTITY a \"b\">]><w:p>&a;</w:p>",
        many.as_str(),
        deep.as_str(),
    ];
    for markup in refused {
        assert!(arriving(markup.as_bytes()).is_none(), "{:.60}", markup);
    }
    let long = format!(
        "<w:sectPr><w:pgSz w:w=\"{}\"/></w:sectPr>",
        "9".repeat(5000)
    );
    assert!(arriving(long.as_bytes()).unwrap().source_xml.unwrap().len() < 100);
    /* Whatever the numbers are, the page is one. */
    let wild = "<w:sectPr><w:pgSz w:w=\"-5\" w:h=\"99999999999\"/><w:pgMar w:left=\"900000\"/>\
        <w:cols w:num=\"4000000000\"/></w:sectPr>";
    let section = arriving(wild.as_bytes()).unwrap();
    assert!(section.geometry.width > 0.0 && section.geometry.height < 10_000.0);
    assert!(section.columns.count < 100, "{}", section.columns.count);
}

#[test]
fn a_page_that_lies_brings_its_text() {
    let doc = DocumentTree::from_blocks(vec![text("here")]);
    let html = "<p>one<span data-nge-section=\"!!\" data-nge-break=\"odd\"></span></p>\
        <p>two<span data-nge-section=\"PHc6cC8+\"></span></p><p>three</p>";
    let out = pasted(&doc, at(0, 0), html);
    assert_eq!(out.effective_sections().len(), 1);
    assert_eq!(out.to_plain_text(), "one\ntwo\nthreehere");
    /* A header that is not what its mark says is a text like any other. The
    text behind the break has an empty one then: it shows none, as before. */
    let says = |part: &&Vec<Block>| matches!(&part[..], [Block::Paragraph(p)] if p.text == "said");
    let markup = engine::base64::encode(b"<w:sectPr/>");
    let head = engine::base64::encode("<p>said</p>".as_bytes());
    for (band, count) in [
        (format!("0 cklk {head}"), 1),
        ("0 cklk".to_owned(), 0),
        ("nothing".to_owned(), 0),
        (format!("0 cklk %%{head}"), 0),
    ] {
        let html = format!(
            "<p>one<span data-nge-section=\"{markup}\" data-nge-header=\"{band}\"></span></p><p>two</p>"
        );
        let out = pasted(&doc, at(0, 0), &html);
        assert_eq!(out.effective_sections().len(), 2, "{band}");
        assert_eq!(out.headers.values().filter(says).count(), count, "{band}");
        assert_eq!(out.headers.len(), 2 * count, "{band}");
    }
}
