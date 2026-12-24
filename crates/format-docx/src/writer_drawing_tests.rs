//! A drawing without source bytes, saved and read again, is the drawing it was.

use crate::reader::read_docx;
use crate::writer::save_docx;
use engine::drawing::{
    ArrowHead, ArrowKind, ArrowSize, Drawing, GradientRun, LineStripes, Shape, ShapeFill,
    ShapeFrame, ShapeGeometry, ShapeGradient, ShapeLine, ShapeLineCap, ShapeLineJoin, ShapeShadow,
    ShapeText,
};
use engine::{
    Block, DocumentTree, FloatAnchor, FloatOffset, Hyperlink, ImageBlob, ImageCrop, InlineKind,
    InlineObject, NoteKind, NoteStory, Paragraph, TextBoxStory, TextBoxVAlign, WrapKind,
};
use std::sync::Arc;

const W: i64 = 1_828_800;
const H: i64 = 914_400;

fn paragraph(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.to_string(),
        ..Paragraph::default()
    })
}

fn holding(objects: Vec<InlineObject>) -> Block {
    let mut p = Paragraph::default();
    for mut o in objects {
        o.at = p.text.len() as u32;
        p.text.push('\u{FFFC}');
        p.inline_objects.push(o);
    }
    Block::Paragraph(p)
}

fn drawn(shapes: Vec<Shape>) -> InlineObject {
    let drawing = Drawing {
        width_emu: W,
        height_emu: H,
        shapes,
        ..Drawing::default()
    };
    InlineObject {
        at: 0,
        kind: InlineKind::Image {
            rel_id: String::new(),
            width_emu: W,
            height_emu: H,
            media_key: None,
            framing: Default::default(),
        },
        anchor: None,
        source_xml: None,
        drawing: Some(Arc::new(drawing)),
        look: None,
    }
}

fn whole() -> ShapeFrame {
    ShapeFrame {
        width_emu: W,
        height_emu: H,
        ..ShapeFrame::default()
    }
}

fn story(text: &str) -> TextBoxStory {
    TextBoxStory {
        body: vec![paragraph(text)],
        inset_left_emu: 12_700,
        inset_top_emu: 25_400,
        inset_right_emu: 38_100,
        inset_bottom_emu: 50_800,
        v_align: TextBoxVAlign::Center,
        ..TextBoxStory::default()
    }
}

fn saved(doc: &DocumentTree) -> DocumentTree {
    let bytes = save_docx(doc).expect("saves");
    read_docx(&bytes).expect("reads").document
}

/// The objects of a body paragraph.
fn objects(doc: &DocumentTree, block: usize) -> &[InlineObject] {
    let p = doc.blocks[block].as_paragraph().expect("a paragraph");
    &p.inline_objects
}

/// The drawing with the texts of its shapes as plain text: a story read from
/// a file knows its source bytes.
fn plain(d: &Drawing) -> (Drawing, Vec<String>) {
    let mut d = d.clone();
    let mut texts = Vec::new();
    for t in d.shapes.iter_mut().filter_map(|s| s.text.as_mut()) {
        let words = t.story.body.iter().filter_map(|b| b.as_paragraph());
        texts.push(words.map(|p| p.text.as_str()).collect::<Vec<_>>().join("|"));
        t.story = TextBoxStory {
            body: Vec::new(),
            ..story("")
        };
    }
    (d, texts)
}

#[track_caller]
fn survives(shapes: Vec<Shape>) {
    let object = drawn(shapes);
    let doc = DocumentTree::from_blocks([holding(vec![object.clone()])]);
    let back = saved(&doc);
    let [read] = objects(&back, 0) else {
        panic!("one object, got {:?}", objects(&back, 0));
    };
    let (want, got) = (object.drawing.as_ref(), read.drawing.as_ref());
    assert_eq!(
        plain(got.expect("a drawing")),
        plain(want.expect("a drawing"))
    );
}

