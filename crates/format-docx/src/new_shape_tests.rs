//! Issue #1305 - a new shape is Word's markup; the page shows what the file
//! says when it is opened again.

use crate::new_shape::{NewShape, takes_text, with_text};
use crate::shape_look::{LookTheme, look_of};
use crate::{read_docx, save_docx, test_fixtures};
use engine::{Block, BlockPath, DocumentTree, FloatAnchor, InlineKind, InlineObject, LogicalPos};

const SIZE: (i64, i64) = (1_800_000, 900_000);

const ALL: [NewShape; 6] = [
    NewShape::Line,
    NewShape::Arrow,
    NewShape::Rectangle,
    NewShape::RoundedRectangle,
    NewShape::Ellipse,
    NewShape::SpeechBubble,
];

const THEME: &str = "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"T\">\
    <a:themeElements><a:clrScheme name=\"T\">\
    <a:dk1><a:srgbClr val=\"000000\"/></a:dk1><a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1>\
    <a:dk2><a:srgbClr val=\"0E2841\"/></a:dk2><a:lt2><a:srgbClr val=\"E8E8E8\"/></a:lt2>\
    <a:accent1><a:srgbClr val=\"C04000\"/></a:accent1><a:accent2><a:srgbClr val=\"E97132\"/></a:accent2>\
    <a:accent3><a:srgbClr val=\"196B24\"/></a:accent3><a:accent4><a:srgbClr val=\"0F9ED5\"/></a:accent4>\
    <a:accent5><a:srgbClr val=\"A02B93\"/></a:accent5><a:accent6><a:srgbClr val=\"4EA72E\"/></a:accent6>\
    <a:hlink><a:srgbClr val=\"467886\"/></a:hlink><a:folHlink><a:srgbClr val=\"96607D\"/></a:folHlink>\
    </a:clrScheme></a:themeElements></a:theme>";

fn opened(bytes: &[u8]) -> DocumentTree {
    read_docx(bytes).expect("it opens").document
}

fn reopened(doc: &DocumentTree) -> DocumentTree {
    opened(&save_docx(doc).expect("it saves"))
}

/// "some text", with a theme or without one.
fn document(theme: bool) -> DocumentTree {
    let part = "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
        <w:body><w:p><w:r><w:t>some text</w:t></w:r></w:p><w:sectPr/></w:body></w:document>";
    let plain = test_fixtures::package_with_document_xml(part, &[]);
    opened(&match theme {
        true => test_fixtures::with_theme_parts(&plain, THEME, None),
        false => plain,
    })
}

fn object(doc: &DocumentTree) -> &InlineObject {
    let Some(Block::Paragraph(p)) = doc.blocks.get(0) else {
        panic!("a paragraph");
    };
    &p.inline_objects[0]
}

fn put(doc: &DocumentTree, shape: NewShape) -> DocumentTree {
    let path = BlockPath::top(0);
    let anchor = doc.new_anchor_at(&path);
    let new = shape.object(SIZE, anchor, doc.next_drawing_id(), &LookTheme::of(doc));
    let at = LogicalPos::new(path, 4);
    let (doc, at) = doc
        .insert_object_at(&at, new.expect("a shape"))
        .expect("a paragraph");
    assert_eq!(at, 4);
    doc
}

fn source(io: &InlineObject) -> String {
    match &io.kind {
        InlineKind::TextBox { story, .. } => story.source_xml.clone().unwrap_or_default(),
        _ => String::from_utf8(io.source_xml.clone().unwrap_or_default()).unwrap(),
    }
}

/// Where it floats; only what was read holds how the file spells the wrap.
fn place(io: &InlineObject) -> FloatAnchor {
    let anchor = io.anchor.as_deref().expect("it floats").clone();
    FloatAnchor {
        wrap_xml: None,
        ..anchor
    }
}

#[test]
fn a_new_shape_reads_the_same_when_the_file_is_opened() {
    for theme in [true, false] {
        for shape in ALL {
            let doc = put(&document(theme), shape);
            let again = reopened(&doc);
            let (now, then) = (object(&doc), object(&again));
            assert_eq!(now.drawing, then.drawing, "{shape:?}, theme: {theme}");
            assert_eq!(place(now), place(then), "{shape:?}, theme: {theme}");
            assert_eq!(source(now), source(then), "{shape:?}, theme: {theme}");
            assert_eq!(now.kind, then.kind, "{shape:?}, theme: {theme}");

            let look = look_of(now).expect("one shape");
            let line = matches!(shape, NewShape::Line | NewShape::Arrow);
            assert_eq!((look.can_fill, look.filled), (!line, !line), "{shape:?}");
            assert!(look.outlined, "{shape:?}");
            let accent = match theme {
                true => [0xC0, 0x40, 0, 255],
                /* The accent of the palette of a document without one. */
                false => look.fill.or(look.outline).expect("a colour"),
            };
            assert_eq!(if line { look.outline } else { look.fill }, Some(accent));
            if !line {
                assert_ne!(look.outline, look.fill, "{shape:?}: a darker edge");
            }
        }
    }
}

