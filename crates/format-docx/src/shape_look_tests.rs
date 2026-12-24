//! Issue #1304 - the look of a shape or text box is changed in its own bytes.

use crate::shape_look::{
    BoxFit, Ink, LineDash, LookTheme, ShapeLook, ShapeLookChange, look_of, with_look,
};
use crate::{read_docx, save_docx, test_fixtures};
use engine::{Block, BlockPath, DocumentTree, InlineKind, InlineObject};

const RED: Ink = Ink {
    rgb: [255, 0, 0],
    place: None,
};
const BLUE: Ink = Ink {
    rgb: [0, 0x70, 0xC0],
    place: None,
};

/// A document with one object, `xml`, in its one paragraph.
fn document(xml: &str) -> DocumentTree {
    let part = format!(
        "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>\
         <w:p><w:r><w:t>before</w:t></w:r><w:r>{xml}</w:r></w:p><w:sectPr/></w:body></w:document>"
    );
    read_docx(&test_fixtures::package_with_document_xml(&part, &[]))
        .expect("the document opens")
        .document
}

fn object(doc: &DocumentTree) -> &InlineObject {
    let Some(Block::Paragraph(p)) = doc.blocks.get(0) else {
        panic!("a paragraph");
    };
    &p.inline_objects[0]
}

fn changed(doc: &DocumentTree, change: &ShapeLookChange) -> DocumentTree {
    let theme = LookTheme::of(doc);
    let io = object(doc);
    let new = with_look(io, change, &theme)
        .expect("allowed")
        .expect("something to change");
    doc.try_edit_picture_at(&BlockPath::top(0), io.at, |io| {
        *io = new.clone();
        true
    })
    .expect("the object is there")
}

fn reopened(doc: &DocumentTree) -> DocumentTree {
    let bytes = save_docx(doc).expect("it saves");
    read_docx(&bytes).expect("it opens again").document
}

fn source(io: &InlineObject) -> String {
    match &io.kind {
        InlineKind::TextBox { story, .. } => story.source_xml.clone().unwrap_or_default(),
        _ => String::from_utf8(io.source_xml.clone().unwrap_or_default()).unwrap(),
    }
}

/// The change is made, seen at once, and seen again when the file is opened.
fn holds(xml: &str, change: &ShapeLookChange) -> (String, ShapeLook) {
    let doc = changed(&document(xml), change);
    let look = look_of(object(&doc)).expect("a shape");
    let again = reopened(&doc);
    assert_eq!(look_of(object(&again)).as_ref(), Some(&look), "reopened");
    let (now, then) = (object(&doc), object(&again));
    assert_eq!(now.drawing, then.drawing, "the drawing reads the same");
    assert_eq!(source(now), source(then), "its bytes were written");
    (source(now), look)
}

const NS: &str = "xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
    xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
    xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"";

fn drawing(properties: &str, rest: &str) -> String {
    format!(
        "<w:drawing {NS}><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
         <wp:extent cx=\"1800000\" cy=\"900000\"/><wp:docPr id=\"7\" name=\"Shape 7\" descr=\"kept\"/>\
         <wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\">\
         <wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/>\
         <a:ext cx=\"1800000\" cy=\"900000\"/></a:xfrm>{properties}</wps:spPr>{rest}</wps:wsp>\
         </a:graphicData></a:graphic></wp:inline></w:drawing>"
    )
}

/// `xml`, a [`drawing`], asking for `emu` on each side: the room of its outline
/// (issue #1447, `effect_extent::with_outline`).
fn with_room(xml: &str, emu: i64) -> String {
    let extent = "<wp:extent cx=\"1800000\" cy=\"900000\"/>";
    let room = format!("<wp:effectExtent l=\"{emu}\" t=\"{emu}\" r=\"{emu}\" b=\"{emu}\"/>");
    xml.replace(extent, &format!("{extent}{room}"))
}

const ELLIPSE: &str = "<a:prstGeom prst=\"ellipse\"><a:avLst/></a:prstGeom>";
const STYLE: &str = "<wps:style><a:lnRef idx=\"2\"><a:schemeClr val=\"accent1\"/></a:lnRef>\
    <a:fillRef idx=\"1\"><a:schemeClr val=\"accent1\"/></a:fillRef>\
    <a:effectRef idx=\"0\"><a:schemeClr val=\"accent1\"/></a:effectRef>\
    <a:fontRef idx=\"minor\"><a:schemeClr val=\"lt1\"/></a:fontRef></wps:style>";
