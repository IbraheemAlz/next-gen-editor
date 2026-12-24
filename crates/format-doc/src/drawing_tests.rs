//! Drawn shapes and groups of them (issue #581), over files built in memory.
//! Every document is saved as a `.docx` and read again too.

use engine::drawing::{
    ArrowHead, ArrowKind, ArrowSize, Drawing, GradientRun, Shape, ShapeFill, ShapeFrame,
    ShapeGeometry, ShapeLineCap, ShapeLineJoin,
};
use engine::watermark::Watermark;
use engine::{DocumentTree, FloatOffset, InlineKind, InlineObject, Paragraph, TextBoxStory};

use crate::describe::assert_survives_a_save;
use crate::test_builder::art::{ShapeSpec, array, picture, short_points};
use crate::test_builder::{DocSpec, Para, build, run, sprm};
use crate::{LegacyContent, read_doc};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nand the rest of the picture";

#[track_caller]
fn import(spec: &DocSpec) -> DocumentTree {
    let import = read_doc(&build(spec)).expect("the built document imports");
    assert_eq!(import.not_imported, Vec::new());
    assert_survives_a_save(&import.document);
    import.document
}

/// A document whose first character anchors `shape`.
fn with_shape(shape: ShapeSpec) -> DocSpec {
    let text = vec![run("\u{8}", sprm::special(true)), run("text", Vec::new())];
    let mut spec = DocSpec::new(vec![Para::new(text, Vec::new())]);
    spec.drawings.store = vec![picture(0xF01E, PNG)];
    spec.drawings.shapes = vec![shape];
    spec
}

fn shape(id: u32, form: u16, rect: [i32; 4], props: &[(u16, i32)]) -> ShapeSpec {
    ShapeSpec {
        id,
        form: Some(form),
        rect,
        props: props.to_vec(),
        ..ShapeSpec::default()
    }
}

fn object(d: &DocumentTree) -> &InlineObject {
    let first: &Paragraph = d.blocks[0].as_paragraph().expect("a paragraph");
    &first.inline_objects[0]
}

fn drawing(o: &InlineObject) -> &Drawing {
    o.drawing.as_deref().expect("a drawing")
}

fn frame(x_emu: i64, y_emu: i64, width_emu: i64, height_emu: i64) -> ShapeFrame {
    ShapeFrame {
        x_emu,
        y_emu,
        width_emu,
        height_emu,
        ..ShapeFrame::default()
    }
}

fn says(story: &TextBoxStory) -> &str {
    let first = story.body[0].as_paragraph().expect("a paragraph");
    &first.text
}

