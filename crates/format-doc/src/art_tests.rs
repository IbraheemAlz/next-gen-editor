//! Pictures and text boxes (issues #581, #578), over files built in memory.
//! Every document is saved as a `.docx` and read again too.

use engine::drawing::{LineStripes, ShapeFill};
use engine::{
    DocumentTree, FloatAlign, FloatAnchor, FloatOffset, HRelativeFrom, ImageCrop, InlineKind,
    InlineObject, Paragraph, TextBoxStory, TextBoxVAlign, VRelativeFrom, WrapKind, WrapText,
};

use crate::describe::assert_survives_a_save;
use crate::test_builder::art::{ShapeSpec, inline_picture, picture};
use crate::test_builder::{DocSpec, Para, build, run, sprm};
use crate::{LegacyContent, NotImported, read_doc};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nand the rest of the picture";
const JPEG: &[u8] = b"\xFF\xD8\xFFand the rest of a photograph";

#[track_caller]
fn import(spec: &DocSpec) -> DocumentTree {
    let import = read_doc(&build(spec)).expect("the built document imports");
    assert_eq!(import.not_imported, Vec::new());
    assert_survives_a_save(&import.document);
    import.document
}

fn left_out(spec: &DocSpec) -> Vec<(LegacyContent, u32)> {
    let import = read_doc(&build(spec)).expect("the built document imports");
    let count = |n: &NotImported| (n.content, n.count);
    import.not_imported.iter().map(count).collect()
}

fn first(d: &DocumentTree) -> &Paragraph {
    d.blocks[0].as_paragraph().expect("a paragraph")
}

fn text_box(o: &InlineObject) -> &TextBoxStory {
    match &o.kind {
        InlineKind::TextBox { story, .. } => story,
        other => panic!("a text box, not {other:?}"),
    }
}

/// A document whose first paragraph shows the picture at the start of `data`.
fn with_picture(data: Vec<u8>) -> DocSpec {
    let text = vec![
        run("a", Vec::new()),
        run("\u{1}", sprm::picture(0)),
        run("b", Vec::new()),
    ];
    let mut spec = DocSpec::new(vec![Para::new(text, Vec::new())]);
    spec.data = data;
    spec
}

/// A document whose first character anchors `shape`.
fn with_shape(shape: ShapeSpec) -> DocSpec {
    let text = vec![run("\u{8}", sprm::special(true)), run("text", Vec::new())];
    let mut spec = DocSpec::new(vec![Para::new(text, Vec::new())]);
    spec.drawings.store = vec![picture(0xF01D, JPEG), picture(0xF01E, PNG)];
    spec.drawings.shapes = vec![shape];
    spec
}

/// Half the width shown, a quarter cut off its left side, a quarter turn.
#[test]
fn a_picture_in_the_line_keeps_its_size_and_its_cut() {
    let shape = ShapeSpec {
        flags: 0x40,
        props: vec![(0x0102, 65_536 / 4), (0x0004, 90 << 16)],
        ..ShapeSpec::default()
    };
    let data = inline_picture((2000, 1000), (500, 1000), &shape, &picture(0xF01E, PNG));
    let d = import(&with_picture(data));
    let p = first(&d);
    assert_eq!(p.text, "a\u{FFFC}b");
    let InlineKind::Image {
        rel_id,
        width_emu,
        height_emu,
        framing,
        ..
    } = &p.inline_objects[0].kind
    else {
        panic!("a picture");
    };
    assert_eq!((*width_emu, *height_emu), (1000 * 635, 1000 * 635));
    let left = ImageCrop {
        left: 25_000,
        ..ImageCrop::default()
    };
    assert_eq!(framing.crop, left);
    assert_eq!((framing.rotation, framing.flip_h), (5_400_000, true));
    let blob = &d.media[rel_id];
    assert_eq!((&blob.content_type[..], &blob.data[..]), ("image/png", PNG));
}

/// A `Brc80` (2.9.17): eighths of a point, the kind of line, one of 16 colors.
fn with_borders(mut data: Vec<u8>, sides: [[u8; 4]; 4]) -> Vec<u8> {
    data[46..62].copy_from_slice(sides.as_flattened());
    data
}

fn border(o: &InlineObject) -> Option<(i64, ShapeFill, LineStripes)> {
    let line = o.look.as_ref()?.line.as_ref()?;
    Some((line.width_emu, line.paint.clone(), line.stripes))
}

