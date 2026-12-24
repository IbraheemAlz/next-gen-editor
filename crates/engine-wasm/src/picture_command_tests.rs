//! Issue #853 - `Command::SetImageFraming` and `Command::GetPictureDetails`:
//! crop, turn, mirror, size and place of one picture as ONE undo step, in
//! every place a picture can stand (body, table cell, nested table, header,
//! footnote, endnote, text box), addressed as `GetImageRects` lists it.

use super::*;
use bridge::{HeaderFooterArea as Area, PictureFraming, PictureOffset, PictureSize};
use engine::{ImageCrop, ImageFraming};

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

pub(crate) fn send(e: &mut Engine, cmd: Command) -> Event {
    block_on(e.apply(cmd))
}

pub(crate) fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = send(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn blob() -> engine::ImageBlob {
    engine::ImageBlob {
        content_type: "image/png".into(),
        data: format_pdf::test_images::png_rgba(2, 2, &[200; 16]).into(),
    }
}

/// 2 in x 1 in.
const EXTENT: (i64, i64) = (1_828_800, 914_400);

pub(crate) fn with_picture(doc: &DocumentTree, path: EngineBlockPath) -> DocumentTree {
    doc.insert_inline_image_at(EnginePos::new(path, 0), blob(), EXTENT.0, EXTENT.1)
}

/// `doc` with the picture at the start of its body block `block` changed.
pub(crate) fn with_object(
    doc: &DocumentTree,
    block: usize,
    change: impl FnOnce(&mut engine::InlineObject),
) -> DocumentTree {
    let mut doc = doc.clone();
    let p = doc.blocks[block].as_paragraph_mut().expect("paragraph");
    change(&mut p.inline_objects[0]);
    doc
}

/// The first cell of row 0 that has text in front of it: column 1.
fn in_cell(table: EngineBlockPath, block: u32) -> EngineBlockPath {
    table
        .push(EnginePathStep::Cell { row: 0, col: 1 })
        .push(EnginePathStep::Block(block))
}

pub(crate) fn text_doc() -> DocumentTree {
    DocumentTree::from_paragraphs(["one".to_string(), "two".to_string(), "three".to_string()])
}

/// The one picture `GetImageRects` lists.
pub(crate) fn the_picture(e: &mut Engine) -> bridge::ImageRect {
    let Event::ImageRects { mut images } = apply(e, Command::GetImageRects) else {
        panic!("rects");
    };
    /* The text box it may stand in is listed as well (#167). */
    images.retain(|im| !im.text_box);
    assert_eq!(images.len(), 1, "{images:?}");
    images.into_iter().next().expect("one")
}

fn framing_command(im: &bridge::ImageRect, framing: PictureFraming) -> Command {
    Command::SetImageFraming {
        path: im.path.clone(),
        at: im.at,
        framing,
        size: None,
        offset: None,
        story: im.story.clone(),
    }
}

pub(crate) fn undo_depth(e: &Engine) -> u32 {
    e.undo.depth()
}

const QUARTER: i32 = 90 * 60_000;

fn cropped_and_turned() -> PictureFraming {
    PictureFraming {
        crop_left: 25_000,
        crop_bottom: 10_000,
        rotation: QUARTER,
        flip_h: true,
        ..PictureFraming::default()
    }
}

/// An engine per place a picture can stand, holding one picture there
/// ([`EXTENT`]) and showing it: the body, a table cell, a table in a cell, a
/// header, a footer, both kinds of note, a text box.
pub(crate) fn every_place() -> Vec<(String, Engine)> {
    every_place_of(&with_picture)
}

/// [`every_place`] with what `put` puts at the start of a paragraph.
pub(crate) fn every_place_of(
    put: &dyn Fn(&DocumentTree, EngineBlockPath) -> DocumentTree,
) -> Vec<(String, Engine)> {
    let table = text_doc().insert_table(EngineBlockPath::top(1), 2, 2);
    let cell = in_cell(EngineBlockPath::top(1), 0);
    let nested = table.insert_table(cell.clone(), 1, 2);
    let nested_cell = (0..2)
        .map(|block| in_cell(EngineBlockPath::top(1), block))
        .find(|p| nested.table_at_path(p).is_some())
        .map(|p| in_cell(p, 0))
        .expect("a table in the cell");
    let mut out = Vec::new();
    for (place, path, doc) in [
        ("body", EngineBlockPath::top(1), text_doc()),
        ("cell", cell, table),
        ("nested cell", nested_cell, nested),
    ] {
        assert!(doc.paragraph_at_path(&path).is_some(), "{place}: {path:?}");
        let e = tests::test_engine_with_doc(put(&doc, path));
        out.push((place.to_string(), e));
    }
    /* The stories. */
    for area in [
        Area::Header,
        Area::Footer,
        Area::Footnote,
        Area::Endnote,
        Area::TextBox,
    ] {
        let mut e = tests::test_engine_with_doc(text_doc());
        let at = bpos_top(1, 2);
        let enter = match area {
            Area::Header | Area::Footer => Command::EnterHeaderFooter {
                page: 0,
                area,
                slot: None,
            },
            Area::Footnote => Command::InsertFootnote { at: Some(at) },
            Area::Endnote => Command::InsertEndnote { at: Some(at) },
            Area::TextBox => Command::InsertTextBox {
                at: Some(at),
                width_emu: 2_743_200,
                height_emu: 1_371_600,
            },
        };
        apply(&mut e, enter);
        /* A picture in the story that is open, a line of its own. */
        apply(&mut e, Command::SplitParagraph { at: None });
        let into = caret(&e).path;
        e.story_mutate_changed(
            |d| Some(put(d, bridge_to_engine_path(into.clone()))),
            caret(&e),
            true,
        );
        let im = the_picture(&mut e);
        if area == Area::TextBox {
            assert_eq!(im.story.len(), 1, "{im:?}");
        } else {
            assert_eq!(im.story_area, Some(area), "{im:?}");
            assert!(im.story.is_empty() && !im.story_rid.is_empty(), "{im:?}");
        }
        /* The shell asks for the pictures only when a paint counts one. */
        let listed = 1 + u32::from(area == Area::TextBox);
        assert_eq!(e.picture_count(), listed, "{area:?}");
        out.push((format!("{area:?}"), e));
    }
    out
}

/// Every place a picture can stand: the frame is reported there, the command
/// at the reported address changes it (and nothing else), one undo step takes
/// it back exactly and a redo brings it again.
#[test]
fn a_picture_is_framed_wherever_it_stands() {
    for (place, e) in every_place() {
        check_framing(&place, e);
    }
}

/// Issue #47 - a page that does not show the deleted words in front of a
/// picture still names the picture by its place in the document, and what is
/// asked and changed there is that picture.
#[test]
fn a_review_view_names_the_same_picture() {
    let place_of = |im: bridge::ImageRect| (im.path, im.at, im.story, im.story_area, im.story_rid);
    for (place, mut e) in every_place() {
        let im = the_picture(&mut e);
        let select = |from: u32, to: u32| {
            let at = |offset| bridge::LogicalPos {
                path: im.path.clone(),
                offset,
            };
            let (start, end) = (at(from), at(to));
            Command::SetSelection {
                range: bridge::LogicalRange {
                    start,
                    end: end.clone(),
                },
                caret: end,
            }
        };
        apply(&mut e, select(im.at, im.at));
        let text = "gone ".to_string();
        apply(&mut e, Command::InsertText { at: None, text });
        e.tracking_changes = true;
        apply(&mut e, select(im.at, im.at + 5));
        let delete = Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        };
        apply(&mut e, delete);
        e.tracking_changes = false;

        let marked = the_picture(&mut e);
        assert_eq!(marked.at, im.at + 5, "{place}");
        let view = bridge::MarkupView::NoMarkup;
        apply(&mut e, Command::SetMarkupView { view });
        let shown = the_picture(&mut e);
        assert_eq!(shown.rect.x, im.rect.x, "{place}: the words are not there");
        let boxes = shown.story.len() as u32;
        assert_eq!(e.picture_count(), 1 + boxes, "{place}");
        let details = Command::GetPictureDetails {
            path: shown.path.clone(),
            at: shown.at,
            data: true,
            story: shown.story.clone(),
        };
        let Event::PictureDetails { details } = apply(&mut e, details) else {
            panic!("{place}: details");
        };
        assert!(details.is_some_and(|d| d.data.is_some()), "{place}");
        assert_eq!(place_of(shown), place_of(marked), "{place}");
        check_framing(&place, e);
    }
}