/// The chart of an office: two boxes with text, an arrow between them, and a
/// group in the group with a picture. One unit is 1270 EMU.
#[test]
fn a_group_keeps_its_texts_its_lines_and_its_pictures() {
    let inner = ShapeSpec {
        id: 14,
        rect: [1200, 600, 2000, 1000],
        space: [10, 10, 30, 20],
        members: vec![
            shape(15, 75, [10, 10, 20, 20], &[(0x0104, 1)]),
            shape(16, 3, [20, 10, 30, 20], &[(0x01BF, 0x0010_0000)]),
        ],
        ..ShapeSpec::default()
    };
    let arrow = [
        (0x01C0, 0x0000_00C0),
        (0x01CB, 19_050),
        (0x01CE, 6),
        (0x01D1, 1),
        (0x01D5, 2),
    ];
    let mut spec = with_shape(ShapeSpec {
        id: 10,
        rect: [1440, 720, 1440 + 4000, 720 + 2000],
        space: [0, 0, 2000, 1000],
        members: vec![
            shape(11, 202, [0, 0, 1000, 500], &[(0x0181, 0x00FF_EEDD)]),
            shape(12, 32, [500, 500, 500, 700], &arrow),
            shape(13, 202, [0, 700, 1000, 1000], &[(0x0081, 0)]),
            inner,
        ],
        ..ShapeSpec::default()
    });
    spec.text_boxes = vec![
        vec![Para::plain("Director")],
        vec![Para::plain("Secretary")],
    ];
    spec.box_shapes = vec![11, 13];
    let d = import(&spec);
    let o = object(&d);
    assert!(matches!(&o.kind, InlineKind::Image { rel_id, .. } if rel_id.is_empty()));
    assert!(o.anchor.is_some());
    let drawing = drawing(o);
    assert_eq!(
        (drawing.width_emu, drawing.height_emu),
        (2_540_000, 1_270_000)
    );
    let frames: Vec<ShapeFrame> = drawing.shapes.iter().map(|s| s.frame).collect();
    assert_eq!(
        frames,
        [
            frame(0, 0, 1_270_000, 635_000),
            frame(635_000, 635_000, 0, 254_000),
            frame(0, 889_000, 1_270_000, 381_000),
            frame(1_524_000, 762_000, 508_000, 508_000),
            frame(2_032_000, 762_000, 508_000, 508_000),
        ]
    );
    let texts: Vec<&str> = drawing.stories().map(says).collect();
    assert_eq!(texts, ["Director", "Secretary"]);
    let [first, line, second, photo, circle] = drawing.shapes.as_slice() else {
        panic!("five shapes");
    };
    assert_eq!(first.fill, ShapeFill::Solid([0xDD, 0xEE, 0xFF, 255]));
    assert_eq!(
        second.text.as_ref().map(|t| t.story.inset_left_emu),
        Some(0)
    );
    assert_eq!(line.geometry, ShapeGeometry::preset("straightConnector1"));
    assert_eq!(line.fill, ShapeFill::None);
    let stroke = line.line.as_ref().expect("a line");
    assert_eq!(stroke.width_emu, 19_050);
    assert_eq!(stroke.paint, ShapeFill::Solid([0xC0, 0, 0, 255]));
    assert!(!stroke.dash.is_empty());
    let end = ArrowHead {
        kind: ArrowKind::Triangle,
        width: ArrowSize::Medium,
        length: ArrowSize::Large,
    };
    assert_eq!((stroke.head, stroke.tail), (None, Some(end)));
    assert!(matches!(&photo.fill, ShapeFill::Picture { key, .. } if d.media.contains_key(key)));
    assert_eq!(photo.line, None);
    assert_eq!(circle.geometry, ShapeGeometry::preset("ellipse"));
    assert_eq!(circle.fill, ShapeFill::None);
}

/// Turned and mirrored as a whole: the shapes come along.
#[test]
fn a_group_is_turned_as_a_whole() {
    let spec = with_shape(ShapeSpec {
        id: 10,
        flags: 0x40,
        rect: [0, 0, 2000, 2000],
        space: [0, 0, 100, 100],
        props: vec![(0x0004, 180 << 16)],
        members: vec![
            shape(11, 1, [0, 0, 50, 50], &[]),
            shape(12, 1, [50, 0, 100, 20], &[(0x0004, 90 << 16)]),
        ],
        ..ShapeSpec::default()
    });
    let d = import(&spec);
    let drawing = drawing(object(&d));
    let turn = drawing.turn().expect("a group");
    assert_eq!(
        (turn.rotation, turn.flip_h, turn.flip_v),
        (10_800_000, true, false)
    );
    /* Mirrored to the right, turned to the left and down. */
    let first = drawing.shapes[0].frame;
    assert_eq!((first.x_emu, first.y_emu), (0, 635_000));
    /* A quarter turn: the place in the file is that of the lying shape. */
    let second = drawing.shapes[1].frame;
    assert_eq!((second.width_emu, second.height_emu), (254_000, 635_000));
}

