use super::*;
use crate::test_fixtures::{
    chart_part_xml, chart_run_xml, docx_of, docx_with_charts, flag_png, line_plot_xml, shapes_docx,
};
use crate::{build_minimal_docx, read_docx};
use engine::drawing::Drawing;
use engine::html_object::{ObjectReader, PastedObject, travels_whole};
use engine::{Block, DocumentTree, ImageBlob, Paragraph};

const HEAD: &str = "<w:document \
    xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
    xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
    xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
    xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
    xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" \
    xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" \
    xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
    xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\" \
    xmlns:wpg=\"http://schemas.microsoft.com/office/word/2010/wordprocessingGroup\" \
    xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" \
    xmlns:w10=\"urn:schemas-microsoft-com:office:word\"><w:body>";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A document whose one paragraph holds `run`.
fn document_xml(run: &str) -> String {
    format!("{HEAD}<w:p>{run}</w:p></w:body></w:document>")
}

fn doc_of(run: &str) -> DocumentTree {
    read(&docx_of(&document_xml(run), &[], &[]))
}

fn read(docx: &[u8]) -> DocumentTree {
    read_docx(docx).expect("a document").document
}

/// A document that says `text`.
fn said(text: &str) -> DocumentTree {
    DocumentTree::from_blocks([Block::Paragraph(Paragraph {
        text: text.into(),
        ..Default::default()
    })])
}

/// The objects of `doc` that travel whole.
fn objects(doc: &DocumentTree) -> Vec<InlineObject> {
    let mut out = Vec::new();
    engine::fields::for_each_paragraph_deep(&doc.blocks, &mut |_, p| {
        let mine = p.inline_objects.iter().filter(|o| travels_whole(&o.kind));
        out.extend(mine.cloned());
    });
    out
}

fn payload(doc: &DocumentTree, object: &InlineObject) -> Vec<u8> {
    let copier = ObjectCopier::new(doc, &StoryPart::Body);
    copier.object(object).expect("it travels")
}

fn paste_into(target: &DocumentTree, payload: &[u8]) -> Option<PastedObject> {
    ObjectPaster::new(target).object(payload, &|name| target.media.contains_key(name))
}

/// `target` with the pasted `object` in a new first paragraph.
fn with_object(target: &DocumentTree, pasted: PastedObject) -> DocumentTree {
    let mut doc = target.clone();
    doc.blocks.push_front(Block::Paragraph(Paragraph {
        text: "\u{FFFC}".into(),
        inline_objects: vec![pasted.object],
        dirty: true,
        ..Default::default()
    }));
    doc.media.extend(pasted.parts);
    let mut charts = doc.charts.as_deref().cloned().unwrap_or_default();
    charts.extend(pasted.charts);
    doc.charts = Some(std::sync::Arc::new(charts));
    doc
}

/// Save `doc` and open it again.
fn reopened(doc: &DocumentTree) -> DocumentTree {
    let bytes = match &doc.source_package {
        Some(_) => crate::save_docx(doc).expect("saves"),
        None => build_minimal_docx(doc).expect("saves"),
    };
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    read(&bytes)
}

/// What a drawing looks like, without the bytes its texts came from.
fn look(object: &InlineObject) -> String {
    let mut object = object.clone();
    for story in object.stories_mut() {
        story.source_xml = None;
        story.story_ranges = Vec::new();
        story.host_range = None;
        for b in &mut story.body {
            if let Block::Paragraph(p) = b {
                p.source_xml = None;
                p.source_markup = Default::default();
            }
        }
    }
    let drawing: Option<&Drawing> = object.drawing.as_deref();
    let kind = match &object.kind {
        InlineKind::Image {
            width_emu,
            height_emu,
            framing,
            ..
        } => format!("{width_emu} {height_emu} {framing:?}"),
        kind => format!("{kind:?}"),
    };
    format!("{kind} {drawing:?} {:?}", object.anchor)
}