#[test]
fn a_preset_with_its_adjust_values_is_written_and_read_the_same() {
    survives(vec![Shape {
        frame: ShapeFrame {
            rotation: 30 * 60_000,
            flip_h: true,
            ..whole()
        },
        geometry: ShapeGeometry::Preset {
            name: "roundRect".into(),
            adjust: vec![("adj".into(), 12_345)],
        },
        fill: ShapeFill::Solid([0x12, 0x34, 0x56, 0xFF]),
        line: Some(ShapeLine {
            width_emu: 19_050,
            paint: ShapeFill::Solid([0xAB, 0xCD, 0xEF, 0x80]),
            ..ShapeLine::default()
        }),
        ..Shape::default()
    }]);
}

#[test]
fn an_outline_of_its_own_keeps_every_command() {
    let outline = "g half */ w 1 2\nr l t half b\n\
                   p w=100 h=200 fill=none stroke=0\nM 0 0\nL 100 0\nQ 10 20 30 40\n\
                   C 1 2 3 4 5 6\nA 7 8 0 5400000\nZ\np w=10 h=10\nM 0 0\nL 10 10";
    let shape = |geometry| {
        vec![Shape {
            frame: whole(),
            geometry,
            fill: ShapeFill::Solid([1, 2, 3, 255]),
            ..Shape::default()
        }]
    };
    let written = drawn(shape(ShapeGeometry::Custom(outline.into())));
    let once = saved(&DocumentTree::from_blocks([holding(vec![written])]));
    let first = objects(&once, 0)[0].drawing.clone().expect("a drawing");
    let ShapeGeometry::Custom(read) = &first.shapes[0].geometry else {
        panic!("an outline, got {:?}", first.shapes[0].geometry);
    };
    /* The order of a line's attributes is the reader's own. */
    let words = |s: &str| -> Vec<Vec<String>> {
        let line = |l: &str| {
            let mut words: Vec<String> = l.split_whitespace().map(str::to_string).collect();
            if words.first().is_some_and(|w| w == "p") {
                words.sort();
            }
            words
        };
        s.lines().map(line).collect()
    };
    assert_eq!(words(read), words(outline));
    survives(shape(ShapeGeometry::Custom(read.clone())));
}

#[test]
fn gradients_and_every_dash_survive() {
    let stops = vec![
        (0, [255, 0, 0, 255]),
        (33_000, [0, 255, 0, 255]),
        (100_000, [0, 0, 255, 255]),
    ];
    for run in [
        GradientRun::Linear {
            angle: 5_400_000,
            scaled: false,
        },
        GradientRun::Radial {
            x: 50_000,
            y: 50_000,
        },
        GradientRun::Radial { x: 100_000, y: 0 },
    ] {
        survives(vec![Shape {
            frame: whole(),
            fill: ShapeFill::Gradient(Box::new(ShapeGradient {
                stops: stops.clone(),
                run,
            })),
            ..Shape::default()
        }]);
    }
    for cap in [
        ShapeLineCap::Flat,
        ShapeLineCap::Round,
        ShapeLineCap::Square,
    ] {
        for (dash, join) in [
            (vec![4_000, 3_000], ShapeLineJoin::Round),
            (vec![1_000, 3_000], ShapeLineJoin::Bevel),
            (vec![2_500, 2_000, 1_500, 4_000], ShapeLineJoin::Miter),
            (Vec::new(), ShapeLineJoin::Miter),
        ] {
            survives(vec![Shape {
                frame: whole(),
                line: Some(ShapeLine {
                    width_emu: 12_700,
                    paint: ShapeFill::Solid([0, 0, 0, 255]),
                    dash,
                    cap,
                    join,
                    ..ShapeLine::default()
                }),
                ..Shape::default()
            }]);
        }
    }
}

