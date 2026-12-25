use super::{ShapeTheme, parse};
use crate::read_docx;
use crate::test_fixtures::{SHAPES_DOCUMENT_XML, docx_of, shapes_docx};
use engine::drawing::{
    ArrowKind, Drawing, FULL_SCALE, GradientRun, OnResize, Shape, ShapeFill, ShapeFrame,
    ShapeGeometry, ShapeLineJoin, UnsupportedDrawing,
};
use engine::{Alignment, Block, DocumentTree, FloatOffset, InlineKind, InlineObject};
use std::collections::HashMap;

/// Every object of the body with its drawing, in document order.
fn objects(doc: &DocumentTree) -> Vec<InlineObject> {
    doc.blocks
        .iter()
        .filter_map(Block::as_paragraph)
        .flat_map(|p| p.inline_objects.iter().cloned())
        .collect()
}

/// The drawings of the body, in order. (Word's horizontal line is no shape.)
fn drawings(docx: &[u8]) -> Vec<Drawing> {
    let doc = read_docx(docx).expect("read").document;
    objects(&doc)
        .iter()
        .filter(|o| !matches!(o.kind, InlineKind::HorizontalLine(_)))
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

fn pict(inner: &str) -> String {
    format!("<w:p><w:r><w:pict>{inner}</w:pict></w:r></w:p>")
}

/// The objects of a document with this body.
fn objects_of(content: &str) -> Vec<InlineObject> {
    objects(
        &read_docx(&docx_of(&body(content), &[], &[]))
            .expect("read")
            .document,
    )
}

fn drawing_of(o: &InlineObject) -> &Drawing {
    o.drawing.as_deref().expect("a drawing")
}

fn box_of(f: &ShapeFrame) -> [i64; 4] {
    [f.x_emu, f.y_emu, f.width_emu, f.height_emu]
}

/// Where a floating object stands from what it is anchored to.
fn offsets(o: &InlineObject) -> (FloatOffset, FloatOffset) {
    let a = o.anchor.as_ref().expect("it floats");
    (a.position_h.offset, a.position_v.offset)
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
    let nested = &all[19];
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
fn vml_shapes() {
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
}

/// The document's own theme decides what a style reference looks like; a
/// document without one gets Office's.
#[test]
fn a_style_reference_without_a_theme_is_offices() {
    let all = drawings(&shapes_docx());
    let blue = &all[17].shapes[0];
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

/// What the reader cannot draw says what it is.
#[test]
fn what_is_not_understood_says_so() {
    let chart = inline("<c:chart xmlns:c=\"c\" r:id=\"rId1\"/>", "chart");
    let word_art = "<w:p><w:r><w:pict><v:shape type=\"#_x0000_t136\" \
        style=\"width:400pt;height:100pt\"><v:textpath string=\"DRAFT\"/>\
        </v:shape></w:pict></w:r></w:p>";
    let all = drawings(&docx_of(&body(&format!("{chart}{word_art}")), &[], &[]));
    assert_eq!(all[0].unsupported, Some(UnsupportedDrawing::Chart));
    assert_eq!((all[0].width_emu, all[0].height_emu), (1_000_000, 500_000));
    assert_eq!(all[1].unsupported, Some(UnsupportedDrawing::WordArt));
    assert_eq!(
        (all[1].width_emu, all[1].height_emu),
        (5_080_000, 1_270_000)
    );
}

/// Word's horizontal line and a text watermark are objects of their own
/// (issue #860): nothing makes a drawing of them.
#[test]
fn a_horizontal_line_and_a_watermark_are_no_shapes() {
    let pict = |inner: &str| format!("<w:p><w:r><w:pict>{inner}</w:pict></w:r></w:p>");
    let xml = [
        "<v:rect style=\"width:0;height:1.5pt\" o:hr=\"t\" fillcolor=\"#a0a0a0\"/>",
        "<v:shape type=\"#_x0000_t136\" style=\"position:absolute;width:400pt;height:100pt\">\
         <v:textpath string=\"DRAFT\"/></v:shape>",
    ]
    .map(pict)
    .concat();
    let doc = read_docx(&docx_of(&body(&xml), &[], &[]));
    let all = objects(&doc.expect("read").document);
    assert!(matches!(all[0].kind, InlineKind::HorizontalLine(_)));
    assert!(matches!(all[1].kind, InlineKind::Watermark(_)));
    assert!(all.iter().all(|o| o.drawing.is_none()));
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

/// The size and the place of a VML group are its own. The scan of its bytes
/// knows only those of its first member (#990).
#[test]
fn a_vml_group_with_text_has_its_own_size_and_place() {
    let text = |left: i32, t: &str| {
        format!(
            "<v:shape style=\"position:absolute;left:{left};top:100;width:2000;height:500;\
             v-text-anchor:middle\"><v:textbox inset=\"2pt,1pt,2pt,1pt\"><w:txbxContent><w:p><w:r>\
             <w:t>{t}</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape>"
        )
    };
    let group = |inner: &str| {
        pict(&format!(
            "<v:group style=\"position:absolute;margin-left:100pt;margin-top:20pt;width:300pt;\
             height:150pt\" coordsize=\"6000,3000\">{inner}</v:group>"
        ))
    };
    let last = "<v:rect style=\"left:0;top:0;width:6000;height:3000\"/>";
    let one = group(&format!("{}{last}", text(500, "One")));
    let two = group(&format!("{}{}", text(500, "One"), text(3_000, "Two")));
    let all = objects_of(&format!("{one}{two}"));
    for o in &all {
        let (InlineKind::TextBox {
            width_emu,
            height_emu,
            ..
        }
        | InlineKind::Image {
            width_emu,
            height_emu,
            ..
        }) = &o.kind
        else {
            panic!("{:?}", o.kind)
        };
        assert_eq!((*width_emu, *height_emu), (3_810_000, 1_905_000));
        assert_eq!(
            offsets(o),
            (FloatOffset::Emu(1_270_000), FloatOffset::Emu(254_000))
        );
        assert_eq!(
            box_of(&drawing_of(o).shapes[0].frame),
            [317_500, 63_500, 1_270_000, 317_500]
        );
    }
    /* The one text keeps the place its own shape gives it. */
    let InlineKind::TextBox { story, .. } = &all[0].kind else {
        panic!("one text can be typed into")
    };
    assert_eq!(
        (story.inset_left_emu, story.inset_top_emu),
        (25_400, 12_700)
    );
    assert_eq!(story.v_align, engine::TextBoxVAlign::Center);
}

/// A VML line stands where its points say and runs the way its `flip` says,
/// alone and in a group.
#[test]
fn a_vml_line_stands_where_its_points_say() {
    let all = objects_of(
        &[
            "<v:line style=\"position:absolute;flip:y;z-index:1\" from=\"9pt,24pt\" to=\"109pt,74pt\"/>",
            "<v:line style=\"position:absolute\" from=\",9pt\" to=\"50pt,9pt\"/>",
            "<v:group style=\"width:100pt;height:100pt\" coordorigin=\",10\" coordsize=\"100,100\">\
             <v:line style=\"flip:y\" from=\"10,20\" to=\"60,45\"/></v:group>",
        ]
        .map(pict)
        .concat(),
    );
    assert_eq!(
        offsets(&all[0]),
        (FloatOffset::Emu(114_300), FloatOffset::Emu(304_800))
    );
    let up = drawing_of(&all[0]).shapes[0].frame;
    assert_eq!(box_of(&up), [0, 0, 1_270_000, 635_000]);
    assert!(up.flip_v && !up.flip_h, "{up:?}");
    /* A zero left out. */
    assert_eq!(
        offsets(&all[1]),
        (FloatOffset::Emu(0), FloatOffset::Emu(114_300))
    );
    let inner = drawing_of(&all[2]).shapes[0].frame;
    assert_eq!(box_of(&inner), [127_000, 127_000, 635_000, 317_500]);
    assert!(inner.flip_v, "{inner:?}");
}

/// A group counts in units of its own, as many as it likes; what comes out
/// in the drawing is bounded.
#[test]
fn a_group_may_count_in_more_units_than_a_page_has() {
    let group = |space: i64, x: i64| {
        inline(
            &format!(
                "<wpg:wgp><wpg:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/>\
                 <a:ext cx=\"1000000\" cy=\"500000\"/><a:chOff x=\"0\" y=\"0\"/>\
                 <a:chExt cx=\"{space}\" cy=\"{space}\"/></a:xfrm></wpg:grpSpPr>\
                 <wps:wsp><wps:spPr><a:xfrm><a:off x=\"{x}\" y=\"0\"/>\
                 <a:ext cx=\"{space}\" cy=\"{space}\"/></a:xfrm><a:prstGeom prst=\"ellipse\"/>\
                 </wps:spPr></wps:wsp></wpg:wgp>"
            ),
            "g",
        )
    };
    let all = objects_of(&(group(40_000_000, 30_000_000) + &group(1, 20_000_000)));
    assert_eq!(
        box_of(&drawing_of(&all[0]).shapes[0].frame),
        [750_000, 0, 1_000_000, 500_000]
    );
    assert_eq!(drawing_of(&all[1]).first_beyond_bound(), None);
}

/// A text box on a drawing canvas stands in its own place on it, and a resize
/// of the canvas leaves it alone.
#[test]
fn a_text_box_on_a_canvas_is_a_part_of_it() {
    let canvas = "<wpc:wpc><wpc:bg/><wpc:whole/><wps:wsp><wps:spPr><a:xfrm>\
        <a:off x=\"100000\" y=\"50000\"/><a:ext cx=\"300000\" cy=\"200000\"/></a:xfrm>\
        <a:prstGeom prst=\"rect\"/></wps:spPr><wps:txbx><w:txbxContent><w:p><w:r><w:t>Box</w:t></w:r>\
        </w:p></w:txbxContent></wps:txbx><wps:bodyPr lIns=\"1000\"/></wps:wsp></wpc:wpc>";
    let all = objects_of(&inline(canvas, "c"));
    assert!(matches!(all[0].kind, InlineKind::TextBox { .. }));
    let d = drawing_of(&all[0]);
    assert_eq!(d.on_resize, OnResize::Canvas);
    let boxes: Vec<_> = d.shapes.iter().map(|s| box_of(&s.frame)).collect();
    assert_eq!(
        boxes,
        [
            [0, 0, 1_000_000, 500_000],
            [100_000, 50_000, 300_000, 200_000]
        ]
    );
    assert!(d.shapes[1].own_story);
}

/// What a shape's own line says of its corners and dashes stands before what
/// its style's line says, whichever of them that is.
#[test]
fn a_line_takes_its_corners_and_dashes_from_the_first_that_names_them() {
    let theme = b"<a:theme><a:themeElements><a:fmtScheme><a:lnStyleLst><a:ln w=\"6350\">\
        <a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>\
        <a:custDash><a:ds d=\"500000\" sp=\"100000\"/></a:custDash><a:miter lim=\"800000\"/></a:ln>\
        </a:lnStyleLst></a:fmtScheme></a:themeElements></a:theme>";
    let theme = ShapeTheme::read(None, Some(theme));
    let style = &parse(b"<a:lnRef idx=\"1\"><a:srgbClr val=\"FF0000\"/></a:lnRef>")[0];
    let line = |own: &[u8]| {
        let line = theme.line(parse(own).first(), Some(style), &HashMap::new());
        let line = line.expect("a line");
        (line.join, line.dash)
    };
    assert_eq!(line(b""), (ShapeLineJoin::Miter, vec![5_000, 1_000]));
    assert_eq!(
        line(b"<a:ln><a:prstDash val=\"solid\"/><a:round/></a:ln>"),
        (ShapeLineJoin::Round, vec![])
    );
    /* A VML shape with dashes keeps the sharp corners of its type. */
    let vml = "<v:shapetype id=\"_x0000_t202\" path=\"m,l,1000e\"><v:stroke joinstyle=\"miter\"/>\
        </v:shapetype><v:shape type=\"#_x0000_t202\" style=\"width:9pt;height:9pt\">\
        <v:stroke dashstyle=\"dash\"/></v:shape>";
    let all = objects_of(&pict(vml));
    let line = drawing_of(&all[0]).shapes[0].line.clone().expect("a line");
    assert_eq!(
        (line.join, line.dash),
        (ShapeLineJoin::Miter, vec![4_000, 3_000])
    );
}

/// In a drawing's text left and right are sides of the box; the model's start
/// and end turn with the direction (Arabic SmartArt).
#[test]
fn the_sides_of_right_to_left_smart_art_text() {
    let theme = ShapeTheme::read(None, None);
    let side = |props: &str| {
        let body = format!("<dsp:txBody><a:p><a:pPr {props}/></a:p></dsp:txBody>");
        let blocks = super::super::shape_text::paragraphs(&parse(body.as_bytes())[0], &theme);
        blocks[0].as_paragraph().expect("text").props.alignment
    };
    assert_eq!(side("algn=\"r\""), Some(Alignment::End));
    assert_eq!(side("algn=\"r\" rtl=\"1\""), None, "the right is its start");
    assert_eq!(side("algn=\"l\" rtl=\"1\""), Some(Alignment::End));
    assert_eq!(side("algn=\"ctr\" rtl=\"1\""), Some(Alignment::Center));
    for (algn, way) in [
        ("just", Alignment::Justify),
        ("justLow", Alignment::LowKashida),
        ("dist", Alignment::Distribute),
        ("thaiDist", Alignment::Justify),
    ] {
        assert_eq!(side(&format!("algn=\"{algn}\"")), Some(way), "{algn}");
    }
}

/// Shapes with text inside shapes with text are read as deep as the model
/// nests them: a snapshot of a deeper document could not be restored.
#[test]
fn nested_texts_stop_at_the_depth_of_the_model() {
    let dml = |inner: &str| {
        inline(
            &format!(
                "<wps:wsp><wps:spPr><a:prstGeom prst=\"ellipse\"/></wps:spPr><wps:txbx>\
                 <w:txbxContent><w:p><w:r><w:t>x</w:t></w:r></w:p>{inner}</w:txbxContent>\
                 </wps:txbx></wps:wsp>"
            ),
            "s",
        )
    };
    let vml = |inner: &str| {
        pict(&format!(
            "<v:oval style=\"width:9pt;height:9pt\"><v:textbox><w:txbxContent><w:p><w:r><w:t>x</w:t>\
             </w:r></w:p>{inner}</w:txbxContent></v:textbox></v:oval>"
        ))
    };
    for wrap in [&dml as &dyn Fn(&str) -> String, &vml] {
        let nested = (0..6).fold(String::new(), |inner, _| wrap(&inner));
        let doc = read_docx(&docx_of(&body(&nested), &[], &[]))
            .expect("read")
            .document;
        assert_eq!(doc.nesting_excess(), None);
        assert_eq!(objects(&doc).len(), 1);
    }
}

/// A VML shape type is written once in a part: a later note's shape finds the
/// one an earlier note brought.
#[test]
fn a_shape_type_is_known_to_the_later_notes_of_its_part() {
    let shape = "<v:shape type=\"#own\" style=\"width:9pt;height:9pt\"/>";
    let kind = "<v:shapetype id=\"own\" coordsize=\"9,9\" path=\"m,l9,9e\"/>";
    let notes = |prefix: &str| -> String {
        (1..=8)
            .map(|id| {
                let kind = if id == 1 { kind } else { "" };
                format!(
                    "<w:footnote w:id=\"{id}\">{}</w:footnote>",
                    pict(&format!("{prefix}{kind}{shape}"))
                )
            })
            .collect()
    };
    let (head, _) = SHAPES_DOCUMENT_XML.split_once("<w:body>").expect("a body");
    let head = head.replace("<w:document", "<w:footnotes");
    let part = format!("{head}{}</w:footnotes>", notes(""));
    let refs: String = (1..=8)
        .map(|id| format!("<w:p><w:r><w:footnoteReference w:id=\"{id}\"/></w:r></w:p>"))
        .collect();
    let docx = docx_of(
        &body(&refs),
        &[("word/footnotes.xml", part.as_bytes())],
        &[(
            "rId1",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes",
            "footnotes.xml",
        )],
    );
    let doc = read_docx(&docx).expect("read").document;
    assert_eq!(doc.footnote_stories.len(), 8);
    for (id, note) in &doc.footnote_stories {
        let p = note.body[0].as_paragraph().expect("text");
        let d = drawing_of(&p.inline_objects[0]);
        assert_eq!(preset(&d.shapes[0]), "custom", "note {id}");
    }
}

/// A small file does not become a large document: a type or a part that is
/// written once and named by many is read again only within a budget, a
/// formula's 1e300 is not written out, and a gradient has an end.
#[test]
fn what_is_written_once_is_not_read_without_end() {
    let kind = format!(
        "<v:shapetype id=\"t\" coordsize=\"9,9\" path=\"m{}\"><v:formulas><v:f eqn=\"prod 1e300 1 1\"/>\
         </v:formulas></v:shapetype>",
        "@0".repeat(90_000)
    );
    let shapes = "<v:shape type=\"#t\" style=\"width:9;height:9\"/>".repeat(60);
    let group = format!(
        "{kind}<v:group style=\"width:9pt;height:9pt\" coordsize=\"9,9\">{shapes}</v:group>"
    );
    let all = objects_of(&pict(&group));
    let d = drawing_of(&all[0]);
    let written: usize = d
        .shapes
        .iter()
        .map(|s| match &s.geometry {
            ShapeGeometry::Custom(path) => path.len(),
            ShapeGeometry::Preset { .. } => 0,
        })
        .sum();
    assert_eq!(d.shapes.len(), 60);
    assert_eq!(preset(&d.shapes[0]), "custom");
    assert_eq!(preset(&d.shapes[59]), "rect");
    assert!(written < super::MAX_READ_AGAIN + (4 << 20), "{written}");

    let stop = "<a:gs pos=\"0\"><a:srgbClr val=\"000000\"/></a:gs>";
    let props = format!(
        "<a:spPr><a:gradFill><a:gsLst>{}</a:gsLst></a:gradFill></a:spPr>",
        stop.repeat(1_000)
    );
    let fill =
        ShapeTheme::read(None, None).fill(&parse(props.as_bytes())[0], None, &HashMap::new(), None);
    let Some(ShapeFill::Gradient(g)) = fill else {
        panic!("{fill:?}")
    };
    assert_eq!(g.stops.len(), 64);
}

/// The drawing part of SmartArt counts too: every object that names it shows
/// it, up to the budget.
#[test]
fn a_smart_art_part_is_not_read_without_end() {
    let ids = "<dgm:relIds xmlns:dgm=\"d\" r:dm=\"rId1\"/>";
    let data = b"<dgm:dataModel xmlns:dgm=\"d\"><dgm:extLst><a:ext xmlns:a=\"a\">\
        <dsp:dataModelExt xmlns:dsp=\"s\" relId=\"rId6\"/></a:ext></dgm:extLst></dgm:dataModel>";
    let drawing = format!(
        "<dsp:drawing xmlns:dsp=\"s\" xmlns:a=\"a\"><!--{}--><dsp:spTree><dsp:sp><dsp:spPr/></dsp:sp>\
         </dsp:spTree></dsp:drawing>",
        " ".repeat(super::MAX_READ_AGAIN / 8)
    );
    let docx = docx_of(
        &body(&inline(ids, "d").repeat(12)),
        &[
            ("word/diagrams/data1.xml", data.as_slice()),
            ("word/diagrams/drawing1.xml", drawing.as_bytes()),
        ],
        &[
            ("rId1", "x/diagramData", "diagrams/data1.xml"),
            ("rId6", "x/diagramDrawing", "diagrams/drawing1.xml"),
        ],
    );
    let all = drawings(&docx);
    let shown = all.iter().filter(|d| d.unsupported.is_none()).count();
    assert_eq!(all.len(), 12);
    assert!((8..=10).contains(&shown), "{shown}");
    assert_eq!(all[0].on_resize, OnResize::Keep);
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
    let far = "<v:group style=\"width:9pt;height:9pt\" coordsize=\"1e300,nan\">\
        <v:line from=\"1e300,-1e300\" to=\"-1e300,inf\"/>\
        <v:rect style=\"left:-1e300;top:1e300;width:1e300;height:nan\"/></v:group>";
    let all = drawings(&docx_of(
        &body(&(inline(&group, "g") + &pict(far))),
        &[],
        &[],
    ));
    assert_eq!(all[0].shapes.len(), 1);
    assert_eq!(all[1].shapes.len(), 2);
    assert!(all.iter().all(|d| d.first_beyond_bound().is_none()));
}

/// A resize or a drag is saved in the object's own numbers: a turned shape in
/// an `mc:AlternateContent` (its VML twin: `vml_patch_tests`) and a group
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
