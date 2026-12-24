//! Issue #1099 - a shape, a line or a group that was turned or mirrored,
//! through a whole save: the change stands in the object's own transform (and
//! in the VML twin), every other byte is the source's, and what the file says
//! afterwards is drawn as it was drawn before the save.

use super::vml_patch_tests::{package, resized, saved, the_object};
use crate::{read_docx, save_docx, test_fixtures::SHAPES_DOCUMENT_XML, test_fixtures::docx_of};
use engine::drawing::{Drawing, ShapeFrame};
use engine::{BlockPath, DocumentTree, ImageFraming, PictureFrameChange};

const DEGREE: i32 = 60_000;
const INCH: i64 = 914_400;

fn turned(doc: &DocumentTree, degrees: i32, flip_h: bool, flip_v: bool) -> DocumentTree {
    let framing = Some(ImageFraming {
        rotation: degrees * DEGREE,
        flip_h,
        flip_v,
        ..ImageFraming::default()
    });
    let change = PictureFrameChange {
        framing,
        ..PictureFrameChange::default()
    };
    doc.try_set_picture_frame_at(&BlockPath::top(0), 0, change)
        .expect("another turn")
}

fn drawing(doc: &DocumentTree) -> &Drawing {
    the_object(doc).drawing.as_deref().expect("a drawing")
}

/// The same shapes in the same places, to the EMU a half may be rounded to.
#[track_caller]
fn same(a: &Drawing, b: &Drawing) {
    assert_eq!(a.turn(), b.turn());
    assert_eq!(a.shapes.len(), b.shapes.len());
    let numbers = |f: &ShapeFrame| {
        let turn = i64::from(f.rotation);
        [f.x_emu, f.y_emu, f.width_emu, f.height_emu, turn]
    };
    for (a, b) in a.shapes.iter().zip(&b.shapes) {
        let (x, y) = (&a.frame, &b.frame);
        assert_eq!((x.flip_h, x.flip_v), (y.flip_h, y.flip_v), "{x:?} {y:?}");
        for (m, n) in numbers(x).into_iter().zip(numbers(y)) {
            assert!((m - n).abs() <= 1, "{x:?} is not {y:?}");
        }
    }
}

/// An inline drawing of 2 in x 1 in around `content`.
fn inline(content: &str) -> String {
    format!(
        "<w:drawing><wp:inline><wp:extent cx=\"1828800\" cy=\"914400\"/>\
         <wp:docPr id=\"7\" name=\"It\" descr=\"an arrow\"/><a:graphic><a:graphicData uri=\"u\">\
         {content}</a:graphicData></a:graphic></wp:inline></w:drawing>"
    )
}

fn shape(properties: &str) -> String {
    format!(
        "<wps:wsp><wps:cNvSpPr/><wps:spPr bwMode=\"auto\">{properties}<a:prstGeom prst=\"rightArrow\"/>\
         <a:effectLst/></wps:spPr><wps:bodyPr rot=\"0\"/></wps:wsp>"
    )
}

/// A group of 200 x 100 units: a square at its left end, turned by itself,
/// and an oval at its right end.
fn group(transform: &str) -> String {
    let member = |x: i32, turn: &str, preset: &str| {
        format!(
            "<wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm{turn}><a:off x=\"{x}\" y=\"10\"/>\
             <a:ext cx=\"50\" cy=\"30\"/></a:xfrm><a:prstGeom prst=\"{preset}\"/></wps:spPr>\
             <wps:bodyPr/></wps:wsp>"
        )
    };
    format!(
        "<wpg:wgp><wpg:cNvGrpSpPr/><wpg:grpSpPr>{transform}</wpg:grpSpPr>{}{}</wpg:wgp>",
        member(0, " rot=\"1200000\"", "rect"),
        member(150, "", "ellipse")
    )
}

const TRANSFORM: &str =
    "<a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1828800\" cy=\"914400\"/></a:xfrm>";
const GROUP_TRANSFORM: &str = "<a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1828800\" cy=\"914400\"/>\
     <a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"200\" cy=\"100\"/></a:xfrm>";

/// What Word is told a tilted 2 x 1 in object takes.
const TILTED_EFFECT: &str =
    "<wp:effectExtent l=\"106093\" t=\"395947\" r=\"106093\" b=\"395947\"/>";

