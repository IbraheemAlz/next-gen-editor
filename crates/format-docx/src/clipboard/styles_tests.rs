//! Issue #1301 — the definition of a style crosses the clipboard with all its
//! file says of it, and is saved in the document it was pasted into.

use super::*;
use crate::test_fixtures::docx_of;
use crate::{build_minimal_docx, read_docx, save_docx};
use engine::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html_with};
use engine::html_object::ObjectReader;
use engine::numbering::NumFmt;
use engine::{Block, Paragraph, TableRegion};
use std::io::{Cursor, Read};

const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A file with `body`, the definitions `styles` behind a `Normal`, and `lists`.
fn file(body: &str, styles: &str, lists: &str) -> Vec<u8> {
    let document = format!("<w:document {W}><w:body>{body}<w:sectPr/></w:body></w:document>");
    let styles = format!(
        "<w:styles {W} xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\">\
         <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
         <w:name w:val=\"Normal\"/><w:qFormat/></w:style>{styles}</w:styles>"
    );
    let lists = format!("<w:numbering {W}>{lists}</w:numbering>");
    let relations = [
        ("rId1", format!("{REL}/styles"), "styles.xml"),
        ("rId2", format!("{REL}/numbering"), "numbering.xml"),
    ];
    let relations: Vec<_> = relations
        .iter()
        .map(|(i, t, p)| (*i, t.as_str(), *p))
        .collect();
    let parts = [
        ("word/styles.xml", styles.as_bytes()),
        ("word/numbering.xml", lists.as_bytes()),
    ];
    docx_of(&document, &parts, &relations)
}

fn read(docx: &[u8]) -> DocumentTree {
    read_docx(docx).expect("a document").document
}

