//! Issue #1304 - `Command::SetShapeLook`: fill, outline, the margins around the
//! text and (#1254) "Resize shape to fit text" are one undo step each, in every
//! place a text box stands, on the page at once, in the file, and the same
//! after it is opened again or replayed.

use super::own_formatting_tests::part;
use super::picture_command_tests::send;
use super::picture_wrap_tests::saved;
use super::shape_tests::scene;
use super::story_tab_tests::engine_with;
use super::text_box_object_tests::{content, depth, go, objects, ok, opened, places, select};
use super::*;
use bridge::{
    Color, ErrorKind, ImageRect, ShapeDash, ShapeInsets, ShapeLook, ShapeLookPatch, ShapePaint,
    TextBoxFit, ThemeColor, ThemeSlot,
};
use format_docx::test_fixtures;
use render::scene::DisplayCmd;

const RED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

fn color(color: Color) -> Option<ShapePaint> {
    Some(ShapePaint::Color { color })
}

fn look(im: &ImageRect, look: ShapeLookPatch) -> Command {
    Command::SetShapeLook {
        path: im.path.clone(),
        at: im.at,
        look,
        story: im.story.clone(),
    }
}

/// The object `im` as it is listed now.
fn now(e: &mut Engine, im: &ImageRect) -> ImageRect {
    let same = |now: &ImageRect| (&now.path, now.at, &now.story) == (&im.path, im.at, &im.story);
    let found = objects(e).into_iter().find(same);
    found.expect("it is still listed")
}

fn shown(e: &mut Engine, im: &ImageRect) -> ShapeLook {
    now(e, im).look.expect("one shape")
}

/// Whether anything on the page is filled with `c`.
fn painted_with(e: &Engine, c: [u8; 4]) -> bool {
    scene(e).iter().any(|cmd| match cmd {
        DisplayCmd::DrawPath { item, .. } => {
            item.visible_fill().and_then(|f| f.as_solid()) == Some(c)
        }
        DisplayCmd::FillRect { paint, .. } => paint.solid_rgba8() == Some(c),
        _ => false,
    })
}

/// A change, and what the look must say after it.
type Step = (ShapeLookPatch, fn(&ShapeLook) -> bool);

/// Every change of a box, one after the other.
fn changes() -> Vec<Step> {
    let insets = ShapeInsets {
        left_emu: 180_000,
        top_emu: 0,
        right_emu: 36_000,
        bottom_emu: 90_000,
    };
    vec![
        (
            ShapeLookPatch {
                fill: color(RED),
                ..Default::default()
            },
            |l| l.filled && l.fill == Some(RED) && l.outlined,
        ),
        (
            ShapeLookPatch {
                outline: color(RED),
                outline_width_emu: Some(28_575),
                outline_dash: Some(ShapeDash::Dash),
                ..Default::default()
            },
            |l| {
                l.outline == Some(RED)
                    && l.outline_width_emu == 28_575
                    && l.outline_dash == Some(ShapeDash::Dash)
            },
        ),
        (
            ShapeLookPatch {
                insets: Some(insets),
                ..Default::default()
            },
            |l| {
                l.insets
                    .is_some_and(|i| i.left_emu == 180_000 && i.top_emu == 0)
            },
        ),
        (
            ShapeLookPatch {
                fit: Some(TextBoxFit::ToText),
                ..Default::default()
            },
            |l| l.fits_text == Some(true) && l.fill == Some(RED),
        ),
        (
            ShapeLookPatch {
                fit: Some(TextBoxFit::Fixed {
                    height_emu: 685_800,
                }),
                ..Default::default()
            },
            |l| l.fits_text == Some(false),
        ),
        (
            ShapeLookPatch {
                fill: Some(ShapePaint::None),
                outline: Some(ShapePaint::None),
                ..Default::default()
            },
            |l| !l.filled && !l.outlined && l.fill.is_none() && l.outline.is_none(),
        ),
    ]
}