#[test]
fn every_drawing_of_a_page_is_the_same_in_another_document() {
    let source = read(&shapes_docx());
    /* Two documents of one look: neither has a styles part (the text of a
    pasted shape follows the document it is in). */
    let target = doc_of("<w:r><w:t>There</w:t></w:r>");
    let all = objects(&source);
    assert!(all.len() > 15, "{}", all.len());
    for object in &all {
        let pasted = paste_into(&target, &payload(&source, object)).expect("pasted");
        assert_eq!(look(&pasted.object), look(object));
        let saved = reopened(&with_object(&target, pasted));
        assert_eq!(look(&objects(&saved)[0]), look(object));
    }
}

/// A footnote holds nothing that floats (issue #1084): what is pasted there
/// stands in the line, the same drawing otherwise.
#[test]
fn what_floats_is_put_in_the_line_where_nothing_floats() {
    let source = read(&shapes_docx());
    let target = doc_of("<w:r><w:t>There</w:t></w:r>");
    let mut floated = 0;
    for object in &objects(&source) {
        let bytes = payload(&source, object);
        let paster = ObjectPaster::new(&target).in_line(true);
        let pasted = paster.object(&bytes, &|_| false).expect("pasted");
        /* VML says where it stands in its style: the paste leaves it out. */
        if pasted.object.anchor.is_some() {
            let source = pasted.object.source_xml.as_deref().expect("its bytes");
            assert!(!source.windows(9).any(|w| w == b"wp:anchor"));
            continue;
        }
        floated += usize::from(object.anchor.is_some());
        let mut there = object.clone();
        there.anchor = None;
        assert_eq!(look(&pasted.object), look(&there));
        let saved = reopened(&with_object(&target, pasted));
        assert_eq!(look(&objects(&saved)[0]), look(&there));
    }
    assert!(floated > 0);
}

#[test]
fn a_shape_type_defined_by_another_object_comes_along() {
    let first = "<w:r><w:pict><v:shapetype id=\"_x0000_t999\" coordsize=\"100,100\" \
        path=\"m0,0l100,0,50,100xe\"/><v:shape id=\"one\" type=\"#_x0000_t999\" \
        style=\"width:40pt;height:40pt\"/></w:pict></w:r>";
    /* Ours reads an empty type and one with an end tag. */
    let first = first.replace(
        "xe\"/><v:shape ",
        "xe\"><v:stroke joinstyle=\"miter\"/></v:shapetype><v:shape ",
    );
    let second = "<w:r><w:pict><v:shape id=\"two\" type=\"#_x0000_t999\" \
        style=\"width:20pt;height:20pt\"/></w:pict></w:r>";
    let source = doc_of(&format!("{first}{second}"));
    let all = objects(&source);
    let target = DocumentTree::default();
    let pasted = paste_into(&target, &payload(&source, &all[1])).expect("pasted");
    assert_eq!(look(&pasted.object), look(&all[1]));
    assert!(look(&all[1]).contains("Custom"), "{}", look(&all[1]));
}

const GROUP: &str = "<w:r><mc:AlternateContent><mc:Choice Requires=\"wpg\"><w:drawing>\
    <wp:inline><wp:extent cx=\"2000000\" cy=\"1000000\"/><wp:docPr id=\"4\" name=\"Group\"/>\
    <a:graphic><a:graphicData \
    uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingGroup\"><wpg:wgp>\
    <wpg:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"2000000\" cy=\"1000000\"/>\
    <a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"2000000\" cy=\"1000000\"/></a:xfrm></wpg:grpSpPr>\
    <wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/>\
    <a:ext cx=\"900000\" cy=\"900000\"/></a:xfrm><a:prstGeom prst=\"ellipse\"/>\
    <a:solidFill><a:schemeClr val=\"accent1\"/></a:solidFill></wps:spPr><wps:bodyPr/></wps:wsp>\
    <pic:pic><pic:nvPicPr><pic:cNvPr id=\"5\" name=\"Flag\"/><pic:cNvPicPr/></pic:nvPicPr>\
    <pic:blipFill><a:blip r:embed=\"rId7\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
    <pic:spPr><a:xfrm><a:off x=\"1000000\" y=\"0\"/><a:ext cx=\"900000\" cy=\"900000\"/></a:xfrm>\
    <a:prstGeom prst=\"rect\"/></pic:spPr></pic:pic></wpg:wgp></a:graphicData></a:graphic>\
    </wp:inline></w:drawing></mc:Choice></mc:AlternateContent></w:r>";

