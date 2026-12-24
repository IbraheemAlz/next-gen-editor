//! Issue #1238 — text typed beside an object goes on like the text there,
//! never like the object: a note's raised number, a picture, a text box.

use crate::*;

const OBJECT: u32 = '\u{FFFC}'.len_utf8() as u32;

/// 14 pt, bold, red.
fn text_look() -> SpanStyle {
    SpanStyle {
        font_size: Some(14.0),
        bold: Some(true),
        color: Some([200, 0, 0, 255]),
        ..SpanStyle::default()
    }
}

/// What Word gives the run of an object: raised, in a style of its own, with
/// properties the model only carries along.
fn object_look() -> SpanStyle {
    let mut grab_bag = None;
    GrabBag::push_into(&mut grab_bag, b"<w:noProof/>".to_vec());
    SpanStyle {
        vert_align: Some(VertAlign::Superscript),
        char_style: Some("FootnoteReference".into()),
        grab_bag,
        ..SpanStyle::default()
    }
}

fn object(at: u32, kind: InlineKind) -> InlineObject {
    InlineObject {
        at,
        kind,
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    }
}

fn kinds() -> Vec<InlineKind> {
    vec![
        InlineKind::FootnoteRef {
            id: 1,
            custom_mark_follows: false,
        },
        InlineKind::EndnoteRef {
            id: 1,
            custom_mark_follows: false,
        },
        InlineKind::Image {
            rel_id: "rId1".into(),
            width_emu: 914_400,
            height_emu: 914_400,
            media_key: None,
            framing: Default::default(),
        },
        InlineKind::TextBox {
            width_emu: 914_400,
            height_emu: 914_400,
            story: Default::default(),
        },
        InlineKind::Symbol {
            font: "Wingdings".into(),
            char: "F0FC".into(),
        },
    ]
}

/// `before`, `objects` times the object, `behind`; the text in its look, the
/// objects in theirs, the mark in italics.
fn paragraph(before: &str, objects: u32, behind: &str, kind: &InlineKind) -> Paragraph {
    let text = format!("{before}{}{behind}", "\u{FFFC}".repeat(objects as usize));
    let (first, end) = (before.len() as u32, before.len() as u32 + objects * OBJECT);
    let all = text.len() as u32;
    let bare = Paragraph {
        text,
        inline_objects: (0..objects)
            .map(|i| object(first + i * OBJECT, kind.clone()))
            .collect(),
        mark_style: Some(Box::new(SpanStyle {
            italic: Some(true),
            ..SpanStyle::default()
        })),
        ..Paragraph::default()
    };
    bare.set_style(0, first, text_look())
        .set_style(first, end, object_look())
        .set_style(end, all, text_look())
}

fn at(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

/// The look of `X` typed at `offset`; everything else keeps its own.
fn typed(p: &Paragraph, offset: u32) -> SpanStyle {
    let doc = DocumentTree::from_blocks(vec![Block::Paragraph(p.clone())]);
    let out = doc.insert_text(at(offset), "X");
    let out = out.nth_paragraph(0).expect("the paragraph").clone();
    let look = out.style_at(offset);
    assert_eq!(look, p.typing_style_at(offset), "what the ribbon shows");
    for (i, _) in p.text.char_indices().map(|(i, c)| (i as u32, c)) {
        let now = i + u32::from(i >= offset);
        assert_eq!(out.style_at(now), p.style_at(i), "the character at {i}");
        assert_eq!(out.is_object(now), p.is_object(i));
    }
    look
}

#[test]
fn text_behind_an_object_goes_on_like_the_text_in_front_of_it() {
    for kind in kinds() {
        for objects in [1, 2] {
            for behind in ["", " is"] {
                let p = paragraph("The budget", objects, behind, &kind);
                let end = 10 + objects * OBJECT;
                assert_eq!(typed(&p, end), text_look(), "{kind:?} {objects} {behind:?}");
            }
        }
    }
}

#[test]
fn text_in_front_of_the_first_object_goes_on_like_the_text_behind_it() {
    for kind in kinds() {
        let p = paragraph("", 1, "budget", &kind);
        assert_eq!(typed(&p, 0), text_look(), "{kind:?}");
        assert_eq!(typed(&p, OBJECT), text_look(), "{kind:?}");
    }
}

/// Nothing but objects: the paragraph mark says how text looks here.
#[test]
fn a_paragraph_of_objects_alone_asks_its_mark() {
    for kind in kinds() {
        let p = paragraph("", 2, "", &kind);
        for offset in [0, OBJECT, 2 * OBJECT] {
            let look = typed(&p, offset);
            assert_eq!(look.italic, Some(true), "{kind:?} {offset}");
            assert_eq!(look.vert_align, None, "{kind:?} {offset}");
            assert_eq!(look.char_style, None, "{kind:?} {offset}");
        }
    }
}

/// The text in front that says nothing is an answer, too.
#[test]
fn plain_text_in_front_stays_plain_behind_the_object() {
    for kind in kinds() {
        let p = paragraph("The budget", 1, " is", &kind).set_style(0, 10, SpanStyle::default());
        assert_eq!(typed(&p, 10 + OBJECT), SpanStyle::default(), "{kind:?}");
    }
}

/// Behind a link that a note's number follows the text is not blue.
#[test]
fn text_behind_a_link_and_its_note_has_no_link_look() {
    let link_look = SpanStyle {
        color: Some([5, 99, 193, 255]),
        underline: Some(UnderlineStyle::Single),
        ..text_look()
    };
    let kind = &kinds()[0];
    let mut p = paragraph("see page", 1, "", kind).set_style(4, 8, link_look);
    p.hyperlinks.push(Hyperlink {
        start: 4,
        end: 8,
        target: "https://example.com/".into(),
        attrs: Vec::new(),
        in_drawing: false,
    });
    let doc = DocumentTree::from_blocks(vec![Block::Paragraph(p)]);
    let out = doc.insert_text(at(8 + OBJECT), "X");
    let out = out.nth_paragraph(0).expect("the paragraph");
    assert_eq!(out.style_at(8 + OBJECT), text_look());
    assert_eq!(out.links().len(), 1);
    assert_eq!((out.links()[0].start, out.links()[0].end), (4, 8));
}

/// Enter behind the object: the new line is written like the text.
#[test]
fn the_line_behind_an_object_starts_in_the_look_of_the_text() {
    for kind in kinds() {
        let p = paragraph("The budget", 1, "", &kind);
        let doc = DocumentTree::from_blocks(vec![Block::Paragraph(p)]);
        let doc = doc.split_paragraph(at(10 + OBJECT));
        let next = doc.nth_paragraph(1).expect("the new line");
        let mark = next.mark_style.as_deref().expect("its mark");
        assert_eq!(*mark, text_look(), "{kind:?}");
    }
}
