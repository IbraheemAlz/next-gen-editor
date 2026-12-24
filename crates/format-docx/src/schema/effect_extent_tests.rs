//! Issues #945 / #1276 - the room an object takes past its extent is what its
//! file says, and what it says after an edit is what the save then writes.

use super::drawing_patch::patch_drawing;
use super::drawing_patch::tests::{ANCHOR, EFFECT, drawing, object, resize};
use super::effect_extent::{effect_extent, said};
use crate::read_docx;
use crate::test_fixtures::{self as fx, SHAPES_DOCUMENT_XML, docx_of};
use engine::{InlineKind, InlineObject};

const INLINE: &str = r#"<wp:inline distT="0" distB="0" distL="0" distR="0">"#;
const DEGREE: i32 = 60_000;
/// 1 pt, in EMU.
const PT: i64 = 12_700;

/// An in-line picture turned by `degrees`, 2 x 1 in.
fn picture(degrees: i32, effect: &str) -> String {
    let rot = degrees * DEGREE;
    drawing(INLINE, "</wp:inline>", effect)
        .replace(r#"<wp:wrapSquare wrapText="bothSides"/>"#, "")
        .replace(r#"rot="5400000""#, &format!(r#"rot="{rot}""#))
}

fn edges([l, t, r, b]: [i64; 4]) -> String {
    format!(r#"<wp:effectExtent l="{l}" t="{t}" r="{r}" b="{b}"/>"#)
}

fn turn(obj: &mut InlineObject, degrees: i32) {
    if let InlineKind::Image { framing, .. } = &mut obj.kind {
        framing.rotation = degrees * DEGREE;
    }
}

/// The numbers stand as the file has them, whatever the picture looks like: a
/// border is no reason for room, nor is a turn.
#[test]
fn the_file_says_how_much_room_there_is() {
    for degrees in [0, 30, 90] {
        for said in [[0; 4], [19_050, 6_350, 9_525, 0], [92_710; 4]] {
            let src = picture(degrees, &edges(said));
            assert_eq!(effect_extent(&object(&src)), said, "{degrees} degrees");
        }
        let silent = object(&picture(degrees, ""));
        assert_eq!(effect_extent(&silent), [0; 4], "{degrees} degrees");
    }
}

/// What no program should write: no number, a length with a unit, a number
/// below zero or past the 22 in a drawing may have.
#[test]
fn odd_numbers_are_held_to_what_a_drawing_may_have() {
    let odd = [
        (r#"<wp:effectExtent l="7"/>"#, [7, 0, 0, 0]),
        (
            r#"<wp:effectExtent l="x" t="1pt" r="-5" b=""/>"#,
            [0, PT, 0, 0],
        ),
        (
            r#"<wp:effectExtent l="99999999999999999999" t="NaN" r="1e300" b="-1e300"/>"#,
            [engine::MAX_DRAWING_EMU, 0, engine::MAX_DRAWING_EMU, 0],
        ),
        (r#"<wp:effectExtentx l="7"/>"#, [0; 4]),
    ];
    for (effect, want) in odd {
        assert_eq!(
            effect_extent(&object(&picture(0, effect))),
            want,
            "{effect}"
        );
    }
}

/// What Word itself wrote for pictures it turned (#868): 40 x 20 pt by 30
/// degrees in the line, 100 x 50 pt by a quarter turn.
#[test]
fn a_turned_picture_says_what_word_writes() {
    let src = picture(0, &edges([0; 4]));
    let mut obj = object(&src);
    resize(&mut obj, 40 * PT, 20 * PT);
    turn(&mut obj, 30);
    let word = [29_470, 109_985, 29_470, 109_985];
    assert_eq!(effect_extent(&obj), word);
    let saved = patch_drawing(&obj, src.as_bytes()).expect("patched");
    assert!(saved.contains(&edges(word)), "{saved}");

    resize(&mut obj, 100 * PT, 50 * PT);
    turn(&mut obj, 90);
    assert_eq!(effect_extent(&obj), [0; 4]);
    let saved = patch_drawing(&obj, src.as_bytes()).expect("patched");
    assert!(saved.contains(&edges([0; 4])), "{saved}");

    /* One that has no markup yet is written from the model. */
    obj.source_xml = None;
    assert_eq!(effect_extent(&obj), [0; 4]);
    resize(&mut obj, 40 * PT, 20 * PT);
    turn(&mut obj, 30);
    assert_eq!(effect_extent(&obj), word);
}

/// The page asks an edited object for its room before the file is saved: it is
/// the room the saved file then has.
#[test]
fn an_edited_object_has_the_room_its_saved_file_will_say() {
    let (across, down) = (2 * 914_400, 914_400);
    let mut tried = 0;
    let files = [
        edges([0; 4]),
        edges([19_050, 6_350, 9_525, 0]),
        /* The turn's own share and a shadow; half an inch above and below. */
        edges([106_093, 395_947, 150_000, 420_000]),
        edges([0, 457_200, 0, 457_200]),
        EFFECT.to_string(),
        String::new(),
    ];
    for effect in &files {
        for was in [0, 30, 60, 90, 300] {
            let src = picture(was, effect);
            for now in [0, 30, 60, 90, 270, 300] {
                for (w, h) in [(across, down), (across / 2, down / 2), (down, across)] {
                    let mut obj = object(&src);
                    resize(&mut obj, w, h);
                    turn(&mut obj, now);
                    let saved = patch_drawing(&obj, src.as_bytes()).expect("patched");
                    let again = object(&saved);
                    assert_eq!(
                        effect_extent(&obj),
                        effect_extent(&again),
                        "{effect} at {was}, then {now} degrees and {w} x {h}: {saved}"
                    );
                    tried += 1;
                }
            }
        }
    }
    assert_eq!(tried, 6 * 5 * 6 * 3);
}

/// A file of this editor from before issue #1276 counts the share of a quarter
/// turn from the extent as it is spelled. It says so, and shows so, in Word
/// too; a resize keeps the way it counts, a new turn counts as Word does.
#[test]
fn an_old_share_of_a_quarter_turn_ends_with_the_next_turn() {
    let half = 457_200;
    let src = picture(90, &edges([0, half, 0, half]));
    let mut obj = object(&src);
    assert_eq!(effect_extent(&obj), [0, half, 0, half]);
    resize(&mut obj, 914_400, half);
    assert_eq!(effect_extent(&obj), [0, half / 2, 0, half / 2]);
    turn(&mut obj, 270);
    assert_eq!(effect_extent(&obj), [0; 4]);

    /* A real shadow on a quarter turn is no such share. */
    let shadow = [50_800; 4];
    let mut obj = object(&picture(90, &edges(shadow)));
    turn(&mut obj, 270);
    assert_eq!(effect_extent(&obj), shadow);
    turn(&mut obj, 0);
    assert_eq!(effect_extent(&obj), shadow);
}

/// The edges of the wrap are the wrap's.
#[test]
fn the_edges_of_a_wrap_are_not_the_object_s() {
    let wrap = concat!(
        r#"<wp:wrapSquare wrapText="bothSides"><wp:effectExtent l="1" t="2" r="3" b="4"/>"#,
        "</wp:wrapSquare>"
    );
    for (effect, want) in [("", [0; 4]), (EFFECT, [0, 457_200, 19_050, 438_150])] {
        let src = drawing(ANCHOR, "</wp:anchor>", effect)
            .replace(r#"<wp:wrapSquare wrapText="bothSides"/>"#, wrap);
        assert_eq!(effect_extent(&object(&src)), want);
    }
}

fn first_object(body: &str) -> InlineObject {
    let (head, _) = SHAPES_DOCUMENT_XML.split_once("<w:body>").expect("a body");
    let xml = format!("{head}<w:body><w:p><w:r>{body}</w:r></w:p></w:body></w:document>");
    let doc = read_docx(&docx_of(&xml, &[], &[])).expect("read").document;
    let engine::Block::Paragraph(p) = &doc.blocks[0] else {
        unreachable!("a paragraph")
    };
    p.inline_objects[0].clone()
}

/// A shape with a picture in its text and a twin for Word 2007: the numbers of
/// the branch that is read, and of the object itself.
#[test]
fn a_shape_is_asked_for_its_own_edges() {
    let shape = |own: &str, text: &str| {
        format!(
            "<w:drawing><wp:inline><wp:extent cx=\"508000\" cy=\"254000\"/>{own}\
             <wp:docPr id=\"7\" name=\"It\"/><a:graphic><a:graphicData uri=\"u\">\
             <wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm rot=\"1800000\"><a:off x=\"0\" y=\"0\"/>\
             <a:ext cx=\"508000\" cy=\"254000\"/></a:xfrm><a:prstGeom prst=\"rect\"/></wps:spPr>\
             <wps:txbx><w:txbxContent><w:p>{text}</w:p></w:txbxContent></wps:txbx><wps:bodyPr/>\
             </wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing>"
        )
    };
    let nested = format!("<w:r>{}</w:r>", picture(0, &edges([9, 9, 9, 9])));
    let own = [1, 2, 3, 4];
    for (said, want) in [(edges(own), own), (String::new(), [0; 4])] {
        let taken = shape(&said, &nested);
        assert_eq!(effect_extent(&first_object(&taken)), want);
        let both = format!(
            "<mc:AlternateContent><mc:Choice Requires=\"nobody\">{}</mc:Choice>\
             <mc:Choice Requires=\"wps\">{taken}</mc:Choice><mc:Fallback><w:pict>\
             <v:rect style=\"width:40pt;height:20pt\"/></w:pict></mc:Fallback></mc:AlternateContent>",
            shape(&edges([8, 8, 8, 8]), "")
        );
        assert_eq!(effect_extent(&first_object(&both)), want);
    }
}

/// VML has no word on it: a picture on the tilt gets what its corners need, as
/// it always did, a shape nothing.
#[test]
fn vml_says_nothing_of_its_room() {
    let picture = |style: &str| {
        let mut obj = object(&format!(
            "<w:pict><v:shape style=\"width:40pt;height:20pt{style}\">\
             <v:imagedata r:id=\"rId5\"/></v:shape></w:pict>"
        ));
        obj.anchor = None;
        obj
    };
    assert_eq!(effect_extent(&picture("")), [0; 4]);
    assert_eq!(
        effect_extent(&picture(";rotation:30")),
        [29_470, 109_985, 29_470, 109_985]
    );
    let shape = first_object(
        "<w:pict><v:rect style=\"width:40pt;height:20pt;rotation:30\" fillcolor=\"red\"/></w:pict>",
    );
    assert!(shape.drawing.is_some());
    assert_eq!(effect_extent(&shape), [0; 4]);
}

/// The page reads the few tags that say it. The save reads the whole element:
/// both say the same of every object of every file here.
#[test]
fn the_quick_reading_is_the_writer_s() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    let mut files: Vec<Vec<u8>> = std::fs::read_dir(dir)
        .expect("fixtures")
        .map(|f| f.expect("a file").path())
        .filter(|p| p.extension().is_some_and(|e| e == "docx"))
        .map(|p| std::fs::read(&p).expect("reads"))
        .collect();
    files.extend([
        fx::shapes_docx(),
        fx::framed_pictures_docx(),
        fx::bordered_picture_docx(),
        fx::charts_docx(),
    ]);
    let (mut seen, mut turned) = (0, 0);
    for bytes in files {
        let Ok(archive) = read_docx(&bytes) else {
            continue;
        };
        let doc = &archive.document;
        for story in doc.story_refs() {
            let blocks = doc.story_blocks(&story).expect("a story");
            engine::for_each_paragraph_nested(&blocks, &mut |_, p| {
                for io in &p.inline_objects {
                    let (size, src) = match &io.kind {
                        InlineKind::Image {
                            width_emu,
                            height_emu,
                            ..
                        } => ((*width_emu, *height_emu), io.source_xml.as_deref()),
                        InlineKind::TextBox {
                            width_emu,
                            height_emu,
                            story,
                        } => (
                            (*width_emu, *height_emu),
                            story.source_xml.as_deref().map(str::as_bytes),
                        ),
                        _ => continue,
                    };
                    let src = src.unwrap_or_default();
                    let at = super::drawing_patch::taken(src).unwrap_or(0..0);
                    let element = &src[at];
                    if !element.starts_with(b"<w:drawing") {
                        continue;
                    }
                    let (stand, edges) = said(element).expect("a drawing");
                    let xml = String::from_utf8_lossy(element);
                    assert_eq!(stand.size, size, "{xml:.900}");
                    if let Some(framing) = super::drawing_patch::framing_of(io) {
                        assert_eq!(stand.rotation, framing.rotation, "{xml:.900}");
                        turned += usize::from(framing.rotation != 0);
                    }
                    let says = edges.map(|e| e.unwrap_or(0).max(0));
                    assert_eq!(effect_extent(io), says, "{xml:.900}");
                    seen += 1;
                }
            });
        }
    }
    assert!(seen > 60 && turned >= 5, "{seen} objects, {turned} turned");
}