const BODY: &str = "<wps:bodyPr rot=\"0\" anchor=\"ctr\"/>";
const TEXT: &str =
    "<wps:txbx><w:txbxContent><w:p><w:r><w:t>inside</w:t></w:r></w:p></w:txbxContent></wps:txbx>";

#[test]
fn a_fill_and_an_outline_take_their_places_and_nothing_else_moves() {
    let effect =
        "<a:effectLst><a:glow rad=\"63500\"><a:srgbClr val=\"FF0000\"/></a:glow></a:effectLst>";
    let xml = drawing(&format!("{ELLIPSE}{effect}"), &format!("{STYLE}{BODY}"));
    let (src, look) = holds(
        &xml,
        &ShapeLookChange {
            fill: Some(Some(RED)),
            outline: Some(Some(BLUE)),
            width_emu: Some(28_575),
            dash: Some(LineDash::LongDashDot),
            ..Default::default()
        },
    );
    assert_eq!(look.fill, Some([255, 0, 0, 255]));
    assert_eq!(look.outline, Some([0, 0x70, 0xC0, 255]));
    assert_eq!(
        (look.width_emu, look.dash),
        (28_575, Some(LineDash::LongDashDot))
    );
    let new = "<a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill>\
        <a:ln w=\"28575\"><a:solidFill><a:srgbClr val=\"0070C0\"/></a:solidFill>\
        <a:prstDash val=\"lgDashDot\"/></a:ln>";
    /* Half of 28 575 is held by 3 steps of 6 350; one less is asked for. */
    let dressed = xml.replace(effect, &format!("{new}{effect}"));
    assert_eq!(src, with_room(&dressed, 12_700));
}

#[test]
fn only_the_part_of_a_line_that_was_changed_is_new() {
    let line = "<a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill>\
        <a:ln w=\"12700\" cmpd=\"dbl\"><a:solidFill><a:schemeClr val=\"accent2\"/></a:solidFill>\
        <a:prstDash val=\"dash\"/><a:miter lim=\"800000\"/><a:tailEnd type=\"triangle\"/></a:ln>";
    let xml = drawing(&format!("{ELLIPSE}{line}"), BODY);
    let (src, look) = holds(
        &xml,
        &ShapeLookChange {
            width_emu: Some(57_150),
            ..Default::default()
        },
    );
    /* The line of 1 pt asked for nothing. Half of 57 150 is held by 5 steps of
    6 350; one less is asked for. */
    let wider = xml.replace("w=\"12700\"", "w=\"57150\"");
    assert_eq!(src, with_room(&wider, 25_400));
    assert_eq!(look.dash, Some(LineDash::Dash));
    let (src, look) = holds(
        &xml,
        &ShapeLookChange {
            outline: Some(None),
            ..Default::default()
        },
    );
    let color = "<a:solidFill><a:schemeClr val=\"accent2\"/></a:solidFill>";
    assert_eq!(src, xml.replace(color, "<a:noFill/>"));
    assert!(!look.outlined);
}

#[test]
fn a_shape_that_only_its_style_paints_can_lose_its_paint_and_get_it_back() {
    let xml = drawing(ELLIPSE, &format!("{STYLE}{BODY}"));
    let doc = document(&xml);
    let look = look_of(object(&doc)).expect("a shape");
    assert!(look.filled && look.outlined, "{look:?}");
    let none = ShapeLookChange {
        fill: Some(None),
        outline: Some(None),
        ..Default::default()
    };
    let bare = changed(&doc, &none);
    let look = look_of(object(&bare)).expect("a shape");
    assert!(!look.filled && !look.outlined, "{look:?}");
    /* The same again changes nothing. */
    let theme = LookTheme::of(&bare);
    assert_eq!(with_look(object(&bare), &none, &theme), Ok(None));
    /* Dashes alone bring a line. */
    let dashed = changed(
        &bare,
        &ShapeLookChange {
            dash: Some(LineDash::RoundDot),
            ..Default::default()
        },
    );
    let look = look_of(object(&dashed)).expect("a shape");
    assert_eq!(look.outline, Some([0, 0, 0, 255]));
    assert_eq!(look.dash, Some(LineDash::RoundDot));
    assert!(source(object(&dashed)).contains("<a:ln cap=\"rnd\"><a:solidFill>"));
    let plain = changed(
        &dashed,
        &ShapeLookChange {
            dash: Some(LineDash::Solid),
            ..Default::default()
        },
    );
    assert_eq!(look_of(object(&plain)).unwrap().dash, Some(LineDash::Solid));
}