#[test]
fn a_flat_line_with_two_arrows_survives() {
    let arrow = |kind, width, length| {
        Some(ArrowHead {
            kind,
            width,
            length,
        })
    };
    let mut object = drawn(vec![Shape {
        frame: ShapeFrame {
            width_emu: W,
            flip_v: true,
            ..ShapeFrame::default()
        },
        geometry: ShapeGeometry::preset("line"),
        line: Some(ShapeLine {
            width_emu: 9_525,
            paint: ShapeFill::Solid([200, 0, 0, 255]),
            head: arrow(ArrowKind::Oval, ArrowSize::Small, ArrowSize::Large),
            tail: arrow(ArrowKind::Arrow, ArrowSize::Medium, ArrowSize::Medium),
            ..ShapeLine::default()
        }),
        ..Shape::default()
    }]);
    let drawing = Arc::make_mut(object.drawing.as_mut().expect("drawing"));
    drawing.height_emu = 0;
    if let InlineKind::Image { height_emu, .. } = &mut object.kind {
        *height_emu = 0;
    }
    let doc = DocumentTree::from_blocks([holding(vec![object.clone()])]);
    let back = saved(&doc);
    assert_eq!(objects(&back, 0)[0].drawing, object.drawing);
}

/// Issues #1338 / #942 — a copied shape keeps them.
#[test]
fn a_shadow_and_a_compound_line_survive() {
    let stripes = [
        LineStripes::Double,
        LineStripes::ThickThin,
        LineStripes::ThinThick,
        LineStripes::Triple,
    ];
    let aligns = [
        [0, 0],
        [50_000, 100_000],
        [100_000, 50_000],
        [50_000, 50_000],
    ];
    let shapes = stripes
        .into_iter()
        .zip(aligns)
        .map(|(stripes, align)| Shape {
            frame: whole(),
            line: Some(ShapeLine {
                width_emu: 57_150,
                paint: ShapeFill::Solid([0, 112, 192, 255]),
                stripes,
                ..Default::default()
            }),
            shadow: Some(Box::new(ShapeShadow {
                color: [0, 0, 0, 102],
                blur_emu: 50_800,
                distance_emu: 38_100,
                direction: 2_700_000,
                scale: [90_000, -19_000],
                skew: [0, 1_200_000],
                align,
                turns: align[0] == 0,
            })),
            ..Default::default()
        });
    survives(shapes.collect());
}

fn png() -> Vec<u8> {
    vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]
}

fn group() -> Vec<Shape> {
    let at = |x, y| ShapeFrame {
        x_emu: x,
        y_emu: y,
        width_emu: 400_000,
        height_emu: 300_000,
        ..ShapeFrame::default()
    };
    vec![
        Shape {
            frame: at(0, 0),
            geometry: ShapeGeometry::preset("ellipse"),
            fill: ShapeFill::Solid([255, 255, 0, 255]),
            text_color: Some([9, 8, 7, 255]),
            text: Some(Box::new(ShapeText {
                story: story("in the ellipse"),
                frame: None,
                turn: 5_400_000,
            })),
            ..Shape::default()
        },
        Shape {
            frame: ShapeFrame {
                rotation: 45 * 60_000,
                ..at(500_000, 100_000)
            },
            fill: ShapeFill::Picture {
                key: "nge_img_1".into(),
                crop: ImageCrop {
                    left: 10_000,
                    top: 0,
                    right: 25_000,
                    bottom: 0,
                },
            },
            ..Shape::default()
        },
        Shape {
            frame: at(1_000_000, 200_000),
            line: Some(ShapeLine {
                width_emu: 9_525,
                paint: ShapeFill::Solid([0, 0, 0, 255]),
                ..ShapeLine::default()
            }),
            text: Some(Box::new(ShapeText {
                story: story("in the box"),
                ..ShapeText::default()
            })),
            ..Shape::default()
        },
    ]
}

fn with_picture(mut doc: DocumentTree) -> DocumentTree {
    let blob = ImageBlob {
        content_type: "image/png".into(),
        data: png().into(),
    };
    doc.media.insert("nge_img_1".into(), blob);
    doc
}

#[test]
fn a_group_keeps_its_members_their_texts_and_its_picture() {
    let object = drawn(group());
    let doc = with_picture(DocumentTree::from_blocks([holding(vec![object.clone()])]));
    let back = saved(&doc);
    let read = objects(&back, 0)[0].drawing.as_deref().expect("a drawing");
    let want = object.drawing.as_deref().expect("a drawing");
    let key = |d: &Drawing| match &d.shapes[1].fill {
        ShapeFill::Picture { key, .. } => key.clone(),
        other => panic!("a picture, got {other:?}"),
    };
    assert_eq!(
        back.media.get(&key(read)).expect("its picture").data,
        png(),
        "{:?}",
        back.media.keys()
    );
    let mut read = read.clone();
    if let ShapeFill::Picture { key, .. } = &mut read.shapes[1].fill {
        *key = "nge_img_1".into();
    }
    assert_eq!(plain(&read), plain(want));
    assert_eq!(plain(want).1, ["in the ellipse", "in the box"]);
}