#[test]
fn every_change_of_a_box_is_one_step_wherever_it_stands() {
    for (place, mut e, im) in places() {
        ok(&mut e, select(&im));
        let first = shown(&mut e, &im);
        assert!(first.can_fill && first.filled && first.outlined, "{place}");
        assert_eq!(first.outline_width_emu, 9_525, "{place}");
        assert_eq!(first.fits_text, Some(false), "{place}");
        let doc = content(&e);
        let steps = depth(&e);
        for (i, (patch, holds)) in changes().into_iter().enumerate() {
            let what = format!("{place}, {patch:?}");
            ok(&mut e, look(&im, patch));
            let there = shown(&mut e, &im);
            assert!(holds(&there), "{what}: {there:?}");
            assert_eq!(depth(&e), steps + 1 + i as u32, "{what}: one step");
            ok(&mut e, look(&im, patch));
            assert_eq!(depth(&e), steps + 1 + i as u32, "{what}: none twice");
            assert!(e.object_is_selected(), "{what}: it stays selected");
            if patch.fill == color(RED) {
                assert!(painted_with(&e, [255, 0, 0, 255]), "{what}: on the page");
            }
            /* The file says it, and it opens the same. */
            let mut back = opened(saved(&mut e));
            let there_too = go(&mut back, place);
            assert_eq!(there_too.look, Some(there), "{what}");
            let fixed = now(&mut e, &im);
            assert_eq!(there_too.height_emu, fixed.height_emu, "{what}");
        }
        assert_eq!(now(&mut e, &im).height_emu, 685_800, "{place}");
        for _ in changes() {
            ok(&mut e, Command::Undo);
        }
        assert!(content(&e) == doc, "{place}: undo is exact");
    }
}

/// A box that fits its text is as high as its text; fixed again it keeps the
/// height it is seen with.
#[test]
fn a_box_that_fits_its_text_is_as_high_as_it_is_shown() {
    for (place, mut e, im) in places() {
        let fit = |fit| ShapeLookPatch {
            fit: Some(fit),
            ..Default::default()
        };
        ok(&mut e, look(&im, fit(TextBoxFit::ToText)));
        let fitted = now(&mut e, &im);
        assert_ne!(fitted.height_emu, 914_400, "{place}");
        let height_emu = fitted.height_emu;
        ok(&mut e, look(&im, fit(TextBoxFit::Fixed { height_emu })));
        let fixed = now(&mut e, &im);
        assert_eq!(fixed.height_emu, height_emu, "{place}");
        assert!((fixed.rect.h - fitted.rect.h).abs() < 0.5, "{place}");
        assert_eq!(fixed.look.unwrap().fits_text, Some(false), "{place}");

        /* Dragged after its look was changed: the file has both. */
        let drag = Command::MoveImage {
            path: im.path.clone(),
            at: im.at,
            offset_h_emu: 360_000,
            offset_v_emu: 540_000,
            story: im.story.clone(),
        };
        ok(&mut e, drag);
        let dragged = now(&mut e, &im);
        assert_ne!(dragged.rect, fixed.rect, "{place}");
        let mut back = opened(saved(&mut e));
        assert_eq!(go(&mut back, place).rect, dragged.rect, "{place}: saved");
    }
}

/// An ellipse and a line read from a file, with a theme beside them.
fn shapes() -> Vec<u8> {
    const NS: &str = "xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
        xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
        xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"";
    let shape = |id: u32, c: &str, preset: &str| {
        format!(
            "<w:r><w:drawing><wp:inline {NS}><wp:extent cx=\"1800000\" cy=\"900000\"/>\
             <wp:docPr id=\"{id}\" name=\"Shape {id}\"/><a:graphic><a:graphicData \
             uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp>{c}\
             <wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1800000\" cy=\"900000\"/></a:xfrm>\
             <a:prstGeom prst=\"{preset}\"><a:avLst/></a:prstGeom><a:ln w=\"12700\"><a:solidFill>\
             <a:srgbClr val=\"123456\"/></a:solidFill></a:ln></wps:spPr><wps:bodyPr/></wps:wsp>\
             </a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
        )
    };
    let part = format!(
        "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>\
         <w:p>{}</w:p><w:p>{}</w:p><w:sectPr/></w:body></w:document>",
        shape(1, "<wps:cNvSpPr/>", "ellipse"),
        shape(2, "<wps:cNvCnPr/>", "line"),
    );
    let theme = "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"T\">\
        <a:themeElements><a:clrScheme name=\"T\">\
        <a:dk1><a:srgbClr val=\"000000\"/></a:dk1><a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1>\
        <a:dk2><a:srgbClr val=\"0E2841\"/></a:dk2><a:lt2><a:srgbClr val=\"E8E8E8\"/></a:lt2>\
        <a:accent1><a:srgbClr val=\"156082\"/></a:accent1><a:accent2><a:srgbClr val=\"E97132\"/></a:accent2>\
        <a:accent3><a:srgbClr val=\"196B24\"/></a:accent3><a:accent4><a:srgbClr val=\"0F9ED5\"/></a:accent4>\
        <a:accent5><a:srgbClr val=\"A02B93\"/></a:accent5><a:accent6><a:srgbClr val=\"4EA72E\"/></a:accent6>\
        <a:hlink><a:srgbClr val=\"467886\"/></a:hlink><a:folHlink><a:srgbClr val=\"96607D\"/></a:folHlink>\
        </a:clrScheme></a:themeElements></a:theme>";
    let plain = test_fixtures::package_with_document_xml(&part, &[]);
    test_fixtures::with_theme_parts(&plain, theme, None)
}

