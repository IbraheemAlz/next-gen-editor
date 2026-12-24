//! Issue #137 - Word's Wrap Text menu from both sides: a picture leaves the
//! line of text and stays where it stands on the page, and a floating one goes
//! back into the line at its anchor. One undo step each, wherever a picture
//! can float, saved, reopened and replayed after a crash the same.

use super::picture_command_tests::{
    apply, every_place, send, text_doc, the_picture, undo_depth, with_object, with_picture,
};
use super::*;
use bridge::{ErrorKind, HeaderFooterArea, ImageRect, ImageWrapMode as Mode};
use format_docx::test_fixtures as fx;

const FLOATING: [Mode; 6] = [
    Mode::Square,
    Mode::Tight,
    Mode::Through,
    Mode::TopAndBottom,
    Mode::BehindText,
    Mode::InFrontOfText,
];

fn wrap(im: &ImageRect, wrap: Mode) -> Command {
    Command::SetImageWrap {
        path: im.path.clone(),
        at: im.at,
        wrap,
        story: im.story.clone(),
        place: None,
    }
}

pub(super) fn open_docx(bytes: Vec<u8>) -> Command {
    Command::OpenDocument {
        bytes,
        format: DocFormat::Docx,
        name: None,
        password: None,
        defaults: None,
        limits: None,
    }
}

fn opened(bytes: Vec<u8>) -> Engine {
    let mut e = tests::test_engine_with_doc(text_doc());
    apply(&mut e, open_docx(bytes));
    e
}

pub(super) fn saved(e: &mut Engine) -> Vec<u8> {
    let save = Command::SaveDocument {
        format: DocFormat::Docx,
    };
    match apply(e, save) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    }
}

fn pictures(e: &mut Engine) -> Vec<ImageRect> {
    match apply(e, Command::GetImageRects) {
        Event::ImageRects { images } => images,
        other => panic!("{other:?}"),
    }
}

/// The whole document, to be compared.
fn content(e: &Engine) -> Vec<u8> {
    engine::snapshot::encode(e.undo.current()).expect("plain data encodes")
}

#[track_caller]
pub(super) fn same_place(a: &ImageRect, b: &ImageRect, what: &str) {
    let pairs = [
        (a.rect.x, b.rect.x),
        (a.rect.y, b.rect.y),
        (a.rect.w, b.rect.w),
        (a.rect.h, b.rect.h),
    ];
    assert!(
        pairs.iter().all(|(a, b)| (a - b).abs() < 0.05),
        "{what}: {:?} is not {:?}",
        a.rect,
        b.rect
    );
}

/// The body with one table cell holding a picture, as a header.
fn picture_in_a_header_table() -> Engine {
    let mut e = tests::test_engine_with_doc(text_doc());
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    };
    apply(&mut e, enter);
    let at = e.selection.as_ref().expect("a caret").caret.clone();
    let cell = EngineBlockPath::top(1)
        .push(EnginePathStep::Cell { row: 0, col: 1 })
        .push(EnginePathStep::Block(0));
    e.story_mutate_changed(
        |d| {
            let table = d.insert_table(EngineBlockPath::top(1), 1, 2);
            Some(with_picture(&table, cell))
        },
        at,
        true,
    );
    e
}