/// The size of the object is the truth: its shapes are stretched to it, on
/// the page and in the file.
#[test]
fn a_resized_drawing_is_saved_in_its_new_size() {
    let mut one = drawn(vec![Shape {
        frame: whole(),
        geometry: ShapeGeometry::preset("ellipse"),
        ..Shape::default()
    }]);
    let mut several = drawn(vec![
        Shape {
            frame: ShapeFrame {
                width_emu: W / 2,
                height_emu: H / 2,
                ..ShapeFrame::default()
            },
            ..Shape::default()
        },
        Shape {
            frame: ShapeFrame {
                x_emu: W / 2,
                y_emu: H / 2,
                width_emu: W / 2,
                height_emu: H / 2,
                ..ShapeFrame::default()
            },
            ..Shape::default()
        },
    ]);
    for o in [&mut one, &mut several] {
        if let InlineKind::Image {
            width_emu,
            height_emu,
            ..
        } = &mut o.kind
        {
            (*width_emu, *height_emu) = (W * 2, H * 3);
        }
    }
    let doc = DocumentTree::from_blocks([holding(vec![one]), holding(vec![several])]);
    let back = saved(&doc);
    for block in [0, 1] {
        let d = objects(&back, block)[0]
            .drawing
            .as_deref()
            .expect("drawing");
        assert_eq!((d.width_emu, d.height_emu), (W * 2, H * 3));
        let last = d.shapes.last().expect("a shape").frame;
        assert_eq!(
            (last.x_emu + last.width_emu, last.y_emu + last.height_emu),
            (W * 2, H * 3)
        );
    }
}

fn text_box(drawing: Option<Vec<Shape>>) -> InlineObject {
    let mut o = drawn(drawing.clone().unwrap_or_default());
    if drawing.is_none() {
        o.drawing = None;
    }
    o.kind = InlineKind::TextBox {
        width_emu: W,
        height_emu: H,
        story: Box::new(TextBoxStory {
            fill: Some([255, 255, 255, 255]),
            dirty: true,
            ..story("typed in the box")
        }),
    };
    o.anchor = Some(Box::new(FloatAnchor {
        position_h: engine::HPosition {
            offset: FloatOffset::Emu(-50_800),
            ..Default::default()
        },
        wrap: WrapKind::Square,
        ..FloatAnchor::default()
    }));
    o
}

fn box_text(o: &InlineObject) -> (&TextBoxStory, String) {
    let InlineKind::TextBox { story, .. } = &o.kind else {
        panic!("a text box, got {:?}", o.kind);
    };
    let text = story.body.iter().filter_map(|b| b.as_paragraph());
    (story, text.map(|p| p.text.as_str()).collect())
}

/// A text box in a shape of its own, alone and as a member of a group.
#[test]
fn a_text_box_keeps_the_shape_it_stands_in() {
    let own = Shape {
        frame: whole(),
        geometry: ShapeGeometry::preset("cloud"),
        fill: ShapeFill::Solid([1, 200, 3, 255]),
        own_story: true,
        ..Shape::default()
    };
    let mut beside = group();
    beside.truncate(1);
    beside[0].text = None;
    beside.push(Shape {
        frame: ShapeFrame {
            x_emu: 600_000,
            width_emu: 900_000,
            height_emu: 500_000,
            ..ShapeFrame::default()
        },
        ..own.clone()
    });
    for shapes in [vec![own], beside] {
        let object = text_box(Some(shapes));
        let doc = DocumentTree::from_blocks([holding(vec![object.clone()])]);
        let back = saved(&doc);
        let [read] = objects(&back, 0) else {
            panic!("one object");
        };
        assert_eq!(read.drawing, object.drawing);
        let (s, text) = box_text(read);
        assert_eq!(text, "typed in the box");
        assert_eq!((s.inset_left_emu, s.inset_bottom_emu), (12_700, 50_800));
        assert_eq!(s.v_align, TextBoxVAlign::Center);
        let anchor = read.anchor.as_deref().expect("floats");
        assert_eq!(anchor.position_h.offset, FloatOffset::Emu(-50_800));
        assert_eq!(anchor.wrap, WrapKind::Square);
    }
}