/// Issue #1376 — a picture in the line has the borders of its four sides (Word
/// 97 to 2003), whose exact color its shape says, or the line of its shape.
#[test]
fn a_picture_in_the_line_keeps_its_border() {
    const RED: i32 = 0x0000_00C0;
    let plain = ShapeSpec::default();
    let colored = ShapeSpec {
        props: vec![(0x039B, RED)],
        ..ShapeSpec::default()
    };
    let lined = ShapeSpec {
        props: vec![(0x01C0, RED), (0x01CB, 38_100), (0x01FF, 0x0008_0008)],
        ..ShapeSpec::default()
    };
    let (single, double, none) = ([12, 1, 6, 0], [6, 3, 0, 0], [0; 4]);
    let red = || ShapeFill::Solid([0xC0, 0, 0, 255]);
    let pure = ShapeFill::Solid([255, 0, 0, 255]);
    let black = ShapeFill::Solid([0, 0, 0, 255]);
    for (shape, sides, wanted) in [
        (&plain, [single; 4], Some((19_050, pure, LineStripes::One))),
        (
            &plain,
            [double; 4],
            Some((28_575, black, LineStripes::Double)),
        ),
        (
            &colored,
            [single; 4],
            Some((19_050, red(), LineStripes::One)),
        ),
        (&lined, [none; 4], Some((38_100, red(), LineStripes::One))),
        (&plain, [none; 4], None),
        (&plain, [[0xFF; 4]; 4], None),
    ] {
        let png = picture(0xF01E, PNG);
        let data = inline_picture((2000, 1000), (1000, 1000), shape, &png);
        let d = import(&with_picture(with_borders(data, sides)));
        assert_eq!(border(&first(&d).inline_objects[0]), wanted, "{sides:?}");
    }
}

/// The model has one line for all four sides: a picture with a border on some
/// of them has none, and the reader is told.
#[test]
fn a_border_on_some_sides_only_is_reported() {
    let shape = ShapeSpec::default();
    let data = inline_picture((100, 100), (1000, 1000), &shape, &picture(0xF01E, PNG));
    let under = [[0; 4], [0; 4], [12, 1, 6, 0], [0; 4]];
    let spec = with_picture(with_borders(data, under));
    assert_eq!(left_out(&spec), [(LegacyContent::PictureBorders, 1)]);
    let d = read_doc(&build(&spec)).expect("opens").document;
    assert_eq!(border(&first(&d).inline_objects[0]), None);
}

/// Issue #1376 — a picture beside the text has the line of its shape, which a
/// picture has only when it says so.
#[test]
fn a_picture_beside_the_text_keeps_its_border() {
    let shape = |props: &[(u16, i32)]| ShapeSpec {
        id: 1025,
        props: [&[(0x4104, 1)], props].concat(),
        rect: [0, 0, 1000, 500],
        place: 2 << 1 | 2 << 3 | 2 << 5,
        ..ShapeSpec::default()
    };
    let lined = [
        (0x01C0, 0x00FF_0000),
        (0x01CB, 12_700),
        (0x01FF, 0x0008_0008),
    ];
    let d = import(&with_shape(shape(&lined)));
    let blue = ShapeFill::Solid([0, 0, 255, 255]);
    let wanted = Some((12_700, blue, LineStripes::One));
    assert_eq!(border(&first(&d).inline_objects[0]), wanted);
    let d = import(&with_shape(shape(&[(0x01CB, 12_700)])));
    assert_eq!(border(&first(&d).inline_objects[0]), None);
}

/// The stand-in for a shape that is there itself says nothing; what cannot be
/// read is reported; no size a file claims makes the import fail.
#[test]
fn a_picture_that_cannot_be_read_is_reported() {
    let twin = ShapeSpec {
        props: vec![(0x053F, 0x0001_0001)],
        ..ShapeSpec::default()
    };
    let shape = ShapeSpec::default();
    let png = picture(0xF01E, PNG);
    let data = inline_picture((100, 100), (1000, 1000), &twin, &png);
    let d = import(&with_picture(data));
    assert_eq!(first(&d).text, "ab");

    let whole = inline_picture((100, 100), (1000, 1000), &shape, &png);
    for end in 0..whole.len() {
        let spec = with_picture(whole[..end].to_vec());
        assert_eq!(left_out(&spec), [(LegacyContent::Pictures, 1)], "at {end}");
    }
    for at in 0..whole.len() {
        for value in [0, 0x7F, 0xFF] {
            let mut data = whole.clone();
            data[at] = value;
            read_doc(&build(&with_picture(data))).expect("opens");
        }
    }
}

#[test]
fn a_picture_beside_the_text_keeps_its_place() {
    let shape = ShapeSpec {
        id: 1025,
        props: vec![(0x4104, 2)],
        texts: vec![(0x0380, "A \"map\"".into()), (0x0381, "R & D".into())],
        rect: [100, 200, 1100, 700],
        /* From the page and the margin; text on the right only. */
        place: 1 << 1 | 2 << 5 | 2 << 9,
        ..ShapeSpec::default()
    };
    let d = import(&with_shape(shape));
    let p = first(&d);
    assert_eq!(p.text, "\u{FFFC}text");
    let o = &p.inline_objects[0];
    let InlineKind::Image {
        rel_id,
        width_emu,
        height_emu,
        ..
    } = &o.kind
    else {
        panic!("a picture");
    };
    assert_eq!(d.media[rel_id].data, PNG, "the second of the store");
    assert_eq!((*width_emu, *height_emu), (1000 * 635, 500 * 635));
    let a: &FloatAnchor = o.anchor.as_deref().expect("beside the text");
    assert_eq!(a.position_h.relative_from, HRelativeFrom::Page);
    assert_eq!(a.position_h.offset, FloatOffset::Emu(100 * 635));
    assert_eq!(a.position_v.relative_from, VRelativeFrom::Margin);
    assert_eq!(a.position_v.offset, FloatOffset::Emu(200 * 635));
    assert_eq!((a.wrap, a.wrap_text), (WrapKind::Square, WrapText::Right));
    assert_eq!((a.dist_left_emu, a.dist_top_emu), (114_300, 0));
    let name = a.doc_pr_xml.as_deref().expect("a name");
    assert!(name.contains("name=\"A &quot;map&quot;\" descr=\"R &amp; D\""));
}