#[test]
fn a_logo_in_a_header_counts_while_the_header_is_open() {
    let mut e = tests::test_engine_with_doc(text_doc());
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: Area::Header,
            slot: None,
        },
    );
    assert_eq!(e.picture_count(), 0);
    let into = bridge_to_engine_path(caret(&e).path);
    e.story_mutate_changed(|d| Some(with_picture(d, into)), caret(&e), true);
    assert_eq!(e.picture_count(), 1);
    apply(&mut e, Command::ExitHeaderFooter);
    assert_eq!(e.picture_count(), 0);
}

pub(crate) fn caret(e: &Engine) -> bridge::LogicalPos {
    e.selection.as_ref().expect("a caret").caret.clone()
}

fn check_framing(place: &str, mut e: Engine) {
    let before = the_picture(&mut e);
    assert_eq!(before.framing, PictureFraming::default(), "{place}");
    assert_eq!((before.width_emu, before.height_emu), EXTENT, "{place}");
    let text = e.undo.current().to_plain_text();
    let depth = undo_depth(&e);

    let framing = cropped_and_turned();
    apply(&mut e, framing_command(&before, framing));
    let framed = the_picture(&mut e);
    assert_eq!(framed.framing, framing, "{place}");
    assert_eq!(framed.rotation_deg, 90.0, "{place}");
    assert_eq!(
        (framed.width_emu, framed.height_emu),
        EXTENT,
        "{place}: the frame keeps its size"
    );
    assert_eq!(undo_depth(&e), depth + 1, "{place}: one step");
    assert_eq!(e.undo.current().to_plain_text(), text, "{place}");

    /* Asking for what is there is no edit. */
    apply(&mut e, framing_command(&framed, framing));
    assert_eq!(undo_depth(&e), depth + 1, "{place}: no step for a no-op");

    apply(&mut e, Command::Undo);
    let undone = the_picture(&mut e);
    assert_eq!(undone.framing, before.framing, "{place}: undo");
    assert_eq!(undone.rect, before.rect, "{place}: undo");
    apply(&mut e, Command::Redo);
    assert_eq!(the_picture(&mut e).rect, framed.rect, "{place}: redo");
}