fn picture() -> InlineObject {
    let mut o = drawn(Vec::new());
    o.drawing = None;
    if let InlineKind::Image { rel_id, .. } = &mut o.kind {
        *rel_id = "nge_img_1".into();
    }
    o
}

fn linked(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.to_string(),
        hyperlinks: vec![Hyperlink {
            start: 0,
            end: text.len() as u32,
            target: "https://example.com/a".into(),
            ..Default::default()
        }],
        ..Paragraph::default()
    })
}

/// A document made here with a text box, a group and a picture each in its
/// header, its footer and a note.
pub(in crate::writer) fn drawings_everywhere() -> DocumentTree {
    let mut linked_group = group();
    if let Some(t) = linked_group[2].text.as_mut() {
        t.story.body = vec![linked("a link in a shape")];
    }
    let blocks = || {
        vec![
            holding(vec![text_box(None)]),
            holding(vec![drawn(linked_group.clone())]),
            holding(vec![picture()]),
        ]
    };
    let note = InlineObject {
        kind: InlineKind::FootnoteRef {
            id: 1,
            custom_mark_follows: false,
        },
        ..picture()
    };
    let mut doc = with_picture(DocumentTree::from_blocks([holding(vec![note])]));
    for (header, rid) in [(true, "ngeHf1"), (false, "ngeHf2")] {
        let (stories, refs) = if header {
            (&mut doc.headers, &mut doc.body_section.header_refs)
        } else {
            (&mut doc.footers, &mut doc.body_section.footer_refs)
        };
        stories.insert(rid.into(), blocks());
        refs.default = Some(rid.into());
        let dirty = &mut doc.hf_dirty;
        let edited = if header {
            &mut dirty.headers
        } else {
            &mut dirty.footers
        };
        edited.insert(rid.into());
    }
    let mut body = vec![paragraph("note")];
    body.extend(blocks());
    doc.footnote_stories.insert(
        1,
        NoteStory {
            id: 1,
            kind: NoteKind::Footnote,
            body,
            dirty: true,
            ..NoteStory::default()
        },
    );
    doc
}

/// A header, a footer and a note are parts of their own: they bind their own
/// prefixes and name their own pictures.
#[test]
fn a_header_a_footer_and_a_note_hold_boxes_drawings_and_pictures() {
    let back = saved(&drawings_everywhere());
    let header = back.headers.values().next().expect("a header");
    let footer = back.footers.values().next().expect("a footer");
    let note = &back.footnote_stories[&1].body[1..];
    for (place, story) in [
        ("header", &header[..]),
        ("footer", &footer[..]),
        ("note", note),
    ] {
        let object = |i: usize| &story[i].as_paragraph().expect("paragraph").inline_objects[0];
        assert_eq!(box_text(object(0)).1, "typed in the box", "{place}");
        let drawing = object(1).drawing.as_deref().expect(place);
        assert_eq!(plain(drawing).1, ["in the ellipse", "a link in a shape"]);
        let shapes = drawing.stories().last().expect("a text");
        let link = &shapes.body[0].as_paragraph().expect("paragraph").hyperlinks;
        assert_eq!(link[0].target, "https://example.com/a", "{place}");
        let ShapeFill::Picture { key, .. } = &drawing.shapes[1].fill else {
            panic!("{place}: a picture");
        };
        assert_eq!(back.media[key].data, png(), "{place}");
        let InlineKind::Image {
            rel_id, media_key, ..
        } = &object(2).kind
        else {
            panic!("{place}: a picture");
        };
        let key = media_key.as_ref().unwrap_or(rel_id);
        assert_eq!(back.media.get(key).expect(place).data, png(), "{place}");
    }
}