/// Only the arrow has a head, at its end.
#[test]
fn an_arrow_has_a_head() {
    let heads = |shape| {
        let doc = put(&document(true), shape);
        let shape = object(&doc).drawing.as_ref().unwrap().shapes[0].clone();
        let line = shape.line.expect("an outline");
        (line.head.is_some(), line.tail.is_some())
    };
    assert_eq!(heads(NewShape::Line), (false, false));
    assert_eq!(heads(NewShape::Arrow), (false, true));
    assert_eq!(heads(NewShape::Rectangle), (false, false));
}

/// The text of a box as a save writes it: one paragraph without words.
const TEXT: &str = "<w:txbxContent><w:p><w:r><w:t xml:space=\"preserve\"></w:t></w:r></w:p>\
    </w:txbxContent>";

fn words(doc: &DocumentTree) -> DocumentTree {
    let path = BlockPath::top(0);
    let at = object(doc).at;
    doc.try_edit_picture_at(&path, at, |io| {
        *io = with_text(io, doc.new_paragraph()).expect("room for a text");
        true
    })
    .expect("the object")
}

#[test]
fn a_shape_gets_a_text_and_keeps_everything_else() {
    for shape in ALL {
        let doc = put(&document(true), shape);
        let old = object(&doc);
        if matches!(shape, NewShape::Line | NewShape::Arrow) {
            assert!(!takes_text(old) && with_text(old, doc.new_paragraph()).is_none());
            continue;
        }
        assert!(takes_text(old), "{shape:?}");
        let doc = words(&doc);
        let again = reopened(&doc);
        let (now, then) = (object(&doc), object(&again));
        assert_eq!(now.drawing, then.drawing, "{shape:?}");
        assert_eq!(place(now), place(then), "{shape:?}");
        let text = format!("<wps:txbx>{TEXT}</wps:txbx>");
        assert_eq!(
            source(then).replacen(&text, "", 1),
            source(old),
            "{shape:?}"
        );
        for io in [now, then] {
            let InlineKind::TextBox { story, .. } = &io.kind else {
                panic!("{shape:?}: a text box");
            };
            assert_eq!(story.body.len(), 1);
            assert_eq!(
                (story.inset_left_emu, story.inset_top_emu),
                (91_440, 45_720)
            );
            assert!(!story.auto_fit);
            assert!(!takes_text(io), "{shape:?}: it has one");
            let (was, is) = (look_of(old).unwrap(), look_of(io).unwrap());
            assert_eq!((was.fill, was.outline), (is.fill, is.outline), "{shape:?}");
        }
        let stories = [now, then].map(|io| match &io.kind {
            InlineKind::TextBox { story, .. } => (story.fill, story.outline, story.v_align),
            _ => unreachable!(),
        });
        assert_eq!(stories[0], stories[1], "{shape:?}");
    }
}

/// A shape of a file, for a reader of DrawingML and for one of VML.
#[test]
fn both_spellings_of_a_file_get_the_text() {
    let drawing = "<w:drawing xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
        xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
        xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\">\
        <wp:inline><wp:extent cx=\"1800000\" cy=\"900000\"/><wp:docPr id=\"1\" name=\"Oval 1\"/>\
        <a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\">\
        <wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1800000\" cy=\"900000\"/>\
        </a:xfrm><a:prstGeom prst=\"ellipse\"><a:avLst/></a:prstGeom></wps:spPr><wps:bodyPr/></wps:wsp>\
        </a:graphicData></a:graphic></wp:inline></w:drawing>";
    let pict = "<w:pict xmlns:v=\"urn:schemas-microsoft-com:vml\"><v:oval id=\"Oval 1\" \
        style=\"width:141.75pt;height:70.85pt\" fillcolor=\"#123456\"/></w:pict>";
    let part = format!(
        "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"><w:body><w:p><w:r>\
         <mc:AlternateContent><mc:Choice Requires=\"wps\">{drawing}</mc:Choice><mc:Fallback>{pict}\
         </mc:Fallback></mc:AlternateContent></w:r></w:p><w:sectPr/></w:body></w:document>"
    );
    let doc = words(&opened(&test_fixtures::package_with_document_xml(
        &part,
        &[],
    )));
    let src = source(object(&reopened(&doc)));
    assert!(
        src.contains(&format!("<wps:txbx>{TEXT}</wps:txbx><wps:bodyPr/>")),
        "{src}"
    );
    assert!(
        src.contains(&format!(
            "fillcolor=\"#123456\"><v:textbox>{TEXT}</v:textbox></v:oval>"
        )),
        "{src}"
    );
}