fn with_flag(run: &str) -> DocumentTree {
    read(&docx_of(
        &document_xml(run),
        &[("word/media/image1.png", &flag_png())],
        &[("rId7", &format!("{REL}/image"), "media/image1.png")],
    ))
}

/// The pictures `object` paints, by their bytes.
fn pictures<'a>(doc: &'a DocumentTree, object: &InlineObject) -> Vec<&'a ImageBlob> {
    let drawing = object.drawing.as_deref().expect("a drawing");
    let keys = drawing.media_keys();
    keys.map(|k| &doc.media[k]).collect()
}

#[test]
fn a_group_takes_its_pictures_along_and_keeps_them_where_they_are() {
    let source = with_flag(GROUP);
    let object = &objects(&source)[0];
    let bytes = payload(&source, object);

    /* Another document gets the picture, under a name of its own. */
    let target = said("There");
    let pasted = paste_into(&target, &bytes).expect("pasted");
    assert_eq!(pasted.parts.len(), 1);
    let doc = with_object(&target, pasted.clone());
    let there = objects(&doc)[0].clone();
    assert_eq!(pictures(&doc, &there)[0].data, flag_png());
    let saved = reopened(&doc);
    assert_eq!(pictures(&saved, &objects(&saved)[0])[0].data, flag_png());

    /* Twice in it, the picture is there once. */
    let again = ObjectPaster::new(&doc)
        .object(&bytes, &|name| doc.media.contains_key(name))
        .expect("pasted again");
    assert_eq!(again.parts[0].0, pasted.parts[0].0);

    /* The document it was copied in has it. */
    let here = paste_into(&source, &bytes).expect("pasted here");
    assert!(here.parts.is_empty());
    let doc = with_object(&source, here);
    assert_eq!(pictures(&doc, &objects(&doc)[0])[0].data, flag_png());
    let saved = reopened(&doc);
    assert_eq!(pictures(&saved, &objects(&saved)[0])[0].data, flag_png());
}