/// A crop session: what is cut makes the frame smaller, a floating picture
/// keeps what is left where it was - framing, size and place are one step.
#[test]
fn a_crop_changes_frame_size_and_place_in_one_step() {
    let path = EngineBlockPath::top(1);
    let anchor = engine::FloatAnchor {
        position_h: engine::HPosition {
            relative_from: engine::HRelativeFrom::Column,
            offset: engine::FloatOffset::Emu(914_400),
        },
        position_v: engine::VPosition {
            relative_from: engine::VRelativeFrom::Paragraph,
            offset: engine::FloatOffset::Align(engine::FloatAlign::Center),
        },
        ..engine::FloatAnchor::default()
    };
    let doc = with_object(&with_picture(&text_doc(), path.clone()), 1, |io| {
        io.anchor = Some(Box::new(anchor));
    });
    let mut e = tests::test_engine_with_doc(doc);
    let before = the_picture(&mut e);
    assert!(before.floating && !before.aligned_h && before.aligned_v);
    let depth = undo_depth(&e);
    /* The left quarter goes. */
    apply(
        &mut e,
        Command::SetImageFraming {
            path: before.path.clone(),
            at: before.at,
            framing: PictureFraming {
                crop_left: 25_000,
                ..PictureFraming::default()
            },
            size: Some(PictureSize {
                width_emu: EXTENT.0 * 3 / 4,
                height_emu: EXTENT.1,
            }),
            offset: Some(PictureOffset {
                h_emu: Some(914_400 + EXTENT.0 / 4),
                v_emu: None,
            }),
            story: Vec::new(),
        },
    );
    assert_eq!(undo_depth(&e), depth + 1);
    let after = the_picture(&mut e);
    let right = |r: &bridge::Rect| r.x + r.w;
    assert!(
        (right(&after.rect) - right(&before.rect)).abs() < 0.01,
        "the right edge stands: {before:?} -> {after:?}"
    );
    assert!((after.rect.w - before.rect.w * 0.75).abs() < 0.01);
    assert!(
        after.aligned_v && !after.aligned_h,
        "an axis the command does not name keeps its alignment: {after:?}"
    );
    let io = &e
        .undo
        .current()
        .paragraph_at_path(&path)
        .expect("p")
        .inline_objects[0];
    let anchor = io.anchor.as_deref().expect("floating");
    assert_eq!(
        anchor.position_h.offset,
        engine::FloatOffset::Emu(914_400 + EXTENT.0 / 4)
    );
    assert_eq!(
        anchor.position_v.offset,
        engine::FloatOffset::Align(engine::FloatAlign::Center)
    );
    apply(&mut e, Command::Undo);
    let undone = the_picture(&mut e);
    assert_eq!(undone.rect, before.rect, "undo is exact");
    assert_eq!(undone.framing, before.framing);
    assert!(undone.aligned_v && !undone.aligned_h);
}

