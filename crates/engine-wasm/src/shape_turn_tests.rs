//! Issue #1099 — a shape, a line and a group are turned and mirrored by the
//! command that turns a picture, wherever they stand: one undo step, and the
//! page after a save and a reopening is the page before it. What cannot be
//! turned says so and refuses.

use super::picture_command_tests::{
    apply, every_place_of, send, text_doc, the_picture, undo_depth,
};
use super::picture_wrap_tests::{open_docx, saved};
use super::shape_tests::{document, painted, scene};
use super::*;
use bridge::{ErrorKind, ImageRect, PictureFraming, PictureSize};
use format_docx::test_fixtures::{charts_docx, docx_of};

const DEGREE: i32 = 60_000;
const INCH: i64 = 914_400;

/// `content` in a drawing of 2 in x 1 in in the line of text, which binds its
/// prefixes itself: it is put into other documents.
fn inline(content: &str) -> String {
    let root = document("");
    let (root, _) = root.split_once("<w:body>").expect("a body");
    let binds = |a: &&str| a.starts_with("xmlns:") && !a.starts_with("xmlns:w=");
    let own: Vec<&str> = root
        .trim_end_matches('>')
        .split_whitespace()
        .filter(binds)
        .collect();
    let own = own.join(" ");
    format!(
        "<w:p><w:r><w:drawing {own}><wp:inline><wp:extent cx=\"1828800\" cy=\"914400\"/>\
         <wp:docPr id=\"7\" name=\"It\"/><a:graphic><a:graphicData uri=\"u\">{content}\
         </a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
    )
}

fn shape(frame: &str, preset: &str, more: &str) -> String {
    format!(
        "<wps:wsp><wps:cNvSpPr/><wps:spPr>{frame}<a:prstGeom prst=\"{preset}\"/>\
         <a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></wps:spPr>{more}<wps:bodyPr/>\
         </wps:wsp>"
    )
}

/// A shape turned by itself at the left end, another at the right end.
fn group(content: &str) -> String {
    let at = |x: i64, turn: &str| {
        format!(
            "<a:xfrm{turn}><a:off x=\"{x}\" y=\"100000\"/><a:ext cx=\"500000\" cy=\"300000\"/></a:xfrm>"
        )
    };
    format!(
        "{content}<a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1828800\" cy=\"914400\"/></a:xfrm>\
         </wpg:grpSpPr>{}{}",
        shape(&at(0, " rot=\"1200000\""), "rightArrow", ""),
        shape(&at(1_300_000, ""), "triangle", "")
    )
}

fn arrow() -> String {
    inline(&shape("", "rightArrow", ""))
}

fn two_shapes() -> String {
    inline(&format!(
        "{}</wpg:wgp>",
        group("<wpg:wgp><wpg:cNvGrpSpPr/><wpg:grpSpPr>")
    ))
}

fn docx(body: &str) -> Vec<u8> {
    docx_of(&document(body), &[], &[])
}

fn opened(bytes: Vec<u8>) -> Engine {
    let mut e = tests::test_engine_with_doc(text_doc());
    apply(&mut e, open_docx(bytes));
    e
}

fn turn(im: &ImageRect, degrees: i32, flip_h: bool, flip_v: bool) -> Command {
    framed(
        im,
        PictureFraming {
            rotation: degrees * DEGREE,
            flip_h,
            flip_v,
            ..PictureFraming::default()
        },
        None,
    )
}

fn framed(im: &ImageRect, framing: PictureFraming, size: Option<PictureSize>) -> Command {
    Command::SetImageFraming {
        path: im.path.clone(),
        at: im.at,
        framing,
        size,
        offset: None,
        story: im.story.clone(),
    }
}

fn content(e: &Engine) -> Vec<u8> {
    engine::snapshot::encode(e.undo.current()).expect("plain data encodes")
}

/// What the page paints of shapes: where each path lies, to a tenth of a point.
#[track_caller]
fn same_page(a: &Engine, b: &Engine, what: &str) {
    let rects = |e: &Engine| -> Vec<kurbo::Rect> {
        painted(&scene(e)).into_iter().map(|(_, r)| r).collect()
    };
    let (a, b) = (rects(a), rects(b));
    assert!(!a.is_empty() && a.len() == b.len(), "{what}: {a:?} {b:?}");
    for (a, b) in a.iter().zip(&b) {
        let near = |a: f64, b: f64| (a - b).abs() < 0.1;
        let same = near(a.x0, b.x0) && near(a.y0, b.y0) && near(a.x1, b.x1) && near(a.y1, b.y1);
        assert!(same, "{what}: {a:?} is not {b:?}");
    }
}