/// What the shape says about its place wins over its anchor, and the box of a
/// shape turned a quarter is that of the shape lying down.
#[test]
fn a_turned_picture_behind_the_text_is_aligned() {
    let shape = ShapeSpec {
        id: 7,
        props: vec![
            (0x0004, 270 << 16),
            (0x4104, 1),
            (0x038F, 2),
            (0x0390, 0),
            (0x0391, 3),
            (0x0392, 1),
        ],
        rect: [0, 0, 1000, 400],
        place: 2 << 1 | 2 << 3 | 3 << 5 | 1 << 14,
        ..ShapeSpec::default()
    };
    let d = import(&with_shape(shape));
    let o = &first(&d).inline_objects[0];
    let InlineKind::Image {
        width_emu,
        height_emu,
        ..
    } = o.kind
    else {
        panic!("a picture");
    };
    assert_eq!((width_emu, height_emu), (400 * 635, 1000 * 635));
    let a = o.anchor.as_deref().expect("beside the text");
    assert!(a.behind_doc && a.wrap == WrapKind::None);
    assert_eq!(a.position_h.relative_from, HRelativeFrom::Margin);
    assert_eq!(a.position_h.offset, FloatOffset::Align(FloatAlign::Center));
    assert_eq!(a.position_v.relative_from, VRelativeFrom::Page);
    assert_eq!(a.position_v.offset, FloatOffset::Align(FloatAlign::Bottom));
}

/// One text box beside the text and one in the header, each with its text.
#[test]
fn text_boxes_have_their_text_in_the_body_and_in_a_header() {
    let shape = |id: u32| ShapeSpec {
        id,
        form: Some(202),
        props: vec![
            (0x0081, 0),
            (0x0087, 1),
            (0x0181, 0x0000_80FF),
            (0x01BF, 0x0010_0010),
            (0x01CB, 12_700),
        ],
        rect: [0, 0, 3000, 1500],
        place: 2 << 1 | 2 << 3 | 2 << 5,
        ..ShapeSpec::default()
    };
    let mut spec = with_shape(shape(3));
    spec.drawings.shapes[0].cp = 0;
    let bold = Para::new(vec![run("bold", sprm::bold(true))], Vec::new());
    spec.text_boxes = vec![vec![Para::plain("in the box"), bold]];
    spec.box_shapes = vec![3];
    let anchor = run("\u{8}", sprm::special(true));
    let header = Para::new(vec![anchor, run("top", Vec::new())], Vec::new());
    spec.headers = vec![Vec::new(); 7];
    spec.headers.push(vec![header]);
    spec.header_text_boxes = vec![vec![Para::plain("of the header")]];
    spec.header_box_shapes = vec![3];
    spec.drawings.header_shapes = vec![shape(3)];
    let d = import(&spec);
    let story = text_box(&first(&d).inline_objects[0]);
    let texts = |s: &TextBoxStory| -> Vec<String> {
        let ps = s.body.iter().filter_map(engine::Block::as_paragraph);
        ps.map(|p| p.text.clone()).collect()
    };
    assert_eq!(texts(story), ["in the box", "bold"]);
    assert_eq!(story.fill, Some([255, 128, 0, 255]));
    assert_eq!(story.outline.map(|o| o.width_emu), Some(12_700));
    assert_eq!((story.inset_left_emu, story.inset_top_emu), (0, 45_720));
    assert_eq!(story.v_align, TextBoxVAlign::Center);
    let header = d.headers.values().next().expect("a header");
    let p = header[0].as_paragraph().expect("a paragraph");
    assert_eq!(p.text, "\u{FFFC}top");
    assert_eq!(texts(text_box(&p.inline_objects[0])), ["of the header"]);
}

/// A shape that is neither, one nobody drew, and the text of a box that
/// nothing anchors.
#[test]
fn what_is_not_shown_is_counted() {
    let mut spec = with_shape(ShapeSpec {
        id: 9,
        rect: [0, 0, 100, 100],
        ..ShapeSpec::default()
    });
    spec.text_boxes = vec![vec![Para::plain("nobody shows this")]];
    spec.box_shapes = vec![77];
    let lost = [(LegacyContent::Pictures, 1), (LegacyContent::TextBoxes, 1)];
    assert_eq!(left_out(&spec), lost);
    spec.drawings.shapes.clear();
    assert_eq!(left_out(&spec), lost);
}