/// Whatever turn a tool adds up to is folded into one, and the washout of a
/// watermark picture is not the user's to take away.
#[test]
fn a_turn_is_folded_and_the_washout_stays() {
    let path = EngineBlockPath::top(0);
    let doc = with_object(&with_picture(&text_doc(), path.clone()), 0, |io| {
        if let engine::InlineKind::Image { framing, .. } = &mut io.kind {
            framing.washout = true;
        }
    });
    let mut e = tests::test_engine_with_doc(doc);
    let im = the_picture(&mut e);
    for (asked, kept) in [
        (-QUARTER, 270 * 60_000),
        (5 * QUARTER, QUARTER),
        (i32::MAX, (i64::from(i32::MAX) % 21_600_000) as i32),
        (i32::MIN, i64::from(i32::MIN).rem_euclid(21_600_000) as i32),
    ] {
        let framing = PictureFraming {
            rotation: asked,
            ..PictureFraming::default()
        };
        apply(&mut e, framing_command(&im, framing));
        let p = e.undo.current().paragraph_at_path(&path).expect("p");
        let engine::InlineKind::Image { framing, .. } = &p.inline_objects[0].kind else {
            panic!("picture");
        };
        assert_eq!(framing.rotation, kept, "{asked}");
        assert!(framing.washout);
    }
}

/// What cannot be is refused with its kind and changes nothing.
#[test]
fn refusals_change_nothing() {
    let path = EngineBlockPath::top(1);
    let mut e = tests::test_engine_with_doc(with_picture(&text_doc(), path));
    let im = the_picture(&mut e);
    let depth = undo_depth(&e);
    let before = engine::snapshot::encode(e.undo.current()).expect("encodes");
    let whole = PictureFraming::default();
    let crop = |left, right| PictureFraming {
        crop_left: left,
        crop_right: right,
        ..whole
    };
    let base = |framing, size, offset| Command::SetImageFraming {
        path: im.path.clone(),
        at: im.at,
        framing,
        size,
        offset,
        story: Vec::new(),
    };
    let sized = |width_emu, height_emu| {
        base(
            whole,
            Some(PictureSize {
                width_emu,
                height_emu,
            }),
            None,
        )
    };
    let placed = |h_emu, v_emu| base(whole, None, Some(PictureOffset { h_emu, v_emu }));
    use bridge::ErrorKind::{NoSuchTarget, OutOfRange};
    let missing = |mut cmd: Command| {
        if let Command::SetImageFraming { at, .. } = &mut cmd {
            *at = 2;
        }
        cmd
    };
    for (what, cmd, kind) in [
        (
            "nothing left",
            base(crop(50_000, 50_000), None, None),
            OutOfRange,
        ),
        (
            "past the picture",
            base(crop(100_001, 0), None, None),
            OutOfRange,
        ),
        (
            "past the padding",
            base(crop(-10_000_001, 0), None, None),
            OutOfRange,
        ),
        ("no width", sized(0, 914_400), OutOfRange),
        ("too high", sized(914_400, 20_116_801), OutOfRange),
        ("too far", placed(Some(i64::MAX), None), OutOfRange),
        ("too far up", placed(None, Some(-20_116_801)), OutOfRange),
        ("in the line", placed(Some(0), None), NoSuchTarget),
        (
            "no picture",
            missing(base(crop(1_000, 0), None, None)),
            NoSuchTarget,
        ),
    ] {
        let evt = send(&mut e, cmd);
        assert!(
            matches!(&evt, Event::Error { kind: Some(k), .. } if *k == kind),
            "{what}: {evt:?}"
        );
        assert_eq!(undo_depth(&e), depth, "{what}");
        assert_eq!(
            engine::snapshot::encode(e.undo.current()).expect("encodes"),
            before,
            "{what}"
        );
    }
}