#[test]
fn a_chart_is_moved_with_its_data_and_copied_as_a_part_of_its_own() {
    let chart = chart_part_xml(Some("Sales"), &line_plot_xml(), None).replace(
        "</c:chartSpace>",
        "<c:externalData r:id=\"rId1\"><c:autoUpdate val=\"0\"/></c:externalData></c:chartSpace>",
    );
    let body = format!("<w:p>{}</w:p>", chart_run_xml(1, 3_000_000, 2_000_000));
    let docx = docx_with_charts(&body, &[chart]);
    let mut source = read(&docx);
    let mut package = (*source.source_package.clone().expect("a package")).clone();
    let workbook = b"PK a workbook".to_vec();
    package.entries.extend([
        engine::PackageEntry {
            name: "word/charts/_rels/chart1.xml.rels".into(),
            data: format!(
                "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/\
                 relationships\"><Relationship Id=\"rId1\" Type=\"{REL}/package\" \
                 Target=\"../embeddings/Microsoft_Excel_Worksheet.xlsx\"/></Relationships>"
            )
            .into_bytes()
            .into(),
            ..Default::default()
        },
        engine::PackageEntry {
            name: "word/embeddings/Microsoft_Excel_Worksheet.xlsx".into(),
            data: workbook.clone().into(),
            ..Default::default()
        },
    ]);
    source.source_package = Some(std::sync::Arc::new(package));
    let object = objects(&source)[0].clone();
    let bytes = payload(&source, &object);

    /* Cut and pasted: the very part. */
    let mut cut = source.clone();
    cut.blocks = said("Left").blocks;
    let moved = paste_into(&cut, &bytes).expect("moved");
    assert!(moved.parts.is_empty());
    assert_eq!(moved.object.kind.chart_part(), object.kind.chart_part());
    let saved = reopened(&with_object(&cut, moved));
    assert_eq!(
        objects(&saved)[0].kind.chart_part(),
        Some("word/charts/chart1.xml")
    );
    assert_eq!(saved.charts.as_ref().map(|c| c.len()), Some(1));

    /* Copied: two charts, both with the workbook. */
    let copied = paste_into(&source, &bytes).expect("copied");
    let part = copied
        .object
        .kind
        .chart_part()
        .expect("a chart")
        .to_string();
    assert_eq!(part, "word/charts/nge_chart_1.xml");
    let doc = with_object(&source, copied);
    assert_eq!(doc.charts.as_ref().unwrap()[&part].label(), "Chart: Sales");
    let saved = reopened(&doc);
    let parts: Vec<String> = objects(&saved)
        .iter()
        .map(|o| o.kind.chart_part().expect("a chart").to_string())
        .collect();
    assert_eq!(parts, ["word/charts/chart2.xml", "word/charts/chart1.xml"]);
    let package = saved.source_package.as_ref().unwrap();
    let rels = package
        .entry("word/charts/_rels/chart2.xml.rels")
        .expect("rels");
    assert!(String::from_utf8_lossy(rels).contains("/word/embeddings/Microsoft_Excel_Worksheet"));

    /* A recovery that lost the package has no workbook to lead to. */
    let mut lost = doc.clone();
    lost.source_package = None;
    let saved = reopened(&lost);
    let package = saved.source_package.as_ref().unwrap();
    assert!(
        !package
            .entries
            .iter()
            .any(|e| e.name.starts_with("word/charts/_rels/"))
    );
    let chart = package.entry("word/charts/chart1.xml").expect("the chart");
    assert!(!String::from_utf8_lossy(chart).contains("externalData"));

    /* In another document: the chart without the workbook. */
    let target = said("There");
    let pasted = paste_into(&target, &bytes).expect("pasted");
    let names: Vec<&str> = pasted.parts.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["word/charts/nge_chart_1.xml"]);
    let xml = String::from_utf8_lossy(&pasted.parts[0].1.data).into_owned();
    assert!(!xml.contains("externalData"), "{xml}");
    let saved = reopened(&with_object(&target, pasted));
    let charts = saved.charts.expect("charts");
    assert_eq!(charts["word/charts/chart1.xml"].label(), "Chart: Sales");
}

const FORM_FIELDS: &str = "<w:r><w:fldChar w:fldCharType=\"begin\"><w:ffData>\
    <w:name w:val=\"Check1\"/><w:enabled/><w:calcOnExit w:val=\"0\"/>\
    <w:entryMacro w:val=\"Evil\"/><w:checkBox><w:sizeAuto/><w:default w:val=\"0\"/>\
    <w:checked/></w:checkBox></w:ffData></w:fldChar></w:r>\
    <w:r><w:instrText xml:space=\"preserve\"> FORMCHECKBOX </w:instrText></w:r>\
    <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>\
    <w:r><w:fldChar w:fldCharType=\"end\"/></w:r>\
    <w:r><w:fldChar w:fldCharType=\"begin\"><w:ffData><w:name w:val=\"Drop1\"/><w:enabled/>\
    <w:ddList><w:result w:val=\"1\"/><w:listEntry w:val=\"One\"/><w:listEntry w:val=\"Two\"/>\
    </w:ddList></w:ffData></w:fldChar></w:r>\
    <w:r><w:instrText xml:space=\"preserve\"> FORMDROPDOWN </w:instrText></w:r>\
    <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>\
    <w:r><w:fldChar w:fldCharType=\"end\"/></w:r>";

#[test]
fn a_form_field_is_one_with_its_state() {
    let source = doc_of(FORM_FIELDS);
    let all = objects(&source);
    assert_eq!(all.len(), 2);
    let target = DocumentTree::default();
    for object in &all {
        let pasted = paste_into(&target, &payload(&source, object)).expect("pasted");
        assert_eq!(pasted.object.kind, object.kind);
        let xml = String::from_utf8(pasted.object.source_xml.clone().unwrap()).unwrap();
        assert!(!xml.contains("Macro"), "{xml}");
        let saved = reopened(&with_object(&target, pasted));
        assert_eq!(objects(&saved)[0].kind, object.kind);
    }
}