#[test]
fn every_kind_of_dash_is_read_back_from_drawingml_and_from_vml() {
    let ml = drawing(ELLIPSE, &format!("{STYLE}{BODY}"));
    let vml = format!(
        "<w:pict {VML_NS}><v:rect id=\"r\" style=\"width:100pt;height:50pt\" strokeweight=\"1pt\"/></w:pict>"
    );
    for dash in [
        LineDash::RoundDot,
        LineDash::SquareDot,
        LineDash::Dash,
        LineDash::DashDot,
        LineDash::LongDash,
        LineDash::LongDashDot,
        LineDash::LongDashDotDot,
    ] {
        for xml in [&ml, &vml] {
            let change = ShapeLookChange {
                dash: Some(dash),
                ..Default::default()
            };
            assert_eq!(holds(xml, &change).1.dash, Some(dash));
        }
    }
}

const VML_NS: &str =
    "xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\"";

#[test]
fn a_vml_shape_keeps_every_byte_the_change_is_not_about() {
    let xml = format!(
        "<w:pict {VML_NS}><v:oval id=\"o\" style=\"width:100pt;height:50pt\" fillcolor=\"yellow\" \
         strokecolor=\"#123456\" strokeweight=\"2pt\"><v:fill color2=\"red\" type=\"gradient\"/>\
         <v:shadow on=\"t\" opacity=\".5\"/></v:oval></w:pict>"
    );
    let (src, look) = holds(
        &xml,
        &ShapeLookChange {
            fill: Some(Some(BLUE)),
            width_emu: Some(38_100),
            ..Default::default()
        },
    );
    let expected = xml
        .replace("\"yellow\"", "\"#0070c0\"")
        .replace("\"2pt\"", "\"3pt\" filled=\"t\"")
        .replace("<v:fill color2=\"red\" type=\"gradient\"/>", "");
    assert_eq!(src, expected);
    assert_eq!(look.fill, Some([0, 0x70, 0xC0, 255]));
    assert_eq!(look.outline, Some([0x12, 0x34, 0x56, 255]));
    let (src, look) = holds(
        &xml,
        &ShapeLookChange {
            outline: Some(None),
            fill: Some(None),
            ..Default::default()
        },
    );
    assert!(
        src.contains("filled=\"f\"") && src.contains("stroked=\"f\""),
        "{src}"
    );
    assert!(!look.filled && !look.outlined);
}

#[test]
fn the_twin_for_word_2007_says_what_the_drawing_says() {
    let vml = "<w:pict><v:rect id=\"t\" style=\"width:141.75pt;height:70.85pt\" o:gfxdata=\"UEsDBB\" \
        fillcolor=\"white\" strokeweight=\".5pt\"><v:textbox style=\"layout-flow:horizontal\">\
        <w:txbxContent><w:p><w:r><w:t>inside</w:t></w:r></w:p></w:txbxContent></v:textbox></v:rect></w:pict>";
    let ml = drawing(
        "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:solidFill><a:schemeClr val=\"lt1\"/></a:solidFill>\
         <a:ln w=\"6350\"><a:solidFill><a:prstClr val=\"black\"/></a:solidFill></a:ln>",
        &format!(
            "{TEXT}<wps:bodyPr rot=\"0\" vert=\"horz\" lIns=\"91440\" tIns=\"45720\"><a:noAutofit/></wps:bodyPr>"
        ),
    );
    let xml = format!(
        "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
         {VML_NS} {NS}><mc:Choice Requires=\"wps\">{ml}</mc:Choice><mc:Fallback>{vml}</mc:Fallback>\
         </mc:AlternateContent>"
    );
    let (src, look) = holds(
        &xml,
        &ShapeLookChange {
            fill: Some(Some(RED)),
            outline: Some(Some(BLUE)),
            insets_emu: Some([180_000, 45_720, 91_440, 0]),
            fit: Some(BoxFit::ToText),
            ..Default::default()
        },
    );
    assert_eq!(look.insets_emu, Some([180_000, 45_720, 91_440, 0]));
    assert_eq!(look.fits_text, Some(true));
    assert!(
        src.contains("lIns=\"180000\" tIns=\"45720\" bIns=\"0\"><a:spAutoFit/></wps:bodyPr>"),
        "{src}"
    );
    let twin = &src[src.find("<mc:Fallback>").unwrap()..];
    for says in [
        "fillcolor=\"#ff0000\"",
        "strokecolor=\"#0070c0\"",
        "strokeweight=\".5pt\"",
        "inset=\"14.1732pt,3.6pt,7.2pt,0\"",
        "mso-fit-shape-to-text:t",
        "<w:t>inside</w:t>",
    ] {
        assert!(twin.contains(says), "{says} in {twin}");
    }
    assert!(!src.contains("gfxdata"), "it says the old look");
}