/// The acceptance of #1099: only the shape's own transform, and the room Word
/// is told a turned object takes, change. On its side it takes none (#1276).
#[test]
fn a_shape_is_turned_in_its_own_transform() {
    let (xml, doc) = package(&inline(&shape(TRANSFORM)));
    let quarter = turned(&doc, 90, false, false);
    let (new, again) = saved(&quarter);
    let wanted = xml.replace("<a:xfrm>", "<a:xfrm rot=\"5400000\">");
    assert_eq!(new, wanted);
    same(drawing(&again), drawing(&quarter));

    /* Tilted and mirrored, then back: the file is as it was but for the room. */
    let mirrored = turned(&again, 30, true, true);
    let (new, again) = saved(&mirrored);
    let tilted = xml
        .replace(
            "<a:xfrm>",
            "<a:xfrm rot=\"1800000\" flipH=\"1\" flipV=\"1\">",
        )
        .replace(
            "cy=\"914400\"/><wp:docPr",
            &format!("cy=\"914400\"/>{TILTED_EFFECT}<wp:docPr"),
        );
    assert_eq!(new, tilted);
    same(drawing(&again), drawing(&mirrored));
    let (new, again) = saved(&turned(&again, 0, false, false));
    let none = "<wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>";
    assert_eq!(
        new,
        tilted
            .replace(" rot=\"1800000\" flipH=\"1\" flipV=\"1\"", "")
            .replace(TILTED_EFFECT, none)
    );
    same(drawing(&again), drawing(&doc));
}

/// A shape that says nothing of its place gets the transform, first in its
/// properties; turned and resized at once, both are saved.
#[test]
fn a_shape_without_a_transform_gets_one() {
    let (xml, doc) = package(&inline(&shape("")));
    let edited = resized(&turned(&doc, 180, false, false), (INCH, INCH));
    let (new, again) = saved(&edited);
    let transform = "<a:xfrm rot=\"10800000\"><a:off x=\"0\" y=\"0\"/>\
                     <a:ext cx=\"914400\" cy=\"914400\"/></a:xfrm>";
    assert!(
        new.contains(&format!("<wps:spPr bwMode=\"auto\">{transform}<a:prstGeom")),
        "{new}"
    );
    assert!(new.contains("<a:effectLst/>") && xml.contains("<a:effectLst/>"));
    let frame = drawing(&again).shapes[0].frame;
    assert_eq!((frame.width_emu, frame.height_emu), (INCH, INCH));
    assert_eq!(frame.rotation, 180 * DEGREE);
}

/// A group is turned as a whole: its transform changes, its members keep
/// their bytes, and each stands where it stood on the page before the save.
#[test]
fn a_group_is_turned_as_a_whole() {
    for (degrees, flip_h, flip_v) in [
        (90, false, false),
        (33, false, false),
        (0, true, false),
        (301, true, false),
        (45, false, true),
        (77, true, true),
    ] {
        let (xml, doc) = package(&inline(&group(GROUP_TRANSFORM)));
        let edited = turned(&doc, degrees, flip_h, flip_v);
        let (new, again) = saved(&edited);
        let after = |xml: &str| xml.split_once("</a:xfrm>").expect("it").1.to_string();
        assert_eq!(after(&new), after(&xml), "the members keep their bytes");
        same(drawing(&again), drawing(&edited));
        /* And from one turn to another, not only from upright. */
        let twice = turned(&again, 15, !flip_h, flip_v);
        same(drawing(&saved(&twice).1), drawing(&twice));
        let back = turned(&twice, 0, false, false);
        let (last, upright) = saved(&back);
        same(drawing(&upright), drawing(&doc));
        assert_eq!(after(&last), after(&xml));
    }
}

/// Members of a group that names no space for them stand in one of its size.
/// They grow with it, turned or not, so the file names that space.
#[test]
fn a_group_without_a_space_of_its_own_is_resized() {
    let bare = "<a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"200\" cy=\"100\"/></a:xfrm>";
    let offset = bare.replace("</a:xfrm>", "<a:chOff x=\"20\" y=\"0\"/></a:xfrm>");
    let own = "<a:chExt cx=\"200\" cy=\"100\"/></a:xfrm>";
    let frame = "<a:chExt cx=\"1828800\" cy=\"914400\"/></a:xfrm>";
    for (transform, named) in [
        (bare, own),
        (offset.as_str(), own),
        ("", frame),
        (GROUP_TRANSFORM, own),
    ] {
        let (_, doc) = package(&inline(&group(transform)));
        let (still, _) = saved(&turned(&doc, 90, false, false));
        assert_eq!(still.contains("chExt"), transform == GROUP_TRANSFORM);
        let edited = resized(&doc, (INCH, 2 * INCH));
        for edited in [turned(&edited, 90, false, true), edited] {
            let (new, _) = saved(&edited);
            assert_eq!(new.matches(named).count(), 1, "{new}");
            assert_eq!(new.matches("chExt").count(), 1, "{new}");
        }
    }
}

