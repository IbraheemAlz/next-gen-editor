use crate::read_docx;
use crate::test_fixtures::{SHAPES_DOCUMENT_XML, docx_of, shapes_docx};
use engine::drawing::{
    ArrowKind, Drawing, FULL_SCALE, GradientRun, HorizontalRule, RuleAlign, RuleWidth, Shape,
    ShapeFill, ShapeGeometry, UnsupportedDrawing,
};
use engine::{Block, DocumentTree, InlineKind, InlineObject};

/// Every object of the body with its drawing, in document order.
fn objects(doc: &DocumentTree) -> Vec<InlineObject> {
    doc.blocks
        .iter()
        .filter_map(Block::as_paragraph)
        .flat_map(|p| p.inline_objects.iter().cloned())
        .collect()
}

fn drawings(docx: &[u8]) -> Vec<Drawing> {
    let doc = read_docx(docx).expect("read").document;
    objects(&doc)
        .iter()
        .map(|o| o.drawing.as_deref().cloned().expect("a drawing"))
        .collect()
}

fn preset(s: &Shape) -> &str {
    match &s.geometry {
        ShapeGeometry::Preset { name, .. } => name,
        ShapeGeometry::Custom(_) => "custom",
    }
}

/// `body` in a document that binds the usual prefixes.
fn body(body: &str) -> String {
    let (head, _) = SHAPES_DOCUMENT_XML.split_once("<w:body>").expect("a body");
    format!("{head}<w:body>{body}</w:body></w:document>")
}

fn inline(content: &str, uri: &str) -> String {
    format!(
        "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"1000000\" cy=\"500000\"/>\
         <a:graphic><a:graphicData uri=\"{uri}\">{content}</a:graphicData></a:graphic>\
         </wp:inline></w:drawing></w:r></w:p>"
    )
}

/// The main part of `doc`, saved over its package.
fn saved(archive: &crate::DocxArchive, doc: &DocumentTree) -> String {
    let bytes = crate::write_docx(archive, doc).expect("save");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut out = String::new();
    let mut part = zip.by_name("word/document.xml").expect("part");
    std::io::Read::read_to_string(&mut part, &mut out).expect("utf-8");
    out
}

/// The page of the reference document, shape by shape.
#[test]
fn every_kind_of_shape_is_read_from_a_page() {
    let all = drawings(&shapes_docx());
    let names: Vec<&str> = all
        .iter()
        .flat_map(|d| d.shapes.iter().map(preset))
        .collect();
    assert_eq!(
        names,
        [
            "rect",
            "roundRect",
            "ellipse",
            "triangle",
            "rightArrow",
            "star5",
            "heart",
            "flowChartDecision",
            "wedgeRectCallout",
            "leftBrace",
            "rect",
            "rect",
            "rect",
            "line",
            "ellipse",
            "rect",
            "ellipse",
            "roundRect",
            "rect",
            "ellipse",
            "custom",
            "roundRect",
            "rightArrow",
            "cube",
            "homePlate",
        ]
    );
    assert!(all.iter().all(|d| d.unsupported.is_none()));
    let first = &all[0].shapes[0];
    assert_eq!(first.fill, ShapeFill::Solid([0x44, 0x72, 0xC4, 255]));
    let line = first.line.as_ref().expect("a line");
    assert_eq!(line.width_emu, 12_700);
    assert_eq!(line.paint, ShapeFill::Solid([0x1F, 0x38, 0x64, 255]));

    let ShapeFill::Gradient(g) = &all[10].shapes[0].fill else {
        panic!("a gradient")
    };
    assert_eq!(
        g.stops,
        [
            (0, [255, 255, 255, 255]),
            (FULL_SCALE, [0x70, 0xAD, 0x47, 255])
        ]
    );
    assert_eq!(
        g.run,
        GradientRun::Linear {
            angle: 5_400_000,
            scaled: false
        }
    );
    let dashed = &all[11].shapes[0];
    assert_eq!(dashed.fill, ShapeFill::None);
    assert_eq!(dashed.line.as_ref().expect("a line").dash, [4_000, 3_000]);
    /* The extent, not the size its own transform names. */
    let turned = &all[12].shapes[0].frame;
    assert_eq!((turned.width_emu, turned.height_emu), (1_000_000, 850_000));
    assert_eq!(turned.rotation, 1_800_000);
    let arrow = all[13].shapes[0].line.as_ref().expect("a line");
    assert_eq!(arrow.tail.expect("a head").kind, ArrowKind::Triangle);
    assert_eq!(arrow.head, None);
}