#[test]
fn a_text_form_field_keeps_what_is_set_for_it_but_its_macros() {
    let field = "<w:r><w:fldChar w:fldCharType=\"begin\"><w:ffData><w:name w:val=\"Text1\"/>\
        <w:enabled/><w:calcOnExit w:val=\"0\"/><w:exitMacro w:val=\"Evil\"/><w:helpText \
        w:type=\"text\" w:val=\"Your name\"/><w:textInput><w:default w:val=\"-\"/>\
        <w:maxLength w:val=\"20\"/></w:textInput></w:ffData></w:fldChar></w:r><w:r>\
        <w:instrText xml:space=\"preserve\"> FORMTEXT </w:instrText></w:r><w:r>\
        <w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>Layla</w:t></w:r>\
        <w:r><w:fldChar w:fldCharType=\"end\"/></w:r>";
    let source = doc_of(field);
    let p = source.blocks[0].as_paragraph().unwrap();
    let copier = ObjectCopier::new(&source, &StoryPart::Body);
    let bytes = copier.form(&p.fields[0]).expect("it travels");
    let target = DocumentTree::default();
    let pasted = ObjectPaster::new(&target).form(&bytes).expect("pasted");
    assert!(pasted.is_current(&p.fields[0].instruction));
    let open = String::from_utf8(pasted.open).unwrap();
    for kept in ["Text1", "Your name", "<w:maxLength w:val=\"20\"/>"] {
        assert!(open.contains(kept), "{open}");
    }
    assert!(!open.contains("Macro"), "{open}");
    let refused = |xml: &str| {
        let xml = document_xml(xml);
        assert!(ObjectPaster::new(&target).form(xml.as_bytes()).is_none());
    };
    refused("<w:r><w:t>x</w:t></w:r>");
    refused("<w:fldSimple w:instr=\"PAGE\"><w:r><w:t>x</w:t></w:r></w:fldSimple>");
}

/// A payload whose main part has `inside` in its paragraph.
fn made_up(inside: &str, parts: &[(&str, &[u8])], relations: &[(&str, &str, &str)]) -> Vec<u8> {
    docx_of(&document_xml(inside), parts, relations)
}

fn shape_with_text(text: &str) -> String {
    format!(
        "<w:r><w:drawing><wp:inline><wp:extent cx=\"1000000\" cy=\"500000\"/>\
         <wp:docPr id=\"1\" name=\"S\"/><a:graphic><a:graphicData \
         uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp>\
         <wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/>\
         <a:ext cx=\"1000000\" cy=\"500000\"/></a:xfrm><a:prstGeom prst=\"rect\"/></wps:spPr>\
         <wps:txbx><w:txbxContent>{text}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp>\
         </a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
    )
}

/// The markup a paste of `payload` puts into a document.
fn pasted_xml(payload: &[u8]) -> String {
    let doc = said("x");
    let pasted = paste_into(&doc, payload).expect("pasted");
    let saved = build_minimal_docx(&with_object(&doc, pasted)).expect("saves");
    crate::check_document_xml_well_formed(&saved).expect("well-formed");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(saved)).unwrap();
    let mut xml = String::new();
    use std::io::Read;
    zip.by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