#[test]
fn it_is_turned_wherever_it_stands() {
    for (what, body) in [("arrow", arrow()), ("group", two_shapes())] {
        let read = format_docx::read_docx(&docx(&body))
            .expect("reads")
            .document;
        let blocks: Vec<engine::Block> = read.blocks.iter().take(1).cloned().collect();
        let put = |d: &DocumentTree, path| {
            let at = EnginePos::new(path, 0);
            d.insert_rich_blocks(at, &blocks).0
        };
        for (place, mut e) in every_place_of(&put) {
            let what = format!("{what}, {place}");
            let before = the_picture(&mut e);
            assert!(before.can_turn && before.media_key.is_empty(), "{what}");
            assert_eq!(before.framing, PictureFraming::default(), "{what}");
            let (was, depth) = (content(&e), undo_depth(&e));

            apply(&mut e, turn(&before, 30, true, false));
            let after = the_picture(&mut e);
            assert_eq!(after.rotation_deg, 30.0, "{what}");
            assert!(after.framing.flip_h && !after.framing.flip_v, "{what}");
            let size = |im: &ImageRect| (im.rect.w, im.rect.h);
            assert_eq!(size(&after), size(&before), "{what}: the frame stays");
            let moved = (after.rect.x - before.rect.x, after.rect.y - before.rect.y);
            /* It stands in from the edges of its line by the room its corners
            ask for. Which way that is depends on what grows with the line: a
            footer grows upwards, the right one of two columns to the left. */
            assert!(moved.0 != 0.0 && moved.1 != 0.0, "{what}: {moved:?}");
            assert_eq!(undo_depth(&e), depth + 1, "{what}: one step");
            apply(&mut e, turn(&after, 30 - 360, true, false));
            assert_eq!(undo_depth(&e), depth + 1, "{what}: none for a no-op");

            let turned = content(&e);
            let again = opened(saved(&mut e));
            same_page(&e, &again, &what);
            apply(&mut e, Command::Undo);
            assert!(content(&e) == was, "{what}: undo");
            apply(&mut e, Command::Redo);
            assert!(content(&e) == turned, "{what}: redo");
        }
    }
}

/// A turned object that is resized, by itself and in the step that turns it:
/// what is saved is what the page shows, whatever the angle.
#[test]
fn a_turned_object_is_resized_as_the_page_shows_it() {
    for body in [arrow(), two_shapes()] {
        for degrees in [0, 45, 90, 200] {
            let mut e = opened(docx(&body));
            let im = the_picture(&mut e);
            let depth = undo_depth(&e);
            let framing = PictureFraming {
                rotation: degrees * DEGREE,
                flip_v: true,
                ..PictureFraming::default()
            };
            let size = PictureSize {
                width_emu: INCH,
                height_emu: 2 * INCH,
            };
            apply(&mut e, framed(&im, framing, Some(size)));
            assert_eq!(undo_depth(&e), depth + 1);
            let again = opened(saved(&mut e));
            same_page(&e, &again, &format!("{degrees}"));
            let resize = Command::ResizeImage {
                path: im.path,
                at: im.at,
                width_emu: 3 * INCH,
                height_emu: INCH / 2,
                story: Vec::new(),
            };
            apply(&mut e, resize);
            let again = opened(saved(&mut e));
            same_page(&e, &again, &format!("{degrees}, resized"));
        }
    }
}

/// The members grow with a group that names no space for them.
#[test]
fn the_members_grow_with_their_group() {
    let named = two_shapes();
    let whole = "<a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1828800\" cy=\"914400\"/></a:xfrm>\
                 </wpg:grpSpPr>";
    assert!(named.contains(whole));
    let offset = whole.replace("</a:xfrm>", "<a:chOff x=\"90000\" y=\"0\"/></a:xfrm>");
    for body in [
        named.clone(),
        named.replace(whole, &offset),
        named.replace(whole, "</wpg:grpSpPr>"),
    ] {
        for degrees in [0, 100] {
            let mut e = opened(docx(&body));
            let im = the_picture(&mut e);
            let framing = PictureFraming {
                rotation: degrees * DEGREE,
                ..PictureFraming::default()
            };
            let size = PictureSize {
                width_emu: 4 * INCH,
                height_emu: INCH / 2,
            };
            let before = painted(&scene(&e));
            apply(&mut e, framed(&im, framing, Some(size)));
            let after = painted(&scene(&e));
            assert!(degrees != 0 || after[0].1.width() > 1.5 * before[0].1.width());
            let again = opened(saved(&mut e));
            same_page(&e, &again, &format!("{degrees}"));
        }
    }
}