/// Children stand in the group's own coordinates; a line keeps its width.
#[test]
fn a_group_places_its_children_through_its_child_space() {
    let all = drawings(&shapes_docx());
    let boxes = |d: &Drawing| -> Vec<[i64; 4]> {
        d.shapes
            .iter()
            .map(|s| {
                let f = &s.frame;
                [f.x_emu, f.y_emu, f.width_emu, f.height_emu]
            })
            .collect()
    };
    let half = &all[14];
    assert_eq!(
        boxes(half),
        [
            [0, 0, 900_000, 900_000],
            [900_000, 225_000, 900_000, 450_000]
        ]
    );
    assert_eq!(
        half.shapes[0].line.as_ref().map(|l| l.width_emu),
        Some(12_700)
    );
    /* A group inside a group: scaled by 10 000, turned by a quarter. */
    let nested = &all[20];
    assert_eq!(boxes(nested)[0], [0, 90_000, 900_000, 540_000]);
    let arrow = &nested.shapes[1].frame;
    assert_eq!(arrow.rotation, 5_400_000);
    assert_eq!(boxes(nested)[1], [1_260_000, 180_000, 720_000, 360_000]);
    assert_eq!(nested.shapes[0].text_color, Some([255; 4]), "white on blue");
}

/// A mirrored group mirrors its children's places and turns them the other
/// way round.
#[test]
fn a_mirrored_group_mirrors_its_children() {
    let group = "<wpg:wgp><wpg:grpSpPr><a:xfrm flipH=\"1\"><a:off x=\"0\" y=\"0\"/>\
        <a:ext cx=\"1000000\" cy=\"500000\"/><a:chOff x=\"0\" y=\"0\"/>\
        <a:chExt cx=\"1000\" cy=\"500\"/></a:xfrm></wpg:grpSpPr>\
        <wps:wsp><wps:spPr><a:xfrm rot=\"600000\"><a:off x=\"100\" y=\"0\"/>\
        <a:ext cx=\"200\" cy=\"100\"/></a:xfrm><a:prstGeom prst=\"triangle\"/></wps:spPr></wps:wsp>\
        </wpg:wgp>";
    let d = &drawings(&docx_of(&body(&inline(group, "g")), &[], &[]))[0];
    let f = d.shapes[0].frame;
    assert_eq!(
        (f.x_emu, f.y_emu, f.width_emu, f.height_emu),
        (700_000, 0, 200_000, 100_000)
    );
    assert!(f.flip_h && !f.flip_v);
    assert_eq!(f.rotation, 21_600_000 - 600_000);
}

#[test]
fn vml_shapes_and_the_horizontal_line() {
    let all = drawings(&shapes_docx());
    let oval = &all[15].shapes[0];
    assert_eq!(oval.fill, ShapeFill::Solid([0x92, 0xD0, 0x50, 255]));
    let line = oval.line.as_ref().expect("a line");
    assert_eq!(line.width_emu, 25_400);
    assert_eq!(line.paint, ShapeFill::Solid([0x00, 0xB0, 0x50, 255]));
    assert_eq!(
        (all[15].width_emu, all[15].height_emu),
        (1_016_000, 508_000)
    );
    let round = &all[16].shapes[0];
    assert_eq!(round.line.as_ref().map(|l| l.width_emu), Some(9_525));
    let ShapeGeometry::Preset { adjust, .. } = &round.geometry else {
        panic!()
    };
    assert_eq!(adjust[0], ("adj".to_string(), 16_667));
    let rule = &all[17];
    assert_eq!(
        rule.rule,
        Some(HorizontalRule {
            width: RuleWidth::Share(FULL_SCALE),
            align: RuleAlign::Center
        })
    );
    assert_eq!(rule.height_emu, 19_050);
    assert_eq!(rule.shapes[0].line, None);
    assert_eq!(
        rule.shapes[0].fill,
        ShapeFill::Solid([0xA0, 0xA0, 0xA0, 255])
    );
}