/// A group with one text stays a text box: it can be typed into.
#[test]
fn a_group_with_one_text_is_a_text_box() {
    let mut spec = with_shape(ShapeSpec {
        id: 10,
        rect: [0, 0, 2000, 1000],
        space: [0, 0, 200, 100],
        members: vec![
            shape(11, 2, [0, 0, 200, 100], &[(0x0147, 5_400)]),
            shape(12, 202, [20, 20, 180, 80], &[(0x01FF, 0x0008_0000)]),
        ],
        ..ShapeSpec::default()
    });
    spec.text_boxes = vec![vec![Para::plain("A title in a frame")]];
    spec.box_shapes = vec![12];
    let d = import(&spec);
    let o = object(&d);
    let InlineKind::TextBox { story, .. } = &o.kind else {
        panic!("a text box, not {:?}", o.kind);
    };
    assert_eq!(says(story), "A title in a frame");
    let own: Vec<bool> = drawing(o).shapes.iter().map(|s| s.own_story).collect();
    assert_eq!(own, [false, true]);
    let round = ShapeGeometry::Preset {
        name: "roundRect".into(),
        adjust: vec![("adj".into(), 25_000)],
    };
    assert_eq!(drawing(o).shapes[0].geometry, round);
}

fn only(d: &DocumentTree) -> &Shape {
    let [shape] = drawing(object(d)).shapes.as_slice() else {
        panic!("one shape");
    };
    shape
}

/// What a shape says in numbers a `.docx` says in words.
#[test]
fn a_shape_without_text_keeps_its_look() {
    let look = [
        (0x0147, 10_800),
        (0x0148, 2_700),
        (0x0180, 4),
        (0x0181, 0x0000_00FF),
        (0x0183, 0x0000_FF00),
        (0x018C, 100),
        (0x01C0, 0x00AA_0000),
        (0x01C1, 0x8000),
        (0x01CB, 25_400),
        (0x01D0, 4),
        (0x01D6, 1),
        (0x01D7, 1),
    ];
    let d = import(&with_shape(shape(5, 13, [0, 0, 4000, 2000], &look)));
    let shape = only(&d);
    let arrow = ShapeGeometry::Preset {
        name: "rightArrow".into(),
        adjust: vec![("adj1".into(), 75_000), ("adj2".into(), 100_000)],
    };
    assert_eq!(shape.geometry, arrow);
    let ShapeFill::Gradient(gradient) = &shape.fill else {
        panic!("a gradient, not {:?}", shape.fill);
    };
    assert!(matches!(gradient.run, GradientRun::Linear { .. }));
    let line = shape.line.as_ref().expect("a line");
    assert_eq!(line.width_emu, 25_400);
    assert_eq!(line.paint, ShapeFill::Solid([0, 0, 0xAA, 127]));
    assert_eq!(
        (line.cap, line.join),
        (ShapeLineCap::Square, ShapeLineJoin::Miter)
    );
    assert_eq!(line.head.map(|h| h.kind), Some(ArrowKind::Oval));
}

/// A text box that is no rectangle, and one with a dashed line.
#[test]
fn a_text_box_keeps_the_shape_around_it() {
    for (form, props) in [(3, vec![]), (202, vec![(0x01CE, 2)]), (61, vec![])] {
        let mut spec = with_shape(shape(5, form, [0, 0, 4000, 2000], &props));
        spec.text_boxes = vec![vec![Para::plain("inside")]];
        spec.box_shapes = vec![5];
        let d = import(&spec);
        let o = object(&d);
        assert!(matches!(&o.kind, InlineKind::TextBox { story, .. } if says(story) == "inside"));
        assert!(only(&d).own_story, "form {form}");
    }
}