#[test]
fn nothing_that_reads_runs_or_fetches_is_pasted_with_a_shape() {
    let field = |code: &str| {
        format!(
            "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText>{code}\
             </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>\
             <w:r><w:t>result</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r>"
        )
    };
    for code in [
        "INCLUDEPICTURE \"http://evil.example/x.png\"",
        "DDEAUTO cmd \"/c calc\"",
        "HYPERLINK \"javascript:alert(1)\"",
        "MACROBUTTON Evil click",
    ] {
        let xml = pasted_xml(&made_up(
            &shape_with_text(&format!("<w:p>{}</w:p>", field(code))),
            &[],
            &[],
        ));
        assert!(xml.contains("result"), "{xml}");
        assert!(
            !xml.contains("instrText") && !xml.contains("fldChar"),
            "{xml}"
        );
    }
    /* What is no danger stays: a page number, a link. */
    for code in ["PAGE", "HYPERLINK \"https://example.com/\""] {
        let xml = pasted_xml(&made_up(
            &shape_with_text(&format!("<w:p>{}</w:p>", field(code))),
            &[],
            &[],
        ));
        assert!(xml.contains(code.split(' ').next().unwrap()), "{xml}");
    }
    let vml = "<w:r><w:pict><v:oval style=\"width:20pt;height:20pt\" href=\"http://evil.example\" \
        o:href=\"file://evil\"><v:imagedata src=\"http://evil.example/x.png\" o:href=\"x\"/>\
        </v:oval></w:pict></w:r>";
    let xml = pasted_xml(&made_up(vml, &[], &[]));
    assert!(xml.contains("v:oval") && !xml.contains("evil"), "{xml}");
    let xml = pasted_xml(&made_up(
        &shape_with_text(
            "<w:p><w:altChunk r:id=\"rId9\"/><w:r><w:t>kept</w:t></w:r></w:p>\
             <w:p><w:hyperlink r:id=\"rId9\"><w:r><w:t>link</w:t></w:r></w:hyperlink></w:p>",
        ),
        &[],
        &[("rId9", &format!("{REL}/hyperlink"), "javascript:alert(1)")],
    ));
    assert!(xml.contains("kept") && xml.contains("link"), "{xml}");
    assert!(!xml.contains("rId9") && !xml.contains("altChunk"), "{xml}");
}

/// The control that `xml`, in the paragraph of a main part, is in a document.
fn pasted_control(xml: &str) -> Option<String> {
    let doc = said("x");
    let open = ObjectPaster::new(&doc).control(document_xml(xml).as_bytes())?;
    Some(String::from_utf8(open).expect("utf-8"))
}

/// Issue #1088 — the control `pr` with `content` in it.
fn control(pr: &str, content: &str) -> String {
    format!(
        "<w:sdt xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\" \
         xmlns:w15=\"http://schemas.microsoft.com/office/word/2012/wordml\"><w:sdtPr>{pr}\
         </w:sdtPr><w:sdtContent>{content}</w:sdtContent></w:sdt>"
    )
}

#[test]
fn a_control_is_what_its_properties_say_and_nothing_else() {
    let properties = "<w:rPr><w:b/></w:rPr><w:alias w:val=\"A &amp; B\"/><w:tag w:val=\"t\"/>\
        <w:id w:val=\"7\"/><w:lock w:val=\"sdtLocked\"/><w:placeholder><w:docPart \
        w:val=\"P\"/></w:placeholder><w:showingPlcHdr/><w:dataBinding w:xpath=\"/a\"/>\
        <w15:color w:val=\"FF0000\"/><w15:appearance w15:val=\"tags\"/><w:date \
        w:fullDate=\"2026-12-24T00:00:00Z\"><w:dateFormat w:val=\"d MMMM yyyy\"/>\
        <w:lid w:val=\"ar-SA\"/><w:calendar w:val=\"hijri\"/></w:date>";
    let bare = |open: &str| {
        let from = open.find("<w:sdtPr>").expect("its properties");
        open[from..].to_string()
    };
    let all = format!("<w:sdtPr>{properties}</w:sdtPr><w:sdtContent>");
    let open = pasted_control(&control(properties, "")).expect("a control");
    assert_eq!(bare(&open), all);
    let list = "<w:dropDownList w:lastValue=\"1\"><w:listItem w:displayText=\"One\" \
        w:value=\"1\"/></w:dropDownList>";
    let box_ = "<w14:checkbox><w14:checked w14:val=\"1\"/><w14:checkedState w14:val=\"2612\" \
        w14:font=\"MS Gothic\"/></w14:checkbox>";
    for kind in [list, box_, "<w15:repeatingSection/>", "<w:group/>"] {
        let open = pasted_control(&control(kind, "")).expect("a control");
        assert_eq!(
            bare(&open),
            format!("<w:sdtPr>{kind}</w:sdtPr><w:sdtContent>")
        );
    }
    /* What is no property of a control stays out. */
    let evil = "<w:tag w:val=\"t\" onclick=\"x()\" r:id=\"rId1\"/><w:altChunk r:id=\"rId9\"/>\
        <w:date><w:pict><v:rect href=\"http://evil.example\"/></w:pict></w:date>\
        <a:blip r:embed=\"rId9\"/><w:object/><w:r><w:t>evil</w:t></w:r>";
    let open = pasted_control(&control(evil, "")).expect("a control");
    assert!(open.contains("<w:tag w:val=\"t\""), "{open}");
    for what in ["evil", "rId", "altChunk", "pict", "object", "blip", "w:r>"] {
        assert!(!open.contains(what), "{what}: {open}");
    }
    assert_eq!(pasted_control(&control("evil", "")), None);
}