/// A horizontal line is drawn from its own description: no crop, no turn, but
/// a size. What of the other objects turns: `shape_turn_tests`.
#[test]
fn an_object_without_a_picture_has_no_crop_or_turn() {
    let mut e = tests::test_engine_with_doc(text_doc());
    apply(&mut e, Command::InsertHorizontalLine);
    let line = the_picture(&mut e);
    let depth = undo_depth(&e);
    let evt = send(&mut e, framing_command(&line, cropped_and_turned()));
    assert!(
        matches!(
            evt,
            Event::Error {
                kind: Some(bridge::ErrorKind::NoSuchTarget),
                ..
            }
        ),
        "{evt:?}"
    );
    assert_eq!(undo_depth(&e), depth);
    apply(
        &mut e,
        Command::SetImageFraming {
            path: line.path.clone(),
            at: line.at,
            framing: PictureFraming::default(),
            size: Some(PictureSize {
                width_emu: 914_400,
                height_emu: 25_400,
            }),
            offset: None,
            story: Vec::new(),
        },
    );
    let sized = the_picture(&mut e);
    assert_eq!((sized.width_emu, sized.height_emu), (914_400, 25_400));
    let Event::PictureDetails { details } = apply(
        &mut e,
        Command::GetPictureDetails {
            path: line.path,
            at: line.at,
            data: true,
            story: Vec::new(),
        },
    ) else {
        panic!("details");
    };
    let details = details.expect("the line is there");
    assert!(details.data.is_none() && details.natural_size.is_none());
}

/// The query hands out the picture's file when asked for it, and says
/// "nothing there" instead of failing.
#[test]
fn details_carry_the_file_only_when_asked() {
    let path = EngineBlockPath::top(1);
    let mut e = tests::test_engine_with_doc(with_picture(&text_doc(), path));
    let im = the_picture(&mut e);
    let ask = |e: &mut Engine, at: u32, data: bool| {
        let cmd = Command::GetPictureDetails {
            path: im.path.clone(),
            at,
            data,
            story: Vec::new(),
        };
        match apply(e, cmd) {
            Event::PictureDetails { details } => details,
            other => panic!("{other:?}"),
        }
    };
    let details = ask(&mut e, im.at, true).expect("a picture");
    let data = details.data.expect("its file");
    assert_eq!(data.mime, "image/png");
    assert_eq!(blob().data, data.bytes);
    let details = ask(&mut e, im.at, false).expect("a picture");
    assert!(details.data.is_none());
    assert!(ask(&mut e, im.at + 1, true).is_none());
}