fn body(e: &mut Engine) -> String {
    part(&saved(e), "word/document.xml")
}

/// A shape that holds no text is filled like a box, and the file names the
/// theme's colour; nothing else of the part is new.
#[test]
fn a_shape_of_a_file_takes_a_colour_of_the_theme() {
    let mut e = opened(shapes());
    let before = body(&mut e);
    let all = objects(&mut e);
    let ellipse = &all[0];
    let first = ellipse.look.expect("a shape");
    assert!(first.can_fill && !first.filled && first.outlined);
    assert_eq!((first.insets, first.fits_text), (None, None));
    let accent = ShapePaint::Theme {
        theme: ThemeColor {
            slot: ThemeSlot::Accent2,
            shade: 0,
        },
    };
    let fill = ShapeLookPatch {
        fill: Some(accent),
        ..Default::default()
    };
    ok(&mut e, look(ellipse, fill));
    assert!(painted_with(&e, [0xE9, 0x71, 0x32, 255]));
    let after = body(&mut e);
    let paint = "<a:solidFill><a:schemeClr val=\"accent2\"/></a:solidFill>";
    assert_eq!(after.replacen(paint, "", 1), before);
    assert_eq!(after.len(), before.len() + paint.len());
}

/// What cannot be is said, and nothing has changed.
#[test]
fn a_line_has_no_area_and_a_length_has_bounds() {
    let mut e = opened(shapes());
    let line = objects(&mut e)[1].clone();
    let there = line.look.expect("a line is one shape");
    assert!(!there.can_fill && there.outlined);
    let doc = content(&e);
    let steps = depth(&e);
    let refused = |e: &mut Engine, cmd: Command| match send(e, cmd) {
        Event::Error { kind, message, .. } => (kind.expect("a kind"), message),
        other => panic!("{other:?}"),
    };
    let fill = ShapeLookPatch {
        fill: color(RED),
        ..Default::default()
    };
    let (kind, why) = refused(&mut e, look(&line, fill));
    assert_eq!(kind, ErrorKind::UnsupportedHere, "{why}");
    for width in [0, -1, i64::MAX, i64::MIN] {
        let patch = ShapeLookPatch {
            outline_width_emu: Some(width),
            ..Default::default()
        };
        assert_eq!(refused(&mut e, look(&line, patch)).0, ErrorKind::OutOfRange);
    }
    let mut nowhere = line.clone();
    nowhere.at = 40;
    let (kind, _) = refused(&mut e, look(&nowhere, fill));
    assert_eq!(kind, ErrorKind::NoSuchTarget);
    assert!(content(&e) == doc && depth(&e) == steps);
    /* It takes an outline. */
    let outline = ShapeLookPatch {
        outline: color(RED),
        outline_dash: Some(ShapeDash::LongDashDotDot),
        ..Default::default()
    };
    ok(&mut e, look(&line, outline));
    let there = shown(&mut e, &line);
    assert_eq!(there.outline, Some(RED));
    assert_eq!(there.outline_dash, Some(ShapeDash::LongDashDotDot));
}

/// The event log replays the command as it was sent.
#[test]
fn a_recovery_paints_the_same() {
    for (place, mut live, im) in places() {
        let snapshot = live.snapshot_bytes().expect("a snapshot");
        let mut log_tail = Vec::new();
        for (patch, _) in changes() {
            let cmd = look(&im, patch);
            ok(&mut live, cmd.clone());
            log_tail.push(live.journal_entry_for(&cmd, true));
        }
        let mut back = engine_with(DocumentTree::from_text("stale"));
        let recover = Command::Recover {
            snapshot,
            log_tail,
            renderer_downgrade: None,
            package: None,
        };
        ok(&mut back, recover);
        assert!(content(&back) == content(&live), "{place}");
        assert_eq!(depth(&back), depth(&live), "{place}");
    }
}