#[test]
fn a_picture_leaves_the_line_and_stays_where_it_stands() {
    let mut places = every_place();
    places.push(("header table".into(), picture_in_a_header_table()));
    let mut refused = Vec::new();
    for (place, mut e) in places {
        let before = the_picture(&mut e);
        assert_eq!((before.floating, before.wrap), (false, None), "{place}");
        let doc = content(&e);
        let depth = undo_depth(&e);
        if !before.can_float {
            for mode in FLOATING {
                let evt = send(&mut e, wrap(&before, mode));
                let kind = Some(ErrorKind::UnsupportedHere);
                assert!(
                    matches!(&evt, Event::Error { kind: k, .. } if *k == kind),
                    "{place}: {evt:?}"
                );
            }
            assert_eq!(undo_depth(&e), depth, "{place}");
            assert_eq!(content(&e), doc, "{place}");
            refused.push(place);
            continue;
        }
        for mode in FLOATING {
            let what = format!("{place}, {mode:?}");
            apply(&mut e, wrap(&before, mode));
            let after = the_picture(&mut e);
            assert_eq!((after.floating, after.wrap), (true, Some(mode)), "{what}");
            assert!(after.can_float, "{what}");
            assert_eq!((&after.path, after.at), (&before.path, before.at), "{what}");
            if (place.as_str(), mode) == ("Footer", Mode::TopAndBottom) {
                /* Issue #138 - the words that stood beside it go below it, and
                a footer keeps its bottom. */
                let up = before.rect.y - after.rect.y;
                assert!((20.0..50.0).contains(&up), "{what}: {up} px up");
            } else {
                same_place(&after, &before, &what);
            }
            assert_eq!(undo_depth(&e), depth + 1, "{what}: one step");
            apply(&mut e, wrap(&after, mode));
            assert_eq!(undo_depth(&e), depth + 1, "{what}: no step for a no-op");
            /* Back into the line: where its anchor stands. */
            apply(&mut e, wrap(&after, Mode::Inline));
            let back = the_picture(&mut e);
            assert_eq!((back.floating, back.wrap), (false, None), "{what}");
            assert_eq!(back.rect, before.rect, "{what}: back in the line");
            assert_eq!(undo_depth(&e), depth + 2, "{what}");
            apply(&mut e, Command::Undo);
            same_place(&the_picture(&mut e), &after, &format!("{what}: undo"));
            apply(&mut e, Command::Undo);
            assert!(content(&e) == doc, "{what}: undo is exact");
            assert_eq!(the_picture(&mut e).rect, before.rect, "{what}: undo");
        }
    }
    /* A note has no page of its own to float on (Word offers nothing there
    either). */
    assert_eq!(refused, ["Footnote", "Endnote"]);
}

/// In the middle of a line, from right to left, indented, in the second
/// column, under a border: the place is measured from the frame a floating
/// object has there.
#[test]
fn the_place_is_measured_where_the_picture_stands() {
    let run = |t: &str| format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>");
    let para = |ppr: &str| format!("<w:p><w:pPr>{ppr}</w:pPr>{}</w:p>", run("before and after"));
    let words = "words ".repeat(60);
    let border = "<w:top w:val=\"single\" w:sz=\"24\" w:space=\"8\" w:color=\"000000\"/>";
    for (what, body, block) in [
        ("mid line", para(""), 0),
        ("right to left", para("<w:bidi/>"), 0),
        (
            "indented",
            para("<w:ind w:left=\"1440\" w:hanging=\"360\"/>"),
            0,
        ),
        (
            "under a border",
            para(&format!("<w:pBdr>{border}</w:pBdr>")),
            0,
        ),
        (
            "second column",
            format!(
                "<w:p>{}</w:p><w:p><w:r><w:br w:type=\"column\"/></w:r></w:p>{}\
                 <w:sectPr><w:cols w:num=\"2\" w:space=\"720\"/></w:sectPr>",
                run(&words),
                para("")
            ),
            2,
        ),
    ] {
        let mut e = opened(fx::docx_with_body(&body));
        let picture = engine::ImageBlob {
            content_type: "image/png".into(),
            data: format_pdf::test_images::png_rgba(2, 2, &[200; 16]).into(),
        };
        let at = EnginePos::new(EngineBlockPath::top(block), 7);
        let doc = e.undo.current();
        let doc = doc.insert_inline_image_at(at, picture, 914_400, 457_200);
        e.undo.push(doc);
        let before = the_picture(&mut e);
        for mode in [Mode::InFrontOfText, Mode::Square] {
            apply(&mut e, wrap(&before, mode));
            let after = the_picture(&mut e);
            same_place(&after, &before, &format!("{what}, {mode:?}"));
            assert!(
                (after.frame_x - before.frame_x).abs() < 0.05,
                "{what}: the column"
            );
            apply(&mut e, Command::Undo);
        }
    }
}