#[test]
fn a_payload_is_one_empty_control_or_none() {
    let one = control("<w:id w:val=\"7\"/>", "");
    assert!(pasted_control(&one).is_some());
    let more = "<w:r><w:t>more</w:t></w:r>";
    for bad in [
        String::new(),
        more.to_string(),
        control("", more),
        control("", &one),
        [&one, more].concat(),
        [one.as_str(), &one].concat(),
        "<w:sdt/>".to_string(),
        "<w:sdt><w:sdtPr/></w:sdt>".to_string(),
        "<w:customXml w:element=\"e\"><w:sdtContent></w:sdtContent></w:customXml>".to_string(),
    ] {
        let there = pasted_control(&bad);
        /* What is beside it or in it is left out, another control too. */
        let harmless = there.as_deref().is_none_or(|open| {
            open.starts_with("<w:sdt>")
                && open.ends_with("<w:sdtContent>")
                && open.matches("<w:sdt>").count() == 1
                && !open.contains("more")
        });
        assert!(harmless, "{bad}: {there:?}");
    }
    assert_eq!(pasted_control(&[one.as_str(), &one].concat()), None);
    let paster = said("x");
    let read = |bytes: &[u8]| ObjectPaster::new(&paster).control(bytes);
    let whole = document_xml(&one);
    assert!(read(whole.as_bytes()).is_some());
    for bytes in [
        &whole.as_bytes()[..whole.len() / 2],
        b"",
        b"<w:sdt><w:sdtPr/><w:sdtContent>",
        &[0xFF, 0xFE, 0],
        &docx_of(&whole, &[], &[]),
    ] {
        assert_eq!(read(bytes), None);
    }
}

#[test]
fn a_control_is_copied_with_its_prompt_and_without_what_is_in_it() {
    let open = "<w:sdt><w:sdtPr><w:id w:val=\"7\"/><w:text/></w:sdtPr><w:sdtContent>";
    let doc = doc_of("<w:r><w:t>x</w:t></w:r>");
    let copied = ObjectCopier::new(&doc, &StoryPart::Body).control(open.as_bytes());
    let copied = copied.expect("it travels");
    assert_eq!(copied.prompt, None);
    let back = ObjectPaster::new(&doc).control(&copied.markup);
    assert_eq!(back.as_deref(), Some(open.as_bytes()));
}