/// A part of the width, a fixed width, the other colours and alignments.
#[test]
fn a_horizontal_line_takes_its_width_and_place() {
    let hr = |attrs: &str| {
        let xml = body(&format!(
            "<w:p><w:r><w:pict><v:rect o:hr=\"t\" {attrs}/></w:pict></w:r></w:p>"
        ));
        drawings(&docx_of(&xml, &[], &[]))[0].clone()
    };
    let half = hr(
        "style=\"width:234pt;height:3pt\" o:hrpct=\"500\" o:hralign=\"right\" fillcolor=\"red\"",
    );
    let rule = half.rule.expect("a rule");
    assert_eq!(rule.width, RuleWidth::Share(FULL_SCALE / 2));
    assert_eq!(rule.align, RuleAlign::Right);
    assert_eq!(half.height_emu, 38_100);
    assert_eq!(half.shapes[0].fill, ShapeFill::Solid([255, 0, 0, 255]));
    let fixed = hr("style=\"width:100pt;height:1pt\" fillcolor=\"#4472c4 [3204]\"");
    assert_eq!(fixed.rule.map(|r| r.width), Some(RuleWidth::Emu(1_270_000)));
    assert_eq!(
        fixed.shapes[0].fill,
        ShapeFill::Solid([0x44, 0x72, 0xC4, 255])
    );
}

/// The document's own theme decides what a style reference looks like; a
/// document without one gets Office's.
#[test]
fn a_style_reference_without_a_theme_is_offices() {
    let all = drawings(&shapes_docx());
    let blue = &all[18].shapes[0];
    assert_eq!(preset(blue), "ellipse");
    assert_eq!(blue.fill, ShapeFill::Solid([0x44, 0x72, 0xC4, 255]));
    let line = blue.line.as_ref().expect("a line");
    assert_eq!(line.width_emu, 12_700);
    assert_eq!(line.paint, ShapeFill::Solid([0x2F, 0x52, 0x8F, 255]));
    assert_eq!(blue.text_color, Some([255; 4]));
}

/// A shape with text stays a text box that can be edited; its drawing is the
/// shape around the story. A plain rectangle needs none.
#[test]
fn a_shape_with_text_keeps_its_story() {
    let doc = read_docx(&shapes_docx()).expect("read").document;
    let ellipse = &objects(&doc)[18];
    let InlineKind::TextBox { story, .. } = &ellipse.kind else {
        panic!("a text box")
    };
    assert_eq!(
        story.body[0].as_paragraph().map(|p| p.text.as_str()),
        Some("Ellipse")
    );
    assert_eq!(ellipse.drawing.as_ref().map(|d| d.shapes.len()), Some(1));
    let plain = "<wps:wsp><wps:spPr><a:prstGeom prst=\"rect\"/><a:solidFill>\
        <a:srgbClr val=\"FFFFFF\"/></a:solidFill><a:ln w=\"6350\"><a:solidFill>\
        <a:srgbClr val=\"000000\"/></a:solidFill></a:ln></wps:spPr><wps:txbx>\
        <w:txbxContent><w:p/></w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp>";
    let doc = read_docx(&docx_of(&body(&inline(plain, "s")), &[], &[]))
        .expect("read")
        .document;
    let object = &objects(&doc)[0];
    assert!(matches!(object.kind, InlineKind::TextBox { .. }));
    assert_eq!(object.drawing, None);
}