/// Word keeps a VML twin of a shape for Word 2007, and older files hold VML
/// alone: both say the turn in their style.
#[test]
fn vml_says_the_turn_in_its_style() {
    let arrow = "<w:pict><v:shape style=\"width:144pt;height:72pt;visibility:visible\" \
                 coordsize=\"100,100\" path=\"m0,0l100,50,0,100xe\"/></w:pict>";
    let twin = format!(
        "<mc:AlternateContent><mc:Choice Requires=\"wps\">{}</mc:Choice>\
         <mc:Fallback>{arrow}</mc:Fallback></mc:AlternateContent>",
        inline(&shape(TRANSFORM))
    );
    let said = ";rotation:30;flip:x\"";
    for run in [twin.as_str(), arrow] {
        let (xml, doc) = package(run);
        let edited = turned(&doc, 30, true, false);
        let (new, again) = saved(&edited);
        let style = "visibility:visible";
        assert!(new.contains(&format!("{style}{said}")), "{new}");
        same(drawing(&again), drawing(&edited));
        let (new, _) = saved(&turned(&again, 0, false, false));
        let tail = |xml: &str| xml[xml.find("<w:pict>").expect("vml")..].to_string();
        assert_eq!(tail(&new), tail(&xml), "and back");
    }
}

/// What is drawn by its points and a group say it the same way.
#[test]
fn a_vml_line_and_a_vml_group_are_turned() {
    let line = "<w:pict><v:line style=\"position:absolute;z-index:3\" from=\"10pt,20pt\" \
                to=\"110pt,60pt\"/></w:pict>";
    let group = "<w:pict><v:group style=\"width:200pt;height:100pt\" coordsize=\"2000,1000\">\
                 <v:rect style=\"position:absolute;left:0;top:0;width:900;height:400\"/>\
                 <v:oval style=\"position:absolute;left:1000;top:0;width:900;height:900\"/>\
                 </v:group></w:pict>";
    for run in [line, group] {
        let (_, doc) = package(run);
        let edited = turned(&doc, 45, false, true);
        let (new, again) = saved(&edited);
        assert!(new.contains("rotation:45;flip:y\""), "{new}");
        same(drawing(&again), drawing(&edited));
    }
}

/// The groups of a real page: turned, saved and read, each is what it was on
/// the page; and a file nobody edited keeps its bytes whatever is turned in it.
#[test]
fn the_shapes_of_a_page_are_turned_and_read_back() {
    let xml = SHAPES_DOCUMENT_XML
        .replace(
            "<wpg:grpSpPr><a:xfrm>",
            "<wpg:grpSpPr><a:xfrm rot=\"600000\" flipV=\"1\">",
        )
        .replace("<wps:spPr><a:xfrm>", "<wps:spPr><a:xfrm flipH=\"1\">");
    let doc = read_docx(&docx_of(&xml, &[], &[])).expect("reads").document;
    let part = |doc: &DocumentTree| {
        let bytes = save_docx(doc).expect("saves");
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).expect("zip");
        let mut out = String::new();
        let mut part = zip.by_name("word/document.xml").expect("part");
        std::io::Read::read_to_string(&mut part, &mut out).expect("utf-8");
        (out, read_docx(&bytes).expect("reads again").document)
    };
    assert_eq!(part(&doc).0, xml, "nothing was edited");

    let mut live = doc.clone();
    let mut count = 0;
    for block in 0..doc.blocks.len() {
        let path = BlockPath::top(block as u32);
        let Some(p) = doc.paragraph_at_path(&path) else {
            continue;
        };
        for io in p.inline_objects.iter().filter(|io| io.framing().is_some()) {
            let mut framing = io.framing().expect("it can be turned");
            framing.rotation = (framing.rotation + 75 * DEGREE) % (360 * DEGREE);
            framing.flip_h = !framing.flip_h;
            let change = PictureFrameChange {
                framing: Some(framing),
                ..PictureFrameChange::default()
            };
            live = live
                .try_set_picture_frame_at(&path, io.at, change)
                .expect("turned");
            count += 1;
        }
    }
    assert!(count > 8, "{count}");
    let again = part(&live).1;
    for (a, b) in live.blocks.iter().zip(again.blocks.iter()) {
        let (Some(a), Some(b)) = (a.as_paragraph(), b.as_paragraph()) else {
            continue;
        };
        assert_eq!(a.inline_objects.len(), b.inline_objects.len());
        for (a, b) in a.inline_objects.iter().zip(&b.inline_objects) {
            if let (Some(a), Some(b)) = (&a.drawing, &b.drawing) {
                same(b, a);
            }
        }
    }
}