/// Points that formulas compute, and curves.
#[test]
fn a_shape_that_brings_its_outline_along() {
    let words = |words: &[u16]| -> Vec<u8> { words.iter().flat_map(|w| w.to_le_bytes()).collect() };
    let numbers = |v: &[i32]| -> Vec<u8> { v.iter().flat_map(|v| v.to_le_bytes()).collect() };
    let named = 0x8000_0000_u32 as i32;
    let corner = ShapeSpec {
        data: vec![
            (0x0145, array(8, &numbers(&[0, 0, 100, 0, named, 50]))),
            (0x0146, array(2, &words(&[0x4000, 0x0002, 0x6000, 0x8000]))),
            /* The first adjust value and ten more. */
            (0x0156, array(8, &words(&[0x2000, 0x0147, 10, 0]))),
        ],
        ..shape(
            5,
            0,
            [0, 0, 2000, 1000],
            &[(0x0142, 100), (0x0143, 50), (0x0147, 25)],
        )
    };
    let d = import(&with_shape(corner));
    let path = "p w=100 h=50\nM 0 0\nL 100 0\nL 35 50\nZ\n";
    assert_eq!(only(&d).geometry, ShapeGeometry::Custom(path.into()));
    let curve = ShapeSpec {
        data: vec![
            (
                0x0145,
                short_points(&[(0, 0), (0, 10), (20, 10), (20, 0), (0, 0)]),
            ),
            (
                0x0146,
                array(2, &words(&[0xAA00, 0x4000, 0x2001, 0x0001, 0x8000])),
            ),
        ],
        ..shape(5, 0, [0, 0, 2000, 1000], &[(0x0142, 20), (0x0143, 10)])
    };
    let d = import(&with_shape(curve));
    let path = "p w=20 h=10 fill=none\nM 0 0\nC 0 10 20 10 20 0\nL 0 0\n";
    assert_eq!(only(&d).geometry, ShapeGeometry::Custom(path.into()));
}

/// Old WordArt: the letters are the shape, where it stands.
#[test]
fn word_art_is_its_letters() {
    let art = ShapeSpec {
        texts: vec![(0x00C0, "مرحبا\rبكم".into()), (0x00C5, "Arial".into())],
        ..shape(
            5,
            136,
            [720, 360, 4720, 1360],
            &[(0x0181, 0x0000_00FF), (0x00FF, 0x0020_0020)],
        )
    };
    let d = import(&with_shape(art));
    let o = object(&d);
    let InlineKind::Watermark(art) = &o.kind else {
        panic!("WordArt, not {:?}", o.kind);
    };
    let whole = Watermark {
        text: "مرحبا بكم".into(),
        font: "Arial".into(),
        bold: true,
        italic: false,
        color: [255, 0, 0, 255],
        width_emu: 2_540_000,
        height_emu: 635_000,
        rotation: 0,
        word_art: true,
    };
    assert_eq!(**art, whole);
    let anchor = o.anchor.as_deref().expect("beside the text");
    assert_eq!(anchor.position_h.offset, FloatOffset::Emu(457_200));
    assert_eq!(anchor.position_v.offset, FloatOffset::Emu(228_600));
    assert!(!anchor.behind_doc);
}

/// Its anchor is a character of the line, not a place beside the text.
#[test]
fn a_shape_in_the_line_stays_there() {
    let d = import(&with_shape(shape(
        5,
        3,
        [0, 0, 2000, 1000],
        &[(0x053F, 0x0001_0001)],
    )));
    assert!(object(&d).anchor.is_none());
    assert_eq!(only(&d).geometry, ShapeGeometry::preset("ellipse"));
}