fn line(style: &str, text: &str) -> String {
    format!("<w:p><w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
}

/// All of `from`, copied, at the end of `into`.
fn pasted(from: &DocumentTree, into: &DocumentTree) -> DocumentTree {
    let blocks: Vec<Block> = from.blocks.iter().cloned().collect();
    let copier = ObjectCopier::new(from, &StoryPart::Body);
    let html = to_clipboard_html_with(&blocks, from, &copier, &[], &|| from.note_markers()).html;
    pasted_html(&html, into)
}

fn pasted_html(html: &str, into: &DocumentTree) -> DocumentTree {
    let paster = ObjectPaster::new(into);
    let mut target = HtmlTarget::new(into).with_object_reader(&paster);
    let blocks = from_html_blocks_into(html, &mut target);
    let came = target.finish();
    let mut doc = into.clone();
    if let Some(styled) = &came.styled {
        doc.adopt_styles_of(styled);
    }
    if let Some(numbering) = came.numbering {
        doc.numbering = numbering;
    }
    doc.media.extend(came.media);
    for mut block in blocks {
        if let Block::Paragraph(p) = &mut block {
            p.dirty = true;
        }
        doc.blocks.push_back(block);
    }
    doc
}

fn saved(doc: &DocumentTree) -> Vec<u8> {
    let bytes = match &doc.source_package {
        Some(_) => save_docx(doc).expect("saves"),
        None => build_minimal_docx(doc).expect("saves"),
    };
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    bytes
}

fn styles_part(docx: &[u8]) -> String {
    let mut package = zip::ZipArchive::new(Cursor::new(docx)).expect("a package");
    let mut part = String::new();
    let mut file = package.by_name("word/styles.xml").expect("a styles part");
    file.read_to_string(&mut part).expect("text");
    part
}

/// The definition of the style named `name` in the saved file.
fn definition(docx: &[u8], name: &str) -> String {
    let part = styles_part(docx);
    let name = format!("<w:name w:val=\"{name}\"/>");
    let mut all = part
        .split_inclusive("</w:style>")
        .filter(|s| s.contains(&name));
    let one = all.next().unwrap_or_else(|| panic!("no {name} in {part}"));
    assert_eq!(all.next(), None, "{name} twice");
    one[one.find("<w:style ").expect("a style")..].to_owned()
}

fn style_named(doc: &DocumentTree, name: &str) -> engine::ParagraphStyle {
    let found = doc.styles.values().find(|s| s.name == name);
    found.unwrap_or_else(|| panic!("no {name}")).clone()
}

const OFFER: &str = "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Style1\">\
     <w:name w:val=\"Offer heading\"/><w:basedOn w:val=\"Base\"/><w:next w:val=\"Text\"/>\
     <w:uiPriority w:val=\"12\"/><w:qFormat/><w:rsid w:val=\"00AA00AA\"/>\
     <w:pPr><w:keepNext/><w:suppressAutoHyphens/><w:spacing w:before=\"240\"/></w:pPr>\
     <w:rPr><w:color w:val=\"1F4E79\"/><w:sz w:val=\"40\"/>\
     <w14:ligatures w14:val=\"standard\"/></w:rPr></w:style>\
     <w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Base\">\
     <w:name w:val=\"Offer base\"/><w:basedOn w:val=\"Normal\"/>\
     <w:rPr><w:i/></w:rPr></w:style>\
     <w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Text\">\
     <w:name w:val=\"Offer text\"/><w:basedOn w:val=\"Normal\"/>\
     <w:pPr><w:ind w:left=\"567\"/></w:pPr></w:style>";

/// What this editor does not know of a style is in the saved file too; only
/// what is called otherwise there is another.
#[test]
fn the_whole_definition_is_saved() {
    let from = read(&file(&line("Style1", "Our offer"), OFFER, ""));
    let taken = "<w:style w:type=\"paragraph\" w:styleId=\"Style1\"><w:name w:val=\"Minutes\"/>\
         </w:style>";
    let into = read(&file(&line("Style1", "Minutes"), taken, ""));
    let doc = pasted(&from, &into);
    let docx = saved(&doc);
    let offer = definition(&docx, "Offer heading");
    for said in [
        "w:customStyle=\"1\" w:styleId=\"Offerheading\"",
        "<w:basedOn w:val=\"Base\"/><w:next w:val=\"Text\"/><w:uiPriority w:val=\"12\"/><w:qFormat/>",
        "<w:keepNext/><w:suppressAutoHyphens/><w:spacing w:before=\"240\"/>",
        "<w:color w:val=\"1F4E79\"/><w:sz w:val=\"40\"/><w14:ligatures w14:val=\"standard\"/>",
        "xmlns:w14=",
    ] {
        assert!(offer.contains(said), "{said} in {offer}");
    }
    assert!(!offer.contains("w:rsid"), "of that file alone: {offer}");
    definition(&docx, "Offer base");
    definition(&docx, "Offer text");
    /* The document's own keeps its bytes. */
    assert!(styles_part(&docx).contains(taken));
    /* Read again, all is as it was before it was saved. */
    let again = read(&docx);
    assert_eq!(again.blocks.len(), 2);
    let offer = style_named(&again, "Offer heading");
    assert_eq!(offer.run.font_size, Some(20.0));
    assert_eq!(offer.based_on, Some(style_named(&again, "Offer base").id));
    let last = again
        .blocks
        .last()
        .and_then(Block::as_paragraph)
        .expect("text");
    assert_eq!(last.style_id, Some(offer.id));
    /* A document without a file of its own is saved the same way. */
    let docx = saved(&pasted(&from, &DocumentTree::new_document()));
    let offer = definition(&docx, "Offer heading");
    assert!(offer.contains("<w:suppressAutoHyphens/>"), "{offer}");
    assert!(offer.contains("w:styleId=\"Style1\""), "{offer}");
}

/// What is changed here is written into what came along.
#[test]
fn a_change_goes_into_the_definition() {
    let from = read(&file(&line("Style1", "Our offer"), OFFER, ""));
    let doc = pasted(&from, &DocumentTree::new_document());
    let id = style_named(&doc, "Offer heading").id;
    let change = engine::StyleChange {
        run: Some(engine::SpanStyle {
            font_size: Some(9.0),
            ..Default::default()
        }),
        name: Some("Tender heading".into()),
        ..Default::default()
    };
    let doc = doc.try_change_style(&id, change).expect("changes");
    let docx = saved(&doc.expect("another document"));
    let tender = definition(&docx, "Tender heading");
    assert!(tender.contains("<w:sz w:val=\"18\"/>"), "{tender}");
    assert!(!tender.contains("<w:sz w:val=\"40\"/>"), "{tender}");
    assert!(tender.contains("<w:suppressAutoHyphens/>"), "{tender}");
    /* And on into a third document. */
    let docx = saved(&pasted(&read(&docx), &DocumentTree::new_document()));
    let tender = definition(&docx, "Tender heading");
    assert!(tender.contains("<w:suppressAutoHyphens/>"), "{tender}");
    assert!(tender.contains("<w:sz w:val=\"18\"/>"), "{tender}");
}

/// A table style that is none of Word's has nobody else to write it.
#[test]
fn a_table_style_is_saved_with_its_parts() {
    let table = "<w:style w:type=\"table\" w:customStyle=\"1\" w:styleId=\"OfferTable\">\
         <w:name w:val=\"Offer table\"/><w:basedOn w:val=\"TableBase\"/><w:uiPriority w:val=\"99\"/>\
         <w:tblPr><w:tblStyleRowBandSize w:val=\"1\"/></w:tblPr>\
         <w:tblStylePr w:type=\"firstRow\"><w:rPr><w:b/></w:rPr><w:tblPr/><w:tcPr>\
         <w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"DDEEFF\"/></w:tcPr></w:tblStylePr></w:style>\
         <w:style w:type=\"table\" w:customStyle=\"1\" w:styleId=\"TableBase\">\
         <w:name w:val=\"Offer grid\"/><w:tblPr><w:tblBorders>\
         <w:top w:val=\"single\" w:sz=\"8\" w:space=\"0\" w:color=\"112233\"/></w:tblBorders></w:tblPr>\
         </w:style>";
    let body = "<w:tbl><w:tblPr><w:tblStyle w:val=\"OfferTable\"/><w:tblW w:w=\"5000\" w:type=\"dxa\"/>\
         <w:tblLook w:val=\"04A0\" w:firstRow=\"1\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"5000\"/>\
         </w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"5000\" w:type=\"dxa\"/></w:tcPr>\
         <w:p><w:r><w:t>Cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>";
    let from = read(&file(body, table, ""));
    for into in [DocumentTree::new_document(), read(&file("<w:p/>", "", ""))] {
        let docx = saved(&pasted(&from, &into));
        let offer = definition(&docx, "Offer table");
        assert!(offer.contains("w:fill=\"DDEEFF\""), "{offer}");
        assert!(definition(&docx, "Offer grid").contains("w:color=\"112233\""));
        let again = read(&docx);
        let in_style = again.blocks.iter().find_map(|b| match b {
            Block::Table(t) => t.props.table_style_id.clone(),
            Block::Paragraph(_) => None,
        });
        let style = &again.table_styles[&in_style.expect("in a style")];
        let source = &from.table_styles["OfferTable"];
        assert_eq!((&style.name, &style.parts), (&source.name, &source.parts));
        assert!(style.parts.contains_key(&TableRegion::FirstRow));
        let base = &again.table_styles[style.based_on.as_deref().expect("a parent")];
        assert_eq!(
            base.table_borders,
            from.table_styles["TableBase"].table_borders
        );
    }
}

/// The list of a style is one of the document's own in the saved file, and
/// its level names the style there.
#[test]
fn a_numbered_style_is_saved_with_its_list() {
    let style = "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Clause\">\
         <w:name w:val=\"Clause\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:numPr>\
         <w:numId w:val=\"3\"/></w:numPr></w:pPr></w:style>";
    let list = "<w:abstractNum w:abstractNumId=\"7\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/>\
         <w:numFmt w:val=\"upperRoman\"/><w:pStyle w:val=\"Clause\"/><w:lvlText w:val=\"%1)\"/>\
         <w:lvlJc w:val=\"left\"/></w:lvl></w:abstractNum>\
         <w:num w:numId=\"3\"><w:abstractNumId w:val=\"7\"/></w:num>";
    let from = read(&file(&line("Clause", "One"), style, list));
    /* Number three is another list here. */
    let own = "<w:abstractNum w:abstractNumId=\"1\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/>\
         <w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/><w:lvlJc w:val=\"left\"/></w:lvl>\
         </w:abstractNum><w:num w:numId=\"3\"><w:abstractNumId w:val=\"1\"/></w:num>";
    let item = "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"3\"/></w:numPr></w:pPr>\
         <w:r><w:t>Own</w:t></w:r></w:p>";
    for into in [DocumentTree::new_document(), read(&file(item, "", own))] {
        let again = read(&saved(&pasted(&from, &into)));
        let clause = style_named(&again, "Clause");
        let num = clause
            .para
            .list_item
            .and_then(|item| item.num_id)
            .expect("a list");
        let level = again.numbering.level_for(num, 0).expect("a level");
        assert_eq!(
            (&level.num_fmt, level.lvl_text.as_str()),
            (&NumFmt::UpperRoman, "%1)")
        );
        assert_eq!(level.style.as_ref(), Some(&clause.id));
        let last = again
            .blocks
            .last()
            .and_then(Block::as_paragraph)
            .expect("text");
        assert_eq!(last.list_item.map(|item| item.num_id), Some(num));
        if into.source_package.is_some() {
            let first = again.blocks[0].as_paragraph().expect("text");
            assert_eq!(first.list_item.map(|item| item.num_id), Some(3));
            let level = again.numbering.level_for(3, 0).expect("a level");
            assert_eq!(level.num_fmt, NumFmt::Decimal);
        }
    }
}

/// The text in a text box is in its styles too.
#[test]
fn the_text_of_a_text_box_brings_its_styles() {
    let text = line("Style1", "In a box");
    let body = format!(
        "<w:p><w:r><mc:AlternateContent \
         xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
         xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">\
         <mc:Choice Requires=\"wps\"><w:drawing><wp:inline><wp:extent cx=\"1800000\" cy=\"900000\"/>\
         <wp:docPr id=\"1\" name=\"Box\"/><a:graphic><a:graphicData \
         uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp>\
         <wps:cNvSpPr txBox=\"1\"/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/>\
         <a:ext cx=\"1800000\" cy=\"900000\"/></a:xfrm><a:prstGeom prst=\"rect\"/></wps:spPr>\
         <wps:txbx><w:txbxContent>{text}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp>\
         </a:graphicData></a:graphic></wp:inline></w:drawing></mc:Choice></mc:AlternateContent>\
         </w:r></w:p>"
    );
    let from = read(&file(&body, OFFER, ""));
    let taken = "<w:style w:type=\"paragraph\" w:styleId=\"Style1\"><w:name w:val=\"Minutes\"/>\
         </w:style>";
    let into = read(&file(&line("Style1", "Minutes"), taken, ""));
    let again = read(&saved(&pasted(&from, &into)));
    let offer = style_named(&again, "Offer heading").id;
    let boxed = again
        .blocks
        .last()
        .and_then(Block::as_paragraph)
        .expect("text");
    let story = boxed.inline_objects[0].stories().next().expect("its text");
    let inside = story.body[0].as_paragraph().expect("text");
    assert_eq!(
        (inside.text.as_str(), inside.style_id.as_ref()),
        ("In a box", Some(&offer))
    );
}

/// What a page can put into the attribute is a definition or nothing.
#[test]
fn hostile_definitions_stay_out() {
    let sheet = |inside: &str| format!("<w:styles {W} xmlns:r=\"{REL}\">{inside}</w:styles>");
    let evil = "<w:style w:type=\"paragraph\" w:styleId=\"Evil\"><w:name w:val=\"Evil\"/>\
         <w:pPr><w:pStyle w:val=\"Evil\"/><w:sectPr/><w:rPr><w:b/></w:rPr></w:pPr>\
         <w:rPr><w:rStyle w:val=\"Evil\"/><w:b/></w:rPr>\
         <w:p><w:r><w:instrText>INCLUDETEXT x</w:instrText></w:r></w:p>\
         <w:altChunk r:id=\"rId9\"/><w:tblPr><w:control r:id=\"rId8\"/></w:tblPr></w:style>";
    let second = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"One\"><w:name \
         w:val=\"One\"/></w:style><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Two\">\
         <w:name w:val=\"Two\"/></w:style>";
    let nameless = "<w:style w:type=\"paragraph\"><w:name w:val=\"Nobody\"/></w:style>";
    let whole = sheet(&[evil, second, nameless, "<w:latentStyles/><w:docDefaults/>"].concat());
    let package = |styles: String| {
        let (main, parts) =
            super::styles::packed(styles.into_bytes(), None, NsFamily::Transitional);
        super::package(main, &parts, Vec::new()).expect("a package")
    };
    let into = DocumentTree::new_document();
    let doc = ObjectPaster::new(&into)
        .styles(&package(whole))
        .expect("styles");
    let xml = doc.styles["Evil"]
        .source_xml
        .clone()
        .expect("its definition");
    assert!(xml.contains("<w:rPr><w:b/></w:rPr>"), "{xml}");
    for none in [
        "sectPr",
        "pStyle",
        "rStyle",
        "<w:p>",
        "instrText",
        "altChunk",
        "control",
        "r:id",
    ] {
        assert!(!xml.contains(none), "{none} in {xml}");
    }
    /* No style that is pasted is the default one. */
    let html = |id: &str, bytes: &[u8]| {
        let payload = engine::base64::encode(bytes);
        format!(
            "<p data-nge-styles=\"{payload}\" data-nge-style=\"{id}\" \
             data-nge-style-name=\"{id}\">x</p>"
        )
    };
    let docx = saved(&pasted_html(&html("One", &package(sheet(second))), &into));
    assert!(!definition(&docx, "One").contains("w:default"));
    let again = read(&docx);
    let defaults = again.styles.values().filter(|s| s.is_default).count();
    assert_eq!((defaults, again.styles["Normal"].is_default), (1, true));
    /* Text in a definition, a second root, a type declaration: nothing of it. */
    let bomb = format!("<!DOCTYPE x [<!ENTITY a \"b\">]>{}", sheet(evil));
    for broken in [
        sheet("<w:style>text</w:style>"),
        bomb,
        sheet("<w:style>"),
        String::new(),
    ] {
        assert!(ObjectPaster::new(&into).styles(&package(broken)).is_none());
    }
    assert!(ObjectPaster::new(&into).styles(b"no package").is_none());
    /* Nor of a package too large to be read. */
    let large = package(sheet(
        &"<w:style w:type=\"paragraph\" w:styleId=\"A\"/>".repeat(60_000),
    ));
    assert!(large.len() < 256 << 10, "small while it is packed");
    let doc = pasted_html(&html("A", &large), &into);
    let last = doc
        .blocks
        .last()
        .and_then(Block::as_paragraph)
        .expect("text");
    assert_eq!((last.text.as_str(), last.style_id.as_ref()), ("x", None));
}

/// A definition in a snapshot that is none is as if it were not there.
#[test]
fn a_broken_definition_is_written_from_what_it_says() {
    let mut doc = DocumentTree::from_blocks([Block::Paragraph(Paragraph {
        style_id: Some("Mine".into()),
        text: "x".into(),
        ..Default::default()
    })]);
    for xml in [
        "",
        "text",
        "<w:style w:styleId=\"Mine\">",
        "<w:style w:type=\"paragraph\" w:styleId=\"Mine\"/><w:style w:styleId=\"B\"/>",
        "</w:styles><w:styles>",
    ] {
        let style = engine::ParagraphStyle {
            id: "Mine".into(),
            name: "Mine".into(),
            source_xml: Some(xml.into()),
            ..Default::default()
        };
        doc.styles.insert(style.id.clone(), style);
        let again = read(&saved(&doc));
        assert_eq!(again.styles["Mine"].name, "Mine", "{xml}");
        assert_eq!(again.styles.len(), 1, "{xml}");
    }
}