#[test]
fn a_box_made_here_gets_its_markup_and_keeps_its_text() {
    let doc = document(&drawing(ELLIPSE, BODY));
    let (doc, host, at) = doc.insert_text_box_at(
        engine::LogicalPos {
            path: BlockPath::top(0),
            offset: 0,
        },
        2_000_000,
        1_000_000,
    );
    let io = |doc: &DocumentTree| {
        let p = doc.paragraph_at_path(&host).expect("its paragraph").clone();
        p.inline_objects
            .iter()
            .find(|o| o.at == at)
            .expect("the box")
            .clone()
    };
    let theme = LookTheme::of(&doc);
    let change = ShapeLookChange {
        fill: Some(Some(Ink::of_palette(doc.theme.as_deref(), 4, 80))),
        dash: Some(LineDash::Dash),
        insets_emu: Some([0, 0, 0, 0]),
        fit: Some(BoxFit::ToText),
        ..Default::default()
    };
    let new = with_look(&io(&doc), &change, &theme).unwrap().unwrap();
    let doc = doc
        .try_edit_picture_at(&host, at, |io| {
            *io = new.clone();
            true
        })
        .unwrap();
    let look = look_of(&io(&doc)).unwrap();
    assert_eq!(look.dash, Some(LineDash::Dash));
    assert_eq!(look.insets_emu, Some([0; 4]));
    assert_eq!(look.fits_text, Some(true));
    let again = reopened(&doc);
    assert_eq!(look_of(&io(&again)), Some(look));

    /* Moved and resized since: the file has it. */
    let moved = doc
        .try_edit_picture_at(&host, at, |io| {
            if let InlineKind::TextBox { height_emu, .. } = &mut io.kind {
                *height_emu = 700_000;
            }
            let anchor = io.anchor.as_deref_mut().expect("it floats");
            anchor.position_h.offset = engine::FloatOffset::Emu(360_000);
            true
        })
        .unwrap();
    let there = io(&reopened(&moved));
    let InlineKind::TextBox {
        width_emu,
        height_emu,
        ..
    } = there.kind
    else {
        panic!("a text box");
    };
    assert_eq!((width_emu, height_emu), (2_000_000, 700_000));
    let place = there.anchor.expect("it floats").position_h.offset;
    assert_eq!(place, engine::FloatOffset::Emu(360_000));
}

#[test]
fn what_is_not_one_shape_is_refused_in_words() {
    let line = drawing(
        "<a:prstGeom prst=\"line\"><a:avLst/></a:prstGeom>",
        &format!("{STYLE}{BODY}"),
    );
    let doc = document(&line);
    let theme = LookTheme::of(&doc);
    let look = look_of(object(&doc)).unwrap();
    assert!(!look.can_fill && look.insets_emu.is_none() && look.fits_text.is_none());
    for change in [
        ShapeLookChange {
            fill: Some(Some(RED)),
            ..Default::default()
        },
        ShapeLookChange {
            insets_emu: Some([0; 4]),
            ..Default::default()
        },
        ShapeLookChange {
            fit: Some(BoxFit::ToText),
            ..Default::default()
        },
    ] {
        assert!(
            with_look(object(&doc), &change, &theme).is_err(),
            "{change:?}"
        );
    }
    let turned = drawing(
        "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>",
        &format!("{TEXT}<wps:bodyPr vert=\"vert270\"/>"),
    );
    assert_eq!(look_of(object(&document(&turned))).unwrap().fits_text, None);
}