/// A group with ONE text box can be typed into: the story is the object's,
/// with the body properties of its own shape. A group with several is one
/// object that is painted whole and saved from its bytes: the story writer
/// would put one text into every box.
#[test]
fn a_group_is_a_text_box_only_with_one_text() {
    let doc = read_docx(&shapes_docx()).expect("read").document;
    let group = &objects(&doc)[20];
    let InlineKind::TextBox { story, .. } = &group.kind else {
        panic!("a text box")
    };
    assert_eq!(
        story.body[0].as_paragraph().map(|p| p.text.as_str()),
        Some("Group")
    );
    assert_eq!(story.v_align, engine::TextBoxVAlign::Center);
    let shapes = &group.drawing.as_ref().expect("a drawing").shapes;
    let own: Vec<bool> = shapes.iter().map(|s| s.own_story).collect();
    assert_eq!(own, [true, false]);
    assert!(shapes.iter().all(|s| s.text.is_none()));

    let text = |t: &str| {
        format!(
            "<wps:wsp><wps:spPr><a:prstGeom prst=\"rect\"/></wps:spPr><wps:txbx><w:txbxContent>\
             <w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp>"
        )
    };
    let two = format!(
        "<wpg:wgp><wpg:grpSpPr/>{}{}</wpg:wgp>",
        text("One"),
        text("Two")
    );
    let xml = body(&inline(&two, "g"));
    let docx = docx_of(&xml, &[], &[]);
    let archive = read_docx(&docx).expect("read");
    let object = &objects(&archive.document)[0];
    assert!(matches!(object.kind, InlineKind::Image { .. }));
    let texts: Vec<&str> = object
        .stories()
        .filter_map(|s| s.body[0].as_paragraph())
        .map(|p| p.text.as_str())
        .collect();
    assert_eq!(texts, ["One", "Two"]);
    /* Typing beside it keeps every byte of it. */
    let end = engine::LogicalPos {
        path: engine::BlockPath::top(0),
        offset: 3,
    };
    let doc = archive.document.insert_text(end, "x");
    let out = saved(&archive, &doc);
    let drawing = xml
        .split_once("<w:drawing>")
        .and_then(|(_, r)| r.split_once("</w:drawing>"))
        .expect("a drawing")
        .0;
    assert!(out.contains(drawing), "{out}");
    assert!(out.contains(">x</w:t>"), "{out}");
}

/// A picture inside a group is painted in its place, not over the group.
#[test]
fn a_picture_in_a_group_is_one_of_its_shapes() {
    let group = "<wpg:wgp><wpg:grpSpPr/>\
        <pic:pic xmlns:pic=\"p\"><pic:blipFill><a:blip r:embed=\"rId9\"/><a:srcRect l=\"10000\"/>\
        </pic:blipFill><pic:spPr><a:xfrm><a:off x=\"10\" y=\"20\"/><a:ext cx=\"300\" cy=\"200\"/>\
        </a:xfrm><a:prstGeom prst=\"rect\"/></pic:spPr></pic:pic></wpg:wgp>";
    let docx = docx_of(
        &body(&inline(group, "g")),
        &[("word/media/a.png", b"png")],
        &[(
            "rId9",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
            "media/a.png",
        )],
    );
    let doc = read_docx(&docx).expect("read").document;
    let object = &objects(&doc)[0];
    assert_eq!(
        object.kind.image_media_key().unwrap_or_default(),
        "",
        "no picture of its own"
    );
    let d = object.drawing.as_ref().expect("a drawing");
    let ShapeFill::Picture { key, crop } = &d.shapes[0].fill else {
        panic!("{:?}", d.shapes[0].fill)
    };
    assert_eq!(key, "word/media/a.png");
    assert_eq!(crop.left, 10_000);
    assert_eq!(d.shapes[0].frame.x_emu, 10);
}