/// Where it stands is asked of the page the user sees: a review view leaves
/// out a paragraph above it that is deleted, and the picture's own paragraph
/// closes up.
#[test]
fn in_a_review_view_it_stays_where_that_view_shows_it() {
    let doc = with_picture(&text_doc(), EngineBlockPath::top(1));
    let mut e = tests::test_engine_with_doc(doc);
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    let range = BridgeLogicalRange {
        start: bpos_top(0, 0),
        end: bpos_top(1, 0),
    };
    apply(&mut e, Command::DeleteRange { range });
    let marked = the_picture(&mut e);
    let view = bridge::MarkupView::NoMarkup;
    apply(&mut e, Command::SetMarkupView { view });
    let before = the_picture(&mut e);
    assert!(
        before.rect.y < marked.rect.y - 5.0,
        "the view leaves \"one\" out"
    );
    apply(&mut e, wrap(&before, Mode::Square));
    let after = the_picture(&mut e);
    assert!(after.floating);
    same_place(&after, &before, "lifted");
    apply(&mut e, wrap(&after, Mode::Inline));
    same_place(&the_picture(&mut e), &before, "back");
}

/// It comes to lie in front of what floats there already, with Word's
/// distances, and what it says about itself goes along both ways.
#[test]
fn a_lifted_picture_lies_in_front_and_keeps_its_description() {
    let doc = with_picture(&text_doc(), EngineBlockPath::top(0));
    let doc = with_picture(&doc, EngineBlockPath::top(2));
    let doc = with_object(&doc, 2, |io| {
        io.anchor = Some(Box::new(engine::FloatAnchor {
            relative_height: 251_700_000,
            ..Default::default()
        }));
    });
    let mut e = tests::test_engine_with_doc(doc);
    let im = pictures(&mut e).remove(0);
    apply(
        &mut e,
        Command::SetImageAltText {
            path: im.path.clone(),
            at: im.at,
            text: "a cat".into(),
            decorative: false,
            story: Vec::new(),
        },
    );
    let object = |e: &Engine| {
        let p = e.undo.current().paragraph_at_path(&EngineBlockPath::top(0));
        p.expect("p").inline_objects[0].clone()
    };
    apply(&mut e, wrap(&im, Mode::Square));
    let io = object(&e);
    let a = io.anchor.as_deref().expect("floating");
    assert!(a.relative_height > 251_700_000, "{a:?}");
    assert_eq!((a.dist_left_emu, a.dist_right_emu), (114_300, 114_300));
    assert_eq!((a.dist_top_emu, a.dist_bottom_emu), (0, 0));
    assert_eq!(io.alt_text().expect("a picture").text, "a cat");
    apply(&mut e, wrap(&im, Mode::Inline));
    assert_eq!(object(&e).alt_text().expect("a picture").text, "a cat");
    let xml = saved(&mut e);
    let mut again = opened(xml);
    assert_eq!(object(&again).alt_text().expect("a picture").text, "a cat");
    assert!(!pictures(&mut again)[0].floating);
}

/// Every body paragraph's first object that `is` picks, one after the other
/// made floating, saved and opened again: it stands where it stood.
fn check_saved(docx: &[u8], is: impl Fn(&engine::InlineObject) -> bool, what: &str) {
    let mut found = Vec::new();
    for (i, b) in opened(docx.to_vec())
        .undo
        .current()
        .blocks
        .iter()
        .enumerate()
    {
        let mut objects = b.as_paragraph().into_iter().flat_map(|p| &p.inline_objects);
        found.extend(objects.find(|io| is(io)).map(|io| (i as u32, io.at)));
    }
    assert!(!found.is_empty(), "{what}: none in the line");
    for (block, at) in found {
        let what = format!("{what} in block {block}");
        let shown = |e: &mut Engine| {
            let here = BridgeBlockPath::top(block);
            let mut all = pictures(e).into_iter();
            all.find(|im| im.path == here && im.at == at)
                .unwrap_or_else(|| panic!("{what} is listed"))
        };
        let mut e = opened(docx.to_vec());
        let before = shown(&mut e);
        assert!(!before.floating && before.can_float, "{what}: {before:?}");
        apply(&mut e, wrap(&before, Mode::Square));
        let live = shown(&mut e);
        same_place(&live, &before, &what);
        let mut again = opened(saved(&mut e));
        let read = shown(&mut again);
        assert_eq!((read.floating, read.wrap), (true, live.wrap), "{what}");
        same_place(&read, &live, &format!("{what}, saved and opened"));
        /* And back, from the saved file. */
        apply(&mut again, wrap(&read, Mode::Inline));
        let back = shown(&mut opened(saved(&mut again)));
        assert!(!back.floating, "{what}: back in the line");
        same_place(&back, &before, &format!("{what}, back in the line"));
    }
}