#[test]
fn a_payload_that_is_no_object_is_none() {
    let target = DocumentTree::default();
    let refused = |payload: &[u8]| {
        assert!(paste_into(&target, payload).is_none());
    };
    refused(b"");
    refused(b"PK\x03\x04 no package");
    refused(&made_up("<w:r><w:t>text</w:t></w:r>", &[], &[]));
    /* A relationship nothing stands behind, a part that is no picture, one
    the document does not have. */
    refused(&made_up(GROUP, &[], &[]));
    let image = format!("{REL}/image");
    refused(&made_up(
        GROUP,
        &[("word/media/image1.png", b"<svg onload=\"x\"/>")],
        &[("rId7", &image, "media/image1.png")],
    ));
    let other = format!("{REL}/oleObject");
    refused(&made_up(
        GROUP,
        &[("word/embeddings/x.bin", b"x")],
        &[("rId7", &other, "embeddings/x.bin")],
    ));
    /* Two objects, two paragraphs, no end. */
    let one = shape_with_text("<w:p/>");
    refused(&made_up(&format!("{one}{one}"), &[], &[]));
    refused(&made_up(&format!("{one}</w:p><w:p>{one}"), &[], &[]));
    let deep = format!(
        "<w:r><w:pict>{}<v:oval/>{}</w:pict></w:r>",
        "<v:group>".repeat(10_000),
        "</v:group>".repeat(10_000)
    );
    refused(&made_up(&deep, &[], &[]));
    let many = format!(
        "<w:r><w:pict><v:group>{}</v:group></w:pict></w:r>",
        "<v:oval/>".repeat(60_000)
    );
    refused(&made_up(&many, &[], &[]));
    refused(&docx_of("<w:document", &[], &[]));
    refused(&docx_of(
        "<!DOCTYPE x [<!ENTITY a \"b\">]><w:document/>",
        &[],
        &[],
    ));
}

/// Issue #1393 — the XML parser compares each name in a tag with all before it,
/// so a page could stop the engine with one pasted tag.
#[test]
fn a_tag_with_too_many_attributes_is_not_read() {
    let many: String = (0..5_000).map(|n| format!(" a{n}=\"\"")).collect();
    let target = said("x");
    let pastes = |inside: &str, beside: &str| {
        let beside = format!("<w:numbering{beside}/>");
        let parts: [(&str, &[u8]); 1] = [("word/numbering.xml", beside.as_bytes())];
        paste_into(&target, &made_up(inside, &parts, &[])).is_some()
    };
    let shape = shape_with_text("<w:p/>");
    assert!(pastes(&shape, ""));
    assert!(!pastes(&shape, &many));
    assert!(!pastes(
        &shape.replacen("<w:r>", &format!("<w:r{many}>"), 1),
        ""
    ));
    /* A control comes as markup, without a package. */
    let one = control("<w:id w:val=\"7\"/>", "");
    assert!(pasted_control(&one).is_some());
    let full = one.replacen("<w:sdtPr>", &format!("<w:sdtPr{many}>"), 1);
    assert_eq!(pasted_control(&full), None);
}

#[test]
fn many_small_packages_do_not_unpack_to_a_large_one() {
    let target = said("x");
    let blank = vec![b' '; 40_000];
    let payload = made_up(
        &shape_with_text("<w:p/>"),
        &[("customXml/item1.xml", &blank)],
        &[],
    );
    assert!(payload.len() < 4_000, "{}", payload.len());
    let paster = ObjectPaster::new(&target).with_room(100_000);
    let pasted = [(); 4].map(|()| paster.object(&payload, &|_| false).is_some());
    assert_eq!(pasted, [true, true, false, false]);
}

#[test]
fn what_nobody_sees_does_not_leave_the_document() {
    let text = "<w:p><w:r><w:t>shown</w:t></w:r><w:del w:id=\"1\" w:author=\"A\"><w:r>\
        <w:delText>deleted</w:delText></w:r></w:del><w:r><w:rPr><w:vanish/></w:rPr>\
        <w:t>secret</w:t></w:r><w:ins w:id=\"2\" w:author=\"A\"><w:r><w:t>new</w:t></w:r></w:ins>\
        </w:p>";
    let source = doc_of(&shape_with_text(text));
    let object = &objects(&source)[0];
    let xml = |payload: &[u8]| {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(payload)).unwrap();
        let mut xml = String::new();
        use std::io::Read;
        zip.by_name(MAIN).unwrap().read_to_string(&mut xml).unwrap();
        xml
    };
    let copier = || ObjectCopier::new(&source, &StoryPart::Body);
    let out = xml(&copier().object(object).unwrap());
    assert!(out.contains("shown") && out.contains("new"), "{out}");
    assert!(!out.contains("deleted") && !out.contains("secret"), "{out}");
    /* A paste of our own has the hidden text again. */
    let own = xml(&copier().with_hidden_text().object(object).unwrap());
    assert!(own.contains("secret") && !own.contains("deleted"), "{own}");
}