/// SmartArt is painted from the drawing Word saved beside its data model.
#[test]
fn smart_art_is_painted_from_its_drawing_part() {
    let ids = "<dgm:relIds xmlns:dgm=\"d\" r:dm=\"rId1\" r:lo=\"rId2\"/>";
    let data = b"<dgm:dataModel xmlns:dgm=\"d\"><dgm:extLst><a:ext xmlns:a=\"a\" uri=\"x\">\
        <dsp:dataModelExt xmlns:dsp=\"s\" relId=\"rId6\" minVer=\"x\"/></a:ext></dgm:extLst></dgm:dataModel>";
    let drawing = b"<dsp:drawing xmlns:dsp=\"s\" xmlns:a=\"a\"><dsp:spTree><dsp:grpSpPr/>\
        <dsp:sp modelId=\"1\"><dsp:spPr><a:xfrm><a:off x=\"100\" y=\"200\"/><a:ext cx=\"5000\" cy=\"3000\"/></a:xfrm>\
        <a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val 10000\"/></a:avLst></a:prstGeom></dsp:spPr>\
        <dsp:style><a:lnRef idx=\"2\"><a:scrgbClr r=\"0\" g=\"0\" b=\"0\"/></a:lnRef>\
        <a:fillRef idx=\"1\"><a:srgbClr val=\"123456\"/></a:fillRef>\
        <a:fontRef idx=\"minor\"><a:schemeClr val=\"lt1\"/></a:fontRef></dsp:style>\
        <dsp:txBody><a:bodyPr anchor=\"ctr\" lIns=\"100\"/><a:p><a:pPr algn=\"ctr\"/><a:r><a:rPr sz=\"1400\" b=\"1\"/>\
        <a:t>Step &amp; one</a:t></a:r></a:p></dsp:txBody>\
        <dsp:txXfrm><a:off x=\"110\" y=\"210\"/><a:ext cx=\"4980\" cy=\"2980\"/></dsp:txXfrm></dsp:sp>\
        </dsp:spTree></dsp:drawing>";
    let xml = body(&inline(
        ids,
        "http://schemas.openxmlformats.org/drawingml/2006/diagram",
    ));
    let relations = [
        ("rId1", "x/diagramData", "diagrams/data1.xml"),
        ("rId6", "x/diagramDrawing", "diagrams/drawing1.xml"),
    ];
    let docx = docx_of(
        &xml,
        &[
            ("word/diagrams/data1.xml", data.as_slice()),
            ("word/diagrams/drawing1.xml", drawing.as_slice()),
        ],
        &relations,
    );
    let d = &drawings(&docx)[0];
    let [shape] = d.shapes.as_slice() else {
        panic!("{d:?}")
    };
    assert_eq!(shape.frame.x_emu, 100);
    assert_eq!(shape.fill, ShapeFill::Solid([0x12, 0x34, 0x56, 255]));
    let text = shape.text.as_ref().expect("text");
    let p = text.story.body[0].as_paragraph().expect("a paragraph");
    assert_eq!(p.text, "Step & one");
    assert_eq!(p.spans[0].style.font_size, Some(14.0));
    assert_eq!(p.spans[0].style.bold, Some(true));
    assert_eq!(text.frame.map(|f| f.width_emu), Some(4_980));
    /* Without the part: a labelled box. */
    let bare = &drawings(&docx_of(&xml, &[], &relations))[0];
    assert_eq!(bare.unsupported, Some(UnsupportedDrawing::SmartArt));
}

/// What the reader cannot draw says what it is; a watermark paints nothing
/// yet (issue #860) rather than a box over the page.
#[test]
fn what_is_not_understood_says_so() {
    let chart = inline("<c:chart xmlns:c=\"c\" r:id=\"rId1\"/>", "chart");
    let word_art = "<w:p><w:r><w:pict><v:shape type=\"#_x0000_t136\" \
        style=\"position:absolute;width:400pt;height:100pt\"><v:textpath string=\"DRAFT\"/>\
        </v:shape></w:pict></w:r></w:p>";
    let all = drawings(&docx_of(&body(&format!("{chart}{word_art}")), &[], &[]));
    assert_eq!(all[0].unsupported, Some(UnsupportedDrawing::Chart));
    assert_eq!((all[0].width_emu, all[0].height_emu), (1_000_000, 500_000));
    assert!(all[1].shapes.is_empty() && all[1].unsupported.is_none());
}