/// Words do not go with an outline nobody can read: the shape is a box then.
#[test]
fn a_text_without_an_outline_stands_in_a_box() {
    /* No kind of shape, and points in a space without any room. */
    let nowhere = |id, rect| ShapeSpec {
        data: vec![(0x0145, short_points(&[(0, 0), (9, 9)]))],
        ..shape(
            id,
            4095,
            rect,
            &[(0x0142, 0), (0x0143, 0), (0x0181, 0x0000_00FF)],
        )
    };
    let left_out = |spec: &DocSpec| {
        let import = read_doc(&build(spec)).expect("the built document imports");
        let [lost] = import.not_imported[..] else {
            panic!("one kind of loss, not {:?}", import.not_imported);
        };
        assert_eq!(lost.content, LegacyContent::Pictures);
        (assert_survives_a_save(&import.document), lost.count)
    };
    let mut spec = with_shape(ShapeSpec {
        id: 10,
        rect: [0, 0, 2000, 1000],
        space: [0, 0, 2000, 1000],
        members: vec![
            nowhere(11, [0, 0, 1000, 500]),
            nowhere(12, [0, 500, 1000, 1000]),
            shape(13, 202, [1000, 0, 2000, 500], &[]),
        ],
        ..ShapeSpec::default()
    });
    spec.text_boxes = vec![
        vec![Para::plain("Director")],
        vec![Para::plain("Secretary")],
    ];
    spec.box_shapes = vec![11, 13];
    let (d, lost) = left_out(&spec);
    assert_eq!(lost, 2, "the outline of the first, all of the second");
    let drawing = drawing(object(&d));
    let texts: Vec<&str> = drawing.stories().map(says).collect();
    assert_eq!(texts, ["Director", "Secretary"]);
    assert_eq!(drawing.shapes[0].geometry, ShapeGeometry::default());
    assert_eq!(drawing.shapes[0].fill, ShapeFill::Solid([255, 0, 0, 255]));

    let mut spec = with_shape(nowhere(11, [0, 0, 1000, 500]));
    spec.text_boxes = vec![vec![Para::plain("Director")]];
    spec.box_shapes = vec![11];
    let (d, lost) = left_out(&spec);
    let InlineKind::TextBox { story, .. } = &object(&d).kind else {
        panic!("a text box");
    };
    assert_eq!((says(story), lost), ("Director", 1));
    assert_eq!(story.fill, Some([255, 0, 0, 255]));
}

/// Nobody was to see the one; nothing says how the other looks.
#[test]
fn what_cannot_be_drawn_is_counted() {
    for (form, props) in [(3, vec![(0x03BF, 0x0002_0002)]), (0, vec![])] {
        let spec = with_shape(shape(5, form, [0, 0, 100, 100], &props));
        let import = read_doc(&build(&spec)).expect("the built document imports");
        assert_eq!(import.not_imported.len(), 1);
        assert_eq!(import.not_imported[0].content, LegacyContent::Pictures);
        assert_eq!(import.not_imported[0].count, 1);
    }
}

/// Counts, places and numbers past every bound.
#[test]
fn no_number_of_a_shape_is_trusted() {
    let all = |b: u8| vec![b; 600];
    let hostile = |id: u32, form: u16, b: u8| ShapeSpec {
        texts: vec![(0x00C0, "\u{0}\u{1}\u{FFFF}x".into())],
        data: vec![
            (0x0145, all(b)),
            (0x0146, all(b.wrapping_mul(3))),
            (0x0156, all(b.wrapping_mul(7))),
        ],
        members: Vec::new(),
        ..shape(
            id,
            form,
            [i32::MIN, i32::MAX, i32::MAX, i32::MIN],
            &[
                (0x0004, i32::MIN),
                (0x0088, -1),
                (0x0140, i32::MIN),
                (0x0142, i32::MAX),
                (0x0147, i32::MIN),
                (0x0148, i32::MAX),
                (0x0180, 4),
                (0x0181, -1),
                (0x018B, i32::MIN),
                (0x018C, i32::MIN),
                (0x01C0, 0x10FF_02F1),
                (0x01CB, i32::MIN),
                (0x01D0, 5),
            ],
        )
    };
    for form in 0..=210 {
        let mut members: Vec<_> = (1..=4)
            .map(|b| hostile(20 + u32::from(b), form, b * 61))
            .collect();
        members.push(ShapeSpec {
            space: [i32::MAX, 0, i32::MIN, 1],
            members: vec![hostile(30, form, 2)],
            ..hostile(29, form, 4)
        });
        let group = ShapeSpec {
            space: [7, 7, 7, 8],
            members,
            ..hostile(10, form, 9)
        };
        for spec in [with_shape(group), with_shape(hostile(5, form, 8))] {
            let import = read_doc(&build(&spec)).expect("the built document imports");
            assert!(engine::check_text_offsets(&import.document).is_ok());
        }
    }
}