/// A group whose turn is taken back stands where it stood.
#[test]
fn turned_back_it_is_what_it_was() {
    let mut e = opened(docx(&two_shapes()));
    let still = opened(docx(&two_shapes()));
    let im = the_picture(&mut e);
    for (degrees, h, v) in [(17, true, false), (290, true, true), (0, false, false)] {
        apply(&mut e, turn(&im, degrees, h, v));
    }
    same_page(&e, &still, "back");
    assert_eq!(the_picture(&mut e).framing, PictureFraming::default());
}

#[track_caller]
fn refused(e: &mut Engine, cmd: Command) {
    let (was, depth) = (content(e), undo_depth(e));
    let evt = send(e, cmd);
    let Event::Error {
        kind: Some(ErrorKind::NoSuchTarget),
        ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    assert!(content(e) == was && undo_depth(e) == depth);
}

/// A text box waits for its text (#166); a chart, a drawing canvas and another
/// program's drawing are only resized. Each says so in its rect, refuses the
/// turn and takes the framing it says it has together with a new size.
#[test]
fn what_stays_upright_says_so() {
    let story = "<wps:txbx><w:txbxContent><w:p><w:r><w:t>words</w:t></w:r></w:p></w:txbxContent>\
                 </wps:txbx>";
    let place = "<a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"900000\" cy=\"900000\"/></a:xfrm>";
    let canvas = format!(
        "<wpc:wpc><wpc:bg/><wpc:whole/>{}</wpc:wpc>",
        shape(place, "ellipse", "")
    );
    let locked = format!(
        "{}</lc:lockedCanvas>",
        group("<lc:lockedCanvas xmlns:lc=\"lc\"><a:grpSpPr>").replace("wpg:grpSpPr", "a:grpSpPr")
    );
    for (what, bytes) in [
        ("text box", docx(&inline(&shape("", "rect", story)))),
        ("canvas", docx(&inline(&canvas))),
        ("locked canvas", docx(&inline(&locked))),
        ("chart", charts_docx()),
    ] {
        let mut e = opened(bytes);
        let Event::ImageRects { images } = apply(&mut e, Command::GetImageRects) else {
            panic!("rects");
        };
        let im = images.first().expect(what).clone();
        assert_eq!(im.text_box, what == "text box");
        assert!(!im.can_turn, "{what}");
        assert_eq!(im.framing, PictureFraming::default(), "{what}");
        refused(&mut e, turn(&im, 90, false, false));
        refused(&mut e, turn(&im, 0, true, false));
        let depth = undo_depth(&e);
        let size = PictureSize {
            width_emu: im.width_emu / 2,
            height_emu: im.height_emu,
        };
        apply(&mut e, framed(&im, im.framing, Some(size)));
        assert_eq!(undo_depth(&e), depth + 1, "{what}: a size it takes");
    }
}

/// A shape has nothing to crop.
#[test]
fn only_a_picture_is_cropped() {
    let mut e = opened(docx(&arrow()));
    let im = the_picture(&mut e);
    let crop = PictureFraming {
        crop_left: 10_000,
        rotation: 90 * DEGREE,
        ..PictureFraming::default()
    };
    refused(&mut e, framed(&im, crop, None));
}

/// The journal's entry turns it in an engine that laid nothing out.
#[test]
fn a_recovery_turns_it_again() {
    for body in [arrow(), two_shapes()] {
        let open = open_docx(docx(&body));
        let mut live = tests::test_engine_with_doc(text_doc());
        apply(&mut live, open.clone());
        let cmd = turn(&the_picture(&mut live), 75, true, true);
        apply(&mut live, cmd.clone());
        let recover = Command::Recover {
            snapshot: Vec::new(),
            log_tail: vec![open, live.journal_entry_for(&cmd, true)],
            renderer_downgrade: None,
            package: None,
        };
        let mut cold = tests::test_engine_with_doc(text_doc());
        apply(&mut cold, recover);
        assert!(content(&cold) == content(&live));
        assert_eq!(the_picture(&mut live).rotation_deg, 75.0);
    }
}

/// Copied, a turned group is pasted turned.
#[test]
fn it_is_copied_as_it_is_turned() {
    let mut e = opened(docx(&two_shapes()));
    let im = the_picture(&mut e);
    apply(&mut e, turn(&im, 40, false, true));
    let select = Command::SelectObject {
        path: im.path.clone(),
        at: im.at,
        story_area: None,
        story_rid: String::new(),
    };
    apply(&mut e, select);
    let copy = Command::GetSelectionAsClipboard {
        include_docx: Some(false),
    };
    let Event::ClipboardPayload { html, .. } = apply(&mut e, copy) else {
        panic!("a payload");
    };
    let mut to = tests::test_engine_with_doc(text_doc());
    apply(
        &mut to,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    let pasted = the_picture(&mut to);
    assert!(pasted.can_turn);
    assert_eq!(pasted.rotation_deg, 40.0);
    assert!(pasted.framing.flip_v && !pasted.framing.flip_h);
}