/// A VML shape draws its type's path; the type is written once per document.
#[test]
fn a_vml_shape_takes_the_path_of_its_type() {
    let pict = |inner: &str| format!("<w:p><w:r><w:pict>{inner}</w:pict></w:r></w:p>");
    let first = "<v:shapetype id=\"_x0000_t13\" coordsize=\"21600,21600\" adj=\"16200,5400\" \
        path=\"m@0,l@0@1,0@1,21600,10800xe\"><v:formulas><v:f eqn=\"val #0\"/><v:f eqn=\"val #1\"/>\
        </v:formulas></v:shapetype><v:shape type=\"#_x0000_t13\" style=\"width:50pt;height:20pt\" adj=\"10800\"/>";
    let second = "<v:shape type=\"#_x0000_t13\" style=\"position:absolute;margin-left:10pt;margin-top:5pt;\
        width:50pt;height:20pt;rotation:90;flip:x;z-index:-1\" filled=\"f\" strokecolor=\"blue\">\
        <v:stroke dashstyle=\"dash\" endarrow=\"block\"/></v:shape>";
    let unknown = "<v:shape type=\"#_x0000_t12\" style=\"width:50pt;height:20pt\"/>";
    let line = "<v:line from=\"0,0\" to=\"100pt,30pt\" strokeweight=\"3pt\"/>";
    let xml = body(&[first, second, unknown, line].map(pict).concat());
    let doc = read_docx(&docx_of(&xml, &[], &[])).expect("read").document;
    let objects = objects(&doc);
    let shape = |i: usize| objects[i].drawing.as_ref().expect("a drawing").shapes[0].clone();
    let path = |i: usize| match shape(i).geometry {
        ShapeGeometry::Custom(p) => p,
        g => panic!("{g:?}"),
    };
    assert_eq!(
        path(0),
        "p w=21600 h=21600\nM 10800 0\nL 10800 5400\nL 0 5400\nL 21600 10800\nZ\n"
    );
    assert!(path(1).contains("M 16200 0"), "its type's own value");
    assert_eq!(shape(1).fill, ShapeFill::None);
    assert_eq!(shape(1).frame.rotation, 5_400_000);
    assert!(shape(1).frame.flip_h);
    let stroke = shape(1).line.expect("a line");
    assert_eq!(stroke.dash, [4_000, 3_000]);
    assert_eq!(stroke.tail.map(|t| t.kind), Some(ArrowKind::Triangle));
    let anchor = objects[1].anchor.as_ref().expect("it floats");
    assert!(anchor.behind_doc);
    assert_eq!(preset(&shape(2)), "star5", "Word's own number for it");
    assert_eq!(shape(3).fill, ShapeFill::None);
    assert!(matches!(
        objects[3].kind,
        InlineKind::Image {
            width_emu: 1_270_000,
            height_emu: 381_000,
            ..
        }
    ));
}

/// Nested without end, wrong numbers, unknown names: something finite.
#[test]
fn a_hostile_drawing_is_read_to_its_end() {
    let deep = "<wpg:grpSp>".repeat(200) + &"</wpg:grpSp>".repeat(200);
    let group = format!(
        "<wpg:wgp><wpg:grpSpPr><a:xfrm rot=\"1e99\"><a:ext cx=\"-1\" cy=\"99999999999999\"/>\
         <a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></wpg:grpSpPr>{deep}\
         <wps:wsp><wps:spPr><a:xfrm><a:off x=\"NaN\" y=\"9e18\"/><a:ext cx=\"9e18\" cy=\"1\"/></a:xfrm>\
         <a:prstGeom prst=\"no such\"/><a:gradFill/><a:ln w=\"-3\"><a:solidFill/></a:ln></wps:spPr></wps:wsp></wpg:wgp>"
    );
    let d = &drawings(&docx_of(&body(&inline(&group, "g")), &[], &[]))[0];
    assert_eq!(d.shapes.len(), 1);
    assert_eq!(d.first_beyond_bound(), None);
}