/// The event log replays the command as it was sent: no layout is read.
#[test]
fn a_recovery_replays_the_framing() {
    let framing = cropped_and_turned();
    let bytes = format_docx::test_fixtures::framed_pictures_docx();
    let open = Command::OpenDocument {
        bytes,
        format: bridge::DocFormat::Docx,
        name: Some("pictures.docx".into()),
        defaults: None,
        limits: None,
        password: None,
    };
    let mut live = tests::test_engine_with_doc(text_doc());
    apply(&mut live, open.clone());
    let Event::ImageRects { images } = apply(&mut live, Command::GetImageRects) else {
        panic!("rects");
    };
    let edit = Command::SetImageFraming {
        path: images[0].path.clone(),
        at: images[0].at,
        framing,
        size: Some(PictureSize {
            width_emu: 914_400,
            height_emu: 914_400,
        }),
        offset: None,
        story: Vec::new(),
    };
    apply(&mut live, edit.clone());
    let tail = vec![open, live.journal_entry_for(&edit, true)];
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
                refused_commands: 0,
                layout_dependent_commands: 0,
                skipped_commands: 0,
                ..
            }
        ),
        "{evt:?}"
    );
    let framed = |e: &Engine| {
        let p = e.undo.current().paragraph_at_path(&EngineBlockPath::top(0));
        p.expect("p").inline_objects[0].kind.clone()
    };
    assert_eq!(framed(&cold), framed(&live));
    let engine::InlineKind::Image { framing: f, .. } = framed(&cold) else {
        panic!("picture");
    };
    assert_eq!(
        f,
        ImageFraming {
            crop: ImageCrop {
                left: 25_000,
                bottom: 10_000,
                ..ImageCrop::default()
            },
            rotation: QUARTER,
            flip_h: true,
            ..ImageFraming::default()
        }
    );
}

/// A held arrow key is one undo step (`undo_burst`), as long as it is the same
/// picture and nothing but its place on one axis changes.
#[test]
fn consecutive_nudges_of_a_picture_are_one_step() {
    let mut doc = text_doc();
    for block in [0, 1] {
        doc = with_object(
            &with_picture(&doc, EngineBlockPath::top(block)),
            block as usize,
            |io| io.anchor = Some(Box::default()),
        );
    }
    let mut e = tests::test_engine_with_doc(doc);
    let nudge = |e: &mut Engine, block: u32, h: Option<i64>, v: Option<i64>| {
        apply(
            e,
            Command::SetImageFraming {
                path: engine_to_bridge_path(EngineBlockPath::top(block)),
                at: 0,
                framing: PictureFraming::default(),
                size: None,
                offset: Some(PictureOffset { h_emu: h, v_emu: v }),
                story: Vec::new(),
            },
        );
    };
    let place = |e: &Engine, block: usize| {
        let p = e.undo.current().blocks[block].as_paragraph().expect("p");
        let a = p.inline_objects[0].anchor.as_deref().expect("floating");
        (a.position_h.offset, a.position_v.offset)
    };
    let start = undo_depth(&e);
    let untouched = place(&e, 0);
    for step in 1..=30 {
        nudge(&mut e, 0, Some(step * 9_525), None);
    }
    nudge(&mut e, 0, None, Some(9_525));
    let moved = place(&e, 0);
    assert_eq!(undo_depth(&e), start + 1);
    /* Another picture, then a turn, then a move of both axes (a drag's): each
    is a step of its own, and so is a nudge after them. */
    nudge(&mut e, 1, Some(9_525), None);
    assert_eq!(undo_depth(&e), start + 2);
    let im = |e: &mut Engine, i: usize| {
        let Event::ImageRects { images } = apply(e, Command::GetImageRects) else {
            panic!("rects");
        };
        images[i].clone()
    };
    let turn = framing_command(&im(&mut e, 1), cropped_and_turned());
    apply(&mut e, turn);
    assert_eq!(undo_depth(&e), start + 3);
    nudge(&mut e, 0, Some(0), Some(0));
    nudge(&mut e, 0, Some(1), None);
    assert_eq!(undo_depth(&e), start + 5);
    /* The caret moved away in between. */
    apply(
        &mut e,
        Command::MoveCaret {
            direction: bridge::MoveDirection::Right,
            extend: false,
        },
    );
    nudge(&mut e, 0, Some(2), None);
    assert_eq!(undo_depth(&e), start + 6);
    for _ in 0..5 {
        apply(&mut e, Command::Undo);
    }
    assert_eq!(place(&e, 0), moved);
    apply(&mut e, Command::Undo);
    assert_eq!(place(&e, 0), untouched);
    apply(&mut e, Command::Redo);
    assert_eq!(place(&e, 0), moved);
}
