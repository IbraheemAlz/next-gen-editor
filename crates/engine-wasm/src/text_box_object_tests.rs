//! Issue #167 — a text box is an object with a frame and a story: its border
//! selects, moves, sizes and wraps it as a picture's does, the way between the
//! two goes through real commands, and each of them is one undo step, saved,
//! reopened and replayed the same.

use super::picture_command_tests::send;
use super::picture_wrap_tests::{open_docx, same_place, saved};
use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{ErrorKind, HeaderFooterArea as Area, ImageRect, ImageWrapMode as Mode, TextBoxHop};

pub(super) fn para(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

pub(super) fn at(block: u32, offset: u32) -> EnginePos {
    EnginePos::new(EngineBlockPath::top(block), offset)
}

/// 2 in x 1 in.
const SIZE: (i64, i64) = (1_828_800, 914_400);

pub(super) fn with_box(
    doc: &DocumentTree,
    pos: EnginePos,
    blocks: Vec<engine::Block>,
) -> DocumentTree {
    let (doc, host, byte) = doc.insert_text_box_at(pos, SIZE.0, SIZE.1);
    doc.with_updated_text_box(&host, byte, blocks)
}

fn cell() -> EngineBlockPath {
    use engine::PathStep as S;
    EngineBlockPath {
        steps: vec![S::Block(2), S::Cell { row: 0, col: 1 }, S::Block(0)],
    }
}

/// `body` with a box holding `inner` in front of a box holding text; a table
/// with a box in its second cell; a header with a box. A square picture in
/// the first paragraph, to compare with.
fn document() -> DocumentTree {
    let long = "body text beside the box ".repeat(40);
    let doc = DocumentTree::from_blocks([long.as_str(), "between", "tail"].map(para));
    let story = with_box(
        &DocumentTree::from_blocks(vec![para("outer text"), para("second")]),
        at(1, 0),
        vec![para("inner text")],
    );
    let story: Vec<_> = story.blocks.iter().cloned().collect();
    let doc = with_box(&doc, at(0, 5), story);
    let doc = doc.insert_table(EngineBlockPath::top(2), 1, 2);
    let mut doc = with_box(&doc, EnginePos::new(cell(), 0), vec![para("in a cell")]);
    let head = DocumentTree::from_blocks(vec![para("Header")]);
    let head = with_box(&head, at(0, 0), vec![para("in the header")]);
    let header = head.blocks.iter().cloned().collect();
    doc.headers.insert("h1".into(), header);
    doc.body_section.header_refs.default = Some("h1".into());
    doc
}

pub(super) fn objects(e: &mut Engine) -> Vec<ImageRect> {
    match apply(e, Command::GetImageRects) {
        Event::ImageRects { images } => images,
        other => panic!("{other:?}"),
    }
}

/// The text box that `story` leads to from the body; `None` = by its host.
pub(super) fn boxed(e: &mut Engine, host: &EngineBlockPath, hops: usize) -> ImageRect {
    let path = engine_to_bridge_path(host.clone());
    let all = objects(e);
    let found = all
        .iter()
        .find(|im| im.text_box && im.path == path && im.story.len() == hops);
    found
        .unwrap_or_else(|| panic!("no box at {path:?} under {hops}: {all:?}"))
        .clone()
}

pub(super) fn select(im: &ImageRect) -> Command {
    Command::SelectObject {
        path: im.path.clone(),
        at: im.at,
        story_area: im.story_area,
        story_rid: im.story_rid.clone(),
    }
}

fn wrap(im: &ImageRect, wrap: Mode) -> Command {
    Command::SetImageWrap {
        path: im.path.clone(),
        at: im.at,
        wrap,
        story: im.story.clone(),
        place: None,
    }
}

fn is_object(e: &Engine) -> bool {
    e.object_is_selected()
}

fn story(e: &Engine) -> Option<(Area, String)> {
    e.bridge_story_ref().map(|s| (s.area, s.rid))
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    e.selection.as_ref().expect("a selection").caret.clone()
}

fn text_of(e: &Engine) -> Vec<String> {
    e.with_selection_doc(|d| {
        let blocks = d.blocks.iter().filter_map(engine::Block::as_paragraph);
        blocks.map(|p| p.text.replace('\u{FFFC}', "")).collect()
    })
}

pub(super) fn content(e: &Engine) -> Vec<u8> {
    engine::snapshot::encode(e.undo.current()).expect("plain data encodes")
}

pub(super) fn depth(e: &Engine) -> u32 {
    e.undo.depth()
}

pub(super) fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// The box of `place`, with the story it stands in open: in the body, inside
/// another box, in a table cell, in the header.
pub(super) fn go(e: &mut Engine, place: &str) -> ImageRect {
    match place {
        "nested" => {
            let outer = boxed(e, &EngineBlockPath::top(0), 0);
            ok(e, select(&outer));
            ok(e, Command::StepIn);
            boxed(e, &EngineBlockPath::top(1), 1)
        }
        "header" => {
            let enter = Command::EnterHeaderFooter {
                page: 0,
                area: Area::Header,
                slot: None,
            };
            ok(e, enter);
            let mut all = objects(e).into_iter();
            let im = all.find(|im| im.story_area == Some(Area::Header));
            im.expect("the header's box")
        }
        "cell" => boxed(e, &cell(), 0),
        _ => boxed(e, &EngineBlockPath::top(0), 0),
    }
}

/// Every box a user can take hold of.
pub(super) fn places() -> Vec<(&'static str, Engine, ImageRect)> {
    let all = ["body", "nested", "cell", "header"].into_iter();
    all.map(|place| {
        let mut e = engine_with(document());
        let im = go(&mut e, place);
        assert!(im.text_box, "{im:?}");
        (place, e, im)
    })
    .collect()
}

#[test]
fn a_box_is_listed_like_a_picture() {
    for (place, _, im) in places() {
        assert!(
            im.text_box && im.can_float && im.floating,
            "{place}: {im:?}"
        );
        assert_eq!((im.width_emu, im.height_emu), SIZE, "{place}");
        assert_eq!(im.wrap, Some(Mode::Square), "{place}");
        assert_eq!(im.rotation_deg, 0.0, "{place}");
        assert!(im.media_key.is_empty(), "{place}");
        let scale = im.rect.w as f64 / SIZE.0 as f64;
        assert!((im.rect.h as f64 / SIZE.1 as f64 - scale).abs() < 1e-6);
    }
    /* What stands in a box lies on top of it: the last one under a point is
    the one that is seen. */
    let mut e = engine_with(document());
    let all = objects(&mut e);
    let outer = all.iter().position(|im| im.text_box && im.story.is_empty());
    let inner = all.iter().position(|im| im.story.len() == 1);
    assert!(outer < inner, "{all:?}");
}

#[test]
fn it_is_moved_sized_and_wrapped_in_one_step_each() {
    for (place, mut e, im) in places() {
        ok(&mut e, select(&im));
        assert!(is_object(&e), "{place}");
        let doc = content(&e);
        let steps = depth(&e);
        let resize = Command::ResizeImage {
            path: im.path.clone(),
            at: im.at,
            width_emu: 1_371_600,
            height_emu: 685_800,
            story: im.story.clone(),
        };
        let moved = Command::MoveImage {
            path: im.path.clone(),
            at: im.at,
            offset_h_emu: 200_000,
            offset_v_emu: 300_000,
            story: im.story.clone(),
        };
        let same = |im: &ImageRect, now: &ImageRect| {
            (&im.path, im.at, &im.story) == (&now.path, now.at, &now.story)
        };
        let now = |e: &mut Engine| {
            let found = objects(e).into_iter().find(|now| same(&im, now));
            found.unwrap_or_else(|| panic!("{place}: it is still listed"))
        };
        ok(&mut e, resize.clone());
        let sized = now(&mut e);
        assert_eq!((sized.width_emu, sized.height_emu), (1_371_600, 685_800));
        assert_eq!(depth(&e), steps + 1, "{place}: one step");
        ok(&mut e, resize);
        assert_eq!(depth(&e), steps + 1, "{place}: none for the same size");
        ok(&mut e, moved.clone());
        let there = now(&mut e);
        assert_ne!(there.rect, sized.rect, "{place}: it moved");
        assert_eq!(depth(&e), steps + 2, "{place}");
        ok(&mut e, moved);
        assert_eq!(depth(&e), steps + 2, "{place}: none for the same place");
        ok(&mut e, wrap(&im, Mode::TopAndBottom));
        assert_eq!(now(&mut e).wrap, Some(Mode::TopAndBottom), "{place}");
        ok(&mut e, wrap(&im, Mode::Inline));
        let in_line = now(&mut e);
        assert_eq!((in_line.wrap, in_line.floating), (None, false), "{place}");
        ok(&mut e, wrap(&im, Mode::InFrontOfText));
        let lifted = now(&mut e);
        assert_eq!(lifted.wrap, Some(Mode::InFrontOfText), "{place}");
        let (a, b) = (&lifted.rect, &in_line.rect);
        assert!(
            (a.x - b.x).abs() < 0.05 && (a.y - b.y).abs() < 0.05,
            "{place}: it stays where it stands, {a:?} is not {b:?}"
        );
        assert_eq!(depth(&e), steps + 5, "{place}");
        assert!(is_object(&e), "{place}: it stays selected");
        for _ in 0..5 {
            ok(&mut e, Command::Undo);
        }
        assert!(content(&e) == doc, "{place}: undo is exact");
    }
}

pub(super) fn opened(bytes: Vec<u8>) -> Engine {
    let mut e = engine_with(DocumentTree::new());
    ok(&mut e, open_docx(bytes));
    e
}

/// What was done to a box is in the file, wherever the box stands: the file
/// opened again shows the same.
#[test]
fn it_is_saved_and_opens_the_same() {
    for (place, mut e, im) in places() {
        let resize = Command::ResizeImage {
            path: im.path.clone(),
            at: im.at,
            width_emu: 1_371_600,
            height_emu: 685_800,
            story: im.story.clone(),
        };
        let moved = Command::MoveImage {
            path: im.path.clone(),
            at: im.at,
            offset_h_emu: 200_000,
            offset_v_emu: 300_000,
            story: im.story.clone(),
        };
        let edits = [
            resize,
            moved,
            wrap(&im, Mode::BehindText),
            wrap(&im, Mode::TopAndBottom),
            wrap(&im, Mode::Inline),
        ];
        for edit in edits {
            let what = format!("{place}, {edit:?}");
            ok(&mut e, edit);
            let mut all = objects(&mut e).into_iter();
            let here =
                all.find(|now| (&now.path, now.at, &now.story) == (&im.path, im.at, &im.story));
            let here = here.expect("it is still listed");
            let mut back = opened(saved(&mut e));
            let there = go(&mut back, place);
            assert_eq!(
                (there.width_emu, there.height_emu),
                (here.width_emu, here.height_emu),
                "{what}"
            );
            assert_eq!(
                (there.wrap, there.floating),
                (here.wrap, here.floating),
                "{what}"
            );
            same_place(&there, &here, &what);
            /* And the file it is saved to once more is the same file. */
            let again = saved(&mut back);
            assert!(saved(&mut opened(again.clone())) == again, "{what}");
        }
    }
}

#[test]
fn delete_takes_the_box_and_undo_brings_it_back_selected() {
    for (place, mut e, im) in places() {
        ok(&mut e, select(&im));
        let steps = depth(&e);
        let count = objects(&mut e).iter().filter(|im| im.text_box).count();
        let delete = Command::DeleteAtCaret {
            forward: true,
            by_word: false,
        };
        ok(&mut e, delete);
        assert_eq!(depth(&e), steps + 1, "{place}");
        let left = objects(&mut e).iter().filter(|im| im.text_box).count();
        assert!(left < count, "{place}: {left} of {count}");
        ok(&mut e, Command::Undo);
        assert!(is_object(&e), "{place}: selected again");
        let back = objects(&mut e).iter().filter(|im| im.text_box).count();
        assert_eq!(back, count, "{place}");
    }
}

/// Escape and Enter, all the way in and out again.
#[test]
fn the_way_from_the_text_to_the_box_to_the_text_around_it() {
    let mut e = engine_with(document());
    let inner = boxed(&mut e, &EngineBlockPath::top(1), 1);
    let outer = boxed(&mut e, &EngineBlockPath::top(0), 0);
    let doc = content(&e);
    let steps = depth(&e);
    ok(&mut e, select(&outer));
    assert_eq!((is_object(&e), story(&e)), (true, None));
    /* In: Enter goes to the end of its text, and edits nothing. */
    ok(&mut e, Command::SplitParagraph { at: None });
    let into = story(&e).expect("in the box");
    assert_eq!((into.0, into.1.as_str()), (Area::TextBox, "0@5"));
    assert!(!is_object(&e));
    assert_eq!(caret(&e), bpos_top(1, 3 + "second".len() as u32));
    /* Further in. */
    ok(&mut e, select(&inner));
    assert!(is_object(&e));
    ok(&mut e, Command::StepIn);
    assert_eq!(story(&e).expect("in").1, "0@5/1@0");
    assert_eq!(caret(&e), bpos_top(0, "inner text".len() as u32));
    ok(&mut e, Command::StepIn);
    assert_eq!(caret(&e), bpos_top(0, "inner text".len() as u32), "no box");
    /* Out: the text, the box, the text around it. */
    ok(&mut e, Command::StepOut);
    assert_eq!((is_object(&e), story(&e)), (true, Some(into)));
    ok(&mut e, Command::StepOut);
    assert_eq!((is_object(&e), caret(&e)), (false, bpos_top(1, 0)));
    ok(&mut e, Command::StepOut);
    assert_eq!((is_object(&e), story(&e)), (true, None));
    ok(&mut e, Command::StepOut);
    assert_eq!((is_object(&e), caret(&e)), (false, bpos_top(0, 5)));
    ok(&mut e, Command::StepOut);
    assert_eq!(caret(&e), bpos_top(0, 5), "the body has no way out");
    assert_eq!(depth(&e), steps, "going around is no edit");
    assert!(content(&e) == doc);
}

/// Its own border, from inside: the story around it is edited again.
#[test]
fn the_border_leads_out_of_the_box() {
    let mut e = engine_with(document());
    let inner = boxed(&mut e, &EngineBlockPath::top(1), 1);
    let outer = boxed(&mut e, &EngineBlockPath::top(0), 0);
    for out in [&inner, &outer] {
        ok(&mut e, select(&outer));
        ok(&mut e, Command::StepIn);
        ok(&mut e, select(&inner));
        ok(&mut e, Command::StepIn);
        assert_eq!(story(&e).expect("in").1, "0@5/1@0");
        ok(&mut e, select(out));
        assert!(is_object(&e));
        assert_eq!(e.story_active(), !out.story.is_empty());
    }
    /* Somewhere else is no way out: the shell goes there first. */
    ok(&mut e, Command::StepIn);
    let was = caret(&e);
    let there = boxed(&mut e, &cell(), 0);
    ok(&mut e, select(&there));
    assert!(is_object(&e), "the body's cell is around it too");
    ok(&mut e, select(&outer));
    ok(&mut e, Command::StepIn);
    let elsewhere = Command::SelectObject {
        path: inner.path.clone(),
        at: inner.at,
        story_area: Some(Area::TextBox),
        story_rid: "2.0.1.0@0".into(),
    };
    let evt = send(&mut e, elsewhere);
    let no_target = Some(ErrorKind::NoSuchTarget);
    assert!(
        matches!(&evt, Event::Error { kind, .. } if *kind == no_target),
        "{evt:?}"
    );
    assert_eq!(caret(&e), was, "a refusal changes nothing");
}

/// What is typed on a selected box goes into its text, as one step; Undo is
/// back at the box.
#[test]
fn typing_on_the_box_goes_into_its_text() {
    let mut e = engine_with(document());
    let outer = boxed(&mut e, &EngineBlockPath::top(0), 0);
    let doc = content(&e);
    let steps = depth(&e);
    ok(&mut e, select(&outer));
    for text in ["!", "?"] {
        let text = text.into();
        ok(&mut e, Command::InsertText { at: None, text });
    }
    assert_eq!(text_of(&e), ["outer text", "second!?"]);
    assert_eq!(depth(&e), steps + 1);
    ok(&mut e, Command::Undo);
    assert!(content(&e) == doc);
    /* The IME goes the same way. */
    ok(&mut e, Command::StepOut);
    ok(&mut e, select(&outer));
    ok(&mut e, Command::BeginComposition { at: None });
    let compose = Command::UpdateComposition {
        text: "\u{4F60}".into(),
        target_range: None,
    };
    ok(&mut e, compose);
    ok(&mut e, Command::EndComposition { commit: true });
    assert_eq!(text_of(&e), ["outer text", "second\u{4F60}"]);
}

/// Where nothing may be typed the box stays selected.
#[test]
fn a_refused_letter_leaves_the_box_selected() {
    let mut doc = document();
    doc.settings.protection = Some(engine::DocumentProtection {
        edit: Some(engine::ProtectionEdit::ReadOnly),
        enforcement: true,
        ..Default::default()
    });
    let mut e = engine_with(doc);
    let outer = boxed(&mut e, &EngineBlockPath::top(0), 0);
    ok(&mut e, select(&outer));
    let doc = content(&e);
    let text = "x".into();
    let evt = send(&mut e, Command::InsertText { at: None, text });
    assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
    assert_eq!((is_object(&e), story(&e)), (true, None));
    assert!(content(&e) == doc);
}

/// Leaving a box by "Close Text Box" goes behind it, not back to its handles.
#[test]
fn closing_the_box_goes_behind_it() {
    let mut e = engine_with(document());
    let outer = boxed(&mut e, &EngineBlockPath::top(0), 0);
    ok(&mut e, select(&outer));
    ok(&mut e, Command::StepIn);
    ok(&mut e, Command::ExitHeaderFooter);
    assert_eq!((is_object(&e), caret(&e)), (false, bpos_top(0, 8)));
}

/// The event log alone does the same: no step asks the layout for its effect.
#[test]
fn a_recovery_goes_the_same_way() {
    let mut live = engine_with(document());
    let outer = boxed(&mut live, &EngineBlockPath::top(0), 0);
    let inner = TextBoxHop {
        path: outer.path.clone(),
        at: outer.at,
    };
    let snapshot = live.snapshot_bytes().expect("a snapshot");
    let resize = Command::ResizeImage {
        path: BridgeBlockPath::top(1),
        at: 0,
        width_emu: 640_000,
        height_emu: 320_000,
        story: vec![inner],
    };
    let mut log_tail = Vec::new();
    for cmd in [
        select(&outer),
        Command::StepIn,
        Command::InsertText {
            at: None,
            text: "typed".into(),
        },
        resize,
        Command::StepOut,
        wrap(&outer, Mode::Inline),
        wrap(&outer, Mode::Tight),
        Command::StepIn,
        Command::StepOut,
        Command::StepOut,
        Command::InsertText {
            at: None,
            text: "in front".into(),
        },
    ] {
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
    assert!(content(&back) == content(&live));
    assert_eq!(caret(&back), caret(&live));
    assert_eq!(depth(&back), depth(&live));
}

/// Out of a note as `GoToNote` leads there: behind its reference, not to where
/// the body's caret was (issue #133). The event log alone does the same.
#[test]
fn the_way_out_of_a_note_is_behind_its_reference() {
    use super::cell_note_tests::{caret_at, insert};
    let mut live = engine_with(DocumentTree::from_text("one two"));
    caret_at(&mut live, &bpos_top(0, 3));
    insert(&mut live, engine::NoteKind::Footnote, "note");
    caret_at(&mut live, &bpos_top(0, 0));
    let anchor = engine::NoteAnchor {
        kind: engine::NoteKind::Footnote,
        id: 1,
    };
    live.enter_note_story(anchor, 0, 0);
    assert!(matches!(live.active_story, StoryTarget::Note { .. }));
    let snapshot = live.snapshot_bytes().expect("a snapshot");
    ok(&mut live, Command::StepOut);
    assert_eq!((live.story_active(), caret(&live)), (false, bpos_top(0, 6)));
    let mut back = engine_with(DocumentTree::from_text("stale"));
    let recover = Command::Recover {
        snapshot,
        log_tail: vec![live.journal_entry_for(&Command::StepOut, true)],
        renderer_downgrade: None,
        package: None,
    };
    ok(&mut back, recover);
    assert_eq!((back.story_active(), caret(&back)), (false, bpos_top(0, 6)));
}

/// The page may not know yet what the caret is in when Escape is pressed: the
/// engine leaves it, and only the way out of a note or an equation takes the
/// view along, as the commands for them do.
#[test]
fn escape_leaves_whatever_the_caret_is_in() {
    use super::cell_note_tests::{caret_at, insert};
    let revealed = |evt: Event| match evt {
        Event::SelectionChanged { reveal_caret, .. } => reveal_caret,
        other => panic!("{other:?}"),
    };
    let mut e = engine_with(DocumentTree::from_text("one two"));
    caret_at(&mut e, &bpos_top(0, 3));
    insert(&mut e, engine::NoteKind::Footnote, "note");
    let anchor = engine::NoteAnchor {
        kind: engine::NoteKind::Footnote,
        id: 1,
    };
    e.enter_note_story(anchor, 0, 0);
    assert!(revealed(ok(&mut e, Command::StepOut)));
    assert_eq!((e.story_active(), caret(&e)), (false, bpos_top(0, 6)));

    let formula = Command::InsertEquation {
        linear: String::new(),
        replace: false,
    };
    ok(&mut e, formula);
    assert!(e.in_equation());
    assert!(revealed(ok(&mut e, Command::StepOut)));
    assert!(!e.in_equation());
    assert_eq!(caret(&e), bpos_top(0, 9));

    /* Nothing to leave. */
    assert!(!revealed(ok(&mut e, Command::StepOut)));
    assert_eq!(caret(&e), bpos_top(0, 9));
}

/// The place an in-line box is lifted from is its paragraph's, right to left
/// too; and what the author says about the box goes along.
#[test]
fn a_right_to_left_box_stays_where_it_stands() {
    let mut e = engine_with(document());
    let line = BridgeLogicalRange {
        start: bpos_top(0, 0),
        end: bpos_top(0, 0),
    };
    let direction = Command::SetParagraphDirection {
        range: Some(line),
        direction: bridge::Direction::Rtl,
    };
    ok(&mut e, direction);
    let im = boxed(&mut e, &EngineBlockPath::top(0), 0);
    ok(&mut e, wrap(&im, Mode::Inline));
    let alt = Command::SetImageAltText {
        path: im.path.clone(),
        at: im.at,
        text: "a side note".into(),
        decorative: false,
        story: Vec::new(),
    };
    ok(&mut e, alt);
    let before = boxed(&mut e, &EngineBlockPath::top(0), 0);
    assert!(before.rtl && !before.floating, "{before:?}");
    ok(&mut e, wrap(&before, Mode::Square));
    let after = boxed(&mut e, &EngineBlockPath::top(0), 0);
    assert!((after.rect.x - before.rect.x).abs() < 0.05);
    assert!((after.rect.y - before.rect.y).abs() < 0.05);
    let io = |e: &Engine| {
        let p = e.undo.current().paragraph_at_path(&EngineBlockPath::top(0));
        p.expect("p").inline_objects[0].clone()
    };
    assert_eq!(io(&e).alt_text().expect("described").text, "a side note");
    ok(&mut e, wrap(&after, Mode::Inline));
    assert_eq!(io(&e).alt_text().expect("described").text, "a side note");
}