/// A resize or a drag is saved in the object's own numbers: a turned shape in
/// an `mc:AlternateContent`, whose VML twin keeps the old ones, and a group
/// drawn at another size than its transform says.
#[test]
fn a_resized_or_dragged_shape_is_saved() {
    let member = "<wps:wsp><wps:spPr><a:xfrm rot=\"1800000\"><a:off x=\"0\" y=\"0\"/>\
        <a:ext cx=\"1000000\" cy=\"500000\"/></a:xfrm><a:prstGeom prst=\"heart\"/></wps:spPr></wps:wsp>";
    let floating = format!(
        "<w:p><w:r><mc:AlternateContent><mc:Choice Requires=\"wps\"> <w:drawing>\
         <wp:anchor behindDoc=\"0\" relativeHeight=\"2\"><wp:simplePos x=\"0\" y=\"0\"/>\
         <wp:positionH relativeFrom=\"column\"><wp:posOffset>1000</wp:posOffset></wp:positionH>\
         <wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>2000</wp:posOffset></wp:positionV>\
         <wp:extent cx=\"1000000\" cy=\"500000\"/><wp:wrapNone/><wp:docPr id=\"1\" name=\"Heart\"/>\
         <a:graphic><a:graphicData uri=\"s\">{member}</a:graphicData></a:graphic></wp:anchor>\
         </w:drawing></mc:Choice><mc:Fallback><w:pict><v:rect style=\"width:10pt;height:5pt\"/>\
         </w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>"
    );
    let group = format!(
        "<wpg:wgp><wpg:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"600000\" cy=\"500000\"/>\
         <a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"2000000\" cy=\"500000\"/></a:xfrm></wpg:grpSpPr>\
         {member}</wpg:wgp>"
    );
    let group = inline(&group, "g");
    let xml = body(&format!("{floating}{group}"));
    let archive = read_docx(&docx_of(&xml, &[], &[])).expect("read");
    let (first, second) = (engine::BlockPath::top(0), engine::BlockPath::top(1));
    let doc = archive
        .document
        .resize_inline_image_at(&first, 0, 2_000_000, 250_000)
        .move_floating_image_at(&first, 0, 3_000, 4_000)
        .resize_inline_image_at(&second, 0, 500_000, 1_000_000);
    let out = saved(&archive, &doc);

    let size = |w: i64, h: i64| format!("cx=\"{w}\" cy=\"{h}\"");
    let floating = floating
        .replace(&size(1_000_000, 500_000), &size(2_000_000, 250_000))
        .replace(">1000<", ">3000<")
        .replace(">2000<", ">4000<");
    let group = group
        .replacen(&size(1_000_000, 500_000), &size(500_000, 1_000_000), 1)
        .replace(&size(600_000, 500_000), &size(300_000, 1_000_000));
    assert_eq!(out, body(&format!("{floating}{group}")));

    let back = read_docx(&docx_of(&out, &[], &[])).expect("read again");
    let frames: Vec<[i64; 4]> = objects(&back.document)
        .iter()
        .map(|o| {
            let d = o.drawing.as_ref().expect("a drawing");
            let f = d.shapes[0].frame;
            [d.width_emu, d.height_emu, f.width_emu, f.height_emu]
        })
        .collect();
    assert_eq!(
        frames,
        [
            [2_000_000, 250_000, 2_000_000, 250_000],
            [500_000, 1_000_000, 250_000, 1_000_000],
        ]
    );
}