#[test]
fn it_is_saved_for_a_picture_a_shape_and_a_chart() {
    let picture = |io: &engine::InlineObject| io.drawing.is_none() && io.anchor.is_none();
    check_saved(&fx::framed_pictures_docx(), picture, "a picture");
    /* The ovals of the file are VML (issue #941). */
    let shape = |io: &engine::InlineObject| {
        let is = matches!(io.kind, engine::InlineKind::Image { .. }) && io.drawing.is_some();
        is && io.anchor.is_none()
    };
    check_saved(&fx::shapes_docx(), shape, "a shape");
    check_saved(
        &fx::charts_docx(),
        |io| io.kind.chart_part().is_some() && io.anchor.is_none(),
        "a chart",
    );
}

/// A replay has no layout to measure in: the journal says where the picture
/// stood.
#[test]
fn a_recovery_puts_it_in_the_same_place() {
    let open = open_docx(fx::framed_pictures_docx());
    let mut live = tests::test_engine_with_doc(text_doc());
    apply(&mut live, open.clone());
    let im = pictures(&mut live).remove(0);
    let mut tail = vec![open];
    let edit = wrap(&im, Mode::Tight);
    apply(&mut live, edit.clone());
    let entry = live.journal_entry_for(&edit, true);
    assert!(
        matches!(&entry, Command::SetImageWrap { place: Some(p), .. } if p.v_emu.is_some()),
        "{entry:?}"
    );
    tail.push(entry);
    let mut cold = tests::test_engine_with_doc(text_doc());
    let evt = apply(
        &mut cold,
        Command::Recover {
            snapshot: Vec::new(),
            log_tail: tail,
            renderer_downgrade: None,
            package: None,
        },
    );
    assert!(
        matches!(
            evt,
            Event::Recovered {
                applied_commands: 2,
                layout_dependent_commands: 0,
                skipped_commands: 0,
                ..
            }
        ),
        "{evt:?}"
    );
    let objects = |e: &Engine| {
        let doc = e.undo.current();
        let p = doc.paragraph_at_path(&bridge_to_engine_path(im.path.clone()));
        p.expect("p").inline_objects.clone()
    };
    assert_eq!(objects(&cold), objects(&live));
}

/// A horizontal line is no picture that floats, and there is nothing to wrap
/// where no picture stands.
#[test]
fn what_cannot_float_is_refused() {
    let doc = text_doc();
    let mut e = tests::test_engine_with_doc(with_picture(&doc, EngineBlockPath::top(1)));
    let im = the_picture(&mut e);
    let gone = ImageRect {
        at: im.at + 1,
        ..im.clone()
    };
    let evt = send(&mut e, wrap(&gone, Mode::Square));
    assert!(
        matches!(
            &evt,
            Event::Error {
                kind: Some(ErrorKind::NoSuchTarget),
                ..
            }
        ),
        "{evt:?}"
    );
    apply(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(2, 5),
                end: bpos_top(2, 5),
            },
            caret: bpos_top(2, 5),
        },
    );
    apply(&mut e, Command::InsertHorizontalLine);
    let line = pictures(&mut e)
        .into_iter()
        .find(|im| im.line)
        .expect("a line");
    assert!(!line.can_float);
    let evt = send(&mut e, wrap(&line, Mode::Square));
    assert!(
        matches!(
            &evt,
            Event::Error {
                kind: Some(ErrorKind::UnsupportedHere),
                ..
            }
        ),
        "{evt:?}"
    );
}
