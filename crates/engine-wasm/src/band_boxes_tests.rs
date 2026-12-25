//! Issue #162 - while a header is being edited its text boxes are entered,
//! edited, searched, undone and left like those of the body, and what was
//! typed is in the header's part of the file and nowhere else.

use super::picture_command_tests::send;
use super::picture_wrap_tests::saved;
use super::story_tab_tests::{apply, engine_with};
use super::text_box_object_tests::{
    at, content, depth, objects, ok, opened, para, select, with_box,
};
use super::*;
use bridge::{HeaderFooterArea as Area, ImageRect};
use engine::{StoryRef, StoryRoot};

const IN: &str = "in the header";

/// Three pages with a header that holds a box; the box holds another one. The
/// first body paragraph has a box too.
fn document() -> DocumentTree {
    let pages = "body text beside the box\u{000C}goes on\u{000C}for three pages";
    let doc = DocumentTree::from_blocks([pages, "tail"].map(para));
    let mut doc = with_box(&doc, at(0, 5), vec![para("in the body")]);
    let story = DocumentTree::from_blocks(vec![para(IN), para("second")]);
    let story = with_box(&story, at(1, 0), vec![para("inner")]);
    let story: Vec<_> = story.blocks.iter().cloned().collect();
    let head = DocumentTree::from_blocks(vec![para("Header")]);
    let head = with_box(&head, at(0, 0), story);
    doc.headers
        .insert("h1".into(), head.blocks.iter().cloned().collect());
    doc.body_section.header_refs.default = Some("h1".into());
    doc
}

fn enter(page: u32) -> Command {
    Command::EnterHeaderFooter {
        page,
        area: Area::Header,
        slot: None,
    }
}

/// The document with the caret in the header of page `page`, laid out as far.
fn in_header(page: u32) -> Engine {
    let mut e = engine_with(document());
    ok(&mut e, Command::ExpandLayout { target_y: 1.0e6 });
    ok(&mut e, enter(page));
    e
}

fn header_box(e: &mut Engine) -> ImageRect {
    let mut all = objects(e).into_iter();
    let boxed = all.find(|im| im.text_box && im.story_area == Some(Area::Header));
    boxed.expect("the header's box is listed")
}

/// A press `(dx, dy)` device px into `im`, on page `page`.
fn press(e: &Engine, im: &ImageRect, page: u32, (dx, dy): (f32, f32)) -> Command {
    let snap = e.layout_snapshot.borrow();
    let pages = &snap.as_ref().expect("a layout").pages;
    let gap = render::scene::PAGE_GAP_PT * e.scale();
    let above = pages[..page as usize].iter().map(|p| p.size.height + gap);
    let at = BridgePoint {
        x: im.rect.x + dx,
        y: im.rect.y + dy - above.sum::<f32>(),
    };
    Command::PlaceCaretAtPoint { page, at }
}

/// In the text of the header's box on page `page`, before its first letter.
fn in_box(page: u32) -> Engine {
    let mut e = in_header(page);
    let im = header_box(&mut e);
    let cmd = press(&e, &im, page, (9.0, 6.0));
    ok(&mut e, cmd);
    assert_eq!(story(&e).1, "h1:0@0");
    ok(&mut e, caret_to(0));
    e
}

fn caret_to(offset: u32) -> Command {
    let caret = bpos_top(0, offset);
    Command::SetSelection {
        range: BridgeLogicalRange {
            start: caret.clone(),
            end: caret.clone(),
        },
        caret,
    }
}

fn story(e: &Engine) -> (Option<Area>, String, u32, Option<Area>) {
    match e.bridge_story_ref() {
        Some(s) => (Some(s.area), s.rid, s.page, s.band),
        None => (None, String::new(), 0, None),
    }
}

const BOX: Option<Area> = Some(Area::TextBox);
const HEADER: Option<Area> = Some(Area::Header);

fn typed(text: &str) -> Command {
    Command::InsertText {
        at: None,
        text: text.into(),
    }
}

/// What the paragraphs of the box in the header of the last section say, or of
/// the one in it.
fn told(doc: &DocumentTree, nested: bool) -> Vec<String> {
    let rid = doc.body_section.header_refs.default.as_deref();
    told_in(doc, rid.expect("a header"), nested)
}

fn told_in(doc: &DocumentTree, rid: &str, nested: bool) -> Vec<String> {
    let mut boxes = vec![(EngineBlockPath::top(0), 0)];
    if nested {
        boxes.push((EngineBlockPath::top(1), 0));
    }
    let root = StoryRoot::Header(rid.to_string());
    let blocks = doc.story_blocks(&StoryRef { root, boxes });
    let blocks = blocks.expect("the box").into_iter();
    blocks
        .filter_map(|b| Some(b.as_paragraph()?.text.replace('\u{FFFC}', "")))
        .collect()
}

fn says(e: &Engine) -> Vec<String> {
    told(e.undo.current(), false)
}

#[test]
fn a_press_in_a_box_of_the_open_header_goes_into_it() {
    for page in [0, 2] {
        let mut e = in_header(page);
        let doc = content(&e);
        let im = header_box(&mut e);
        assert_eq!((im.band, im.story_rid.as_str()), (HEADER, "h1"));
        let into = press(&e, &im, page, (9.0, 6.0));
        ok(&mut e, into.clone());
        assert_eq!(story(&e), (BOX, "h1:0@0".into(), page, HEADER));
        ok(&mut e, caret_to(0));
        let steps = depth(&e);
        ok(&mut e, typed("typed "));
        ok(&mut e, typed("here "));
        assert_eq!(says(&e)[0], format!("typed here {IN}"));
        assert_eq!(depth(&e), steps + 1, "one step");
        /* The caret is drawn in the box, on the page it was entered on. */
        let Event::SelectionChanged { caret, .. } = e.selection_changed() else {
            panic!("a selection");
        };
        let (x, y) = (caret.x - im.rect.x, caret.y - im.rect.y);
        assert!(x > 0.0 && x < im.rect.w, "{caret:?} in {:?}", im.rect);
        assert!(y >= 0.0 && y < im.rect.h, "{caret:?} in {:?}", im.rect);
        /* Beside it: the header, not the body. */
        let beside = press(&e, &im, page, (im.rect.w + 40.0, 4.0));
        ok(&mut e, beside);
        assert_eq!(story(&e), (HEADER, "h1".into(), page, None));
        ok(&mut e, Command::Undo);
        assert!(content(&e) == doc, "undo is exact");
    }
}

/// Only the boxes of the part being edited take a press, whichever lies on
/// top.
#[test]
fn a_press_reaches_the_boxes_of_the_edited_part_alone() {
    let mut e = in_header(0);
    let im = header_box(&mut e);
    ok(&mut e, Command::ExitHeaderFooter);
    let of_body = objects(&mut e).into_iter().find(|im| im.text_box);
    let of_body = of_body.expect("the body's box");
    assert_eq!(of_body.band, None);
    let onto = Command::MoveImage {
        path: of_body.path.clone(),
        at: of_body.at,
        offset_h_emu: 0,
        offset_v_emu: ((im.rect.y - of_body.frame_y) / e.scale()) as i64 * 12_700,
        story: Vec::new(),
    };
    ok(&mut e, onto);
    let cmd = press(&e, &im, 0, (9.0, 8.0));
    ok(&mut e, cmd.clone());
    assert_eq!(story(&e).1, "0@5", "from the body into its own box");
    ok(&mut e, enter(0));
    ok(&mut e, cmd);
    assert_eq!(story(&e).1, "h1:0@0", "from the header into its own");
    /* The other pages show the box, but the caret is on this one. */
    let elsewhere = press(&e, &im, 0, (9.0, 8.0));
    let Command::PlaceCaretAtPoint { at, .. } = elsewhere else {
        unreachable!()
    };
    assert!(e.text_box_at_point(1, at).is_none());
}

/// Escape and Enter, from the box in the box to the body and back.
#[test]
fn the_way_in_and_out() {
    let mut e = in_header(1);
    ok(&mut e, Command::ExitHeaderFooter);
    ok(&mut e, caret_to(3));
    ok(&mut e, enter(1));
    let doc = content(&e);
    let im = header_box(&mut e);
    ok(&mut e, select(&im));
    ok(&mut e, Command::StepIn);
    assert_eq!(story(&e), (BOX, "h1:0@0".into(), 1, HEADER));
    let inner = objects(&mut e).into_iter().find(|im| im.story.len() == 1);
    let inner = inner.expect("what stands in the box is listed");
    let named = (inner.band, inner.story_area, inner.story_rid.as_str());
    assert_eq!(named, (HEADER, BOX, "h1:0@0"));
    ok(&mut e, select(&inner));
    ok(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(story(&e).1, "h1:0@0/1@0", "Enter goes into its text");
    ok(&mut e, typed("!"));
    assert_eq!(told(e.undo.current(), true), ["inner!"]);
    ok(&mut e, Command::Undo);
    for (object, area, rid) in [
        (true, BOX, "h1:0@0"),
        (false, BOX, "h1:0@0"),
        (true, HEADER, "h1"),
        (false, HEADER, "h1"),
    ] {
        ok(&mut e, Command::StepOut);
        let now = story(&e);
        assert_eq!((now.0, now.1.as_str()), (area, rid));
        assert_eq!(e.object_is_selected(), object, "{rid}");
    }
    ok(&mut e, Command::StepOut);
    assert_eq!(story(&e).0, None);
    let caret = e.selection.as_ref().expect("a caret").caret.clone();
    assert_eq!(caret, bpos_top(0, 3), "where the body was left");
    assert!(content(&e) == doc);
}

/// The border of the outer box is there while the text of the inner one is
/// edited, and what is done to it is one step.
#[test]
fn the_box_is_an_object_while_its_text_is_edited() {
    let mut e = in_box(0);
    let im = header_box(&mut e);
    let steps = depth(&e);
    let resize = Command::ResizeImage {
        path: im.path.clone(),
        at: im.at,
        width_emu: 1_371_600,
        height_emu: 1_143_000,
        story: Vec::new(),
    };
    ok(&mut e, resize.clone());
    ok(&mut e, resize);
    assert_eq!(depth(&e), steps + 1);
    assert_eq!(story(&e).1, "h1:0@0", "still in its text");
    let now = header_box(&mut e);
    assert_eq!((now.width_emu, now.height_emu), (1_371_600, 1_143_000));
    let inner = objects(&mut e).into_iter().find(|im| im.story.len() == 1);
    let inner = inner.expect("the box in it");
    let moved = Command::MoveImage {
        path: inner.path.clone(),
        at: inner.at,
        offset_h_emu: 254_000,
        offset_v_emu: 127_000,
        story: inner.story.clone(),
    };
    ok(&mut e, moved);
    let there = objects(&mut e).into_iter().find(|im| im.story.len() == 1);
    assert_ne!(there.expect("still there").rect, inner.rect);
    ok(&mut e, select(&now));
    assert_eq!(story(&e).0, HEADER, "its border leads out");
    assert!(e.object_is_selected());
}

fn parts(bytes: &[u8]) -> Vec<(String, String)> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut out = Vec::new();
    for i in 0..zip.len() {
        let mut part = zip.by_index(i).expect("an entry");
        let mut raw = Vec::new();
        std::io::Read::read_to_end(&mut part, &mut raw).expect("its bytes");
        out.push((
            part.name().to_string(),
            String::from_utf8_lossy(&raw).into(),
        ));
    }
    out
}

/// Only the text that was typed is new, in the header's part.
#[test]
fn what_is_typed_is_saved_in_the_header_alone() {
    let file = saved(&mut engine_with(document()));
    let mut e = opened(file.clone());
    ok(&mut e, enter(0));
    let im = header_box(&mut e);
    ok(&mut e, select(&im));
    ok(&mut e, Command::StepIn);
    ok(&mut e, caret_to(0));
    ok(&mut e, typed("typed "));
    let bytes = saved(&mut e);
    let mut changed = Vec::new();
    for (was, now) in parts(&file).iter().zip(&parts(&bytes)) {
        assert_eq!(was.0, now.0);
        if was.1 != now.1 {
            changed.push((was.clone(), now.clone()));
        }
    }
    let [(was, now)] = changed.as_slice() else {
        let names: Vec<_> = changed.iter().map(|(was, _)| &was.0).collect();
        panic!("one part, not {names:?}");
    };
    assert!(was.0.starts_with("word/header"), "{}", was.0);
    /* Around the outer story nothing moved. */
    let ends = ["<w:txbxContent>", "</w:txbxContent>"];
    let front = |xml: &str| xml.split(ends[0]).next().map(str::to_string);
    let behind = |xml: &str| xml.rsplit(ends[1]).next().map(str::to_string);
    assert_eq!(front(&was.1), front(&now.1));
    assert_eq!(behind(&was.1), behind(&now.1));
    let back = opened(bytes);
    assert_eq!(says(&back), [format!("typed {IN}"), "second".into()]);
    assert_eq!(told(back.undo.current(), true), ["inner"]);
}

/// Undo and Redo keep the open box while the steps are its own, lead back into
/// it from the text, and stay in the header when a step takes it away.
#[test]
fn history_keeps_the_open_box() {
    let mut e = engine_with(document());
    ok(&mut e, caret_to(0));
    ok(&mut e, Command::SplitParagraph { at: None });
    ok(&mut e, enter(0));
    let im = header_box(&mut e);
    ok(&mut e, select(&im));
    ok(&mut e, Command::StepIn);
    ok(&mut e, typed("!"));
    ok(&mut e, Command::Undo);
    assert_eq!(story(&e), (BOX, "h1:0@0".into(), 0, HEADER));
    ok(&mut e, Command::Undo);
    assert_eq!(story(&e).0, None, "a step of the text");
    ok(&mut e, Command::Redo);
    ok(&mut e, Command::Redo);
    assert_eq!(says(&e)[1], "second!");
    assert_eq!(story(&e).1, "h1:0@0");
    /* The box goes and comes back. */
    ok(&mut e, Command::StepOut);
    let delete = Command::DeleteAtCaret {
        forward: true,
        by_word: false,
    };
    ok(&mut e, delete);
    ok(&mut e, Command::Undo);
    assert!(e.object_is_selected());
    ok(&mut e, Command::StepIn);
    ok(&mut e, Command::Redo);
    assert_eq!(story(&e), (HEADER, "h1".into(), 0, None));
    #[cfg(feature = "fuzz-native")]
    assert_eq!(e.check_invariants_for_fuzzing(), Ok(()));
}

/// The number of pages in front of the box is written shorter: the box moves,
/// and its text stays open, back and forth.
#[test]
fn an_update_of_the_fields_keeps_the_open_box() {
    let mut doc = document();
    let head = DocumentTree::from_blocks(vec![para("9999 pages")]);
    let mut head = with_box(&head, at(0, 4), vec![para(IN)]);
    if let Some(engine::Block::Paragraph(p)) = head.blocks.get_mut(0) {
        p.fields.push(engine::Field {
            start: 0,
            end: 4,
            instruction: "NUMPAGES".into(),
            span: None,
            source: None,
        });
    }
    doc.headers
        .insert("h1".into(), head.blocks.iter().cloned().collect());
    let mut e = engine_with(doc);
    ok(&mut e, Command::ExpandLayout { target_y: 1.0e6 });
    ok(&mut e, enter(1));
    let im = header_box(&mut e);
    ok(&mut e, select(&im));
    ok(&mut e, Command::StepIn);
    assert_eq!(story(&e), (BOX, "h1:0@4".into(), 1, HEADER));
    ok(&mut e, Command::UpdateFields);
    assert_eq!(story(&e), (BOX, "h1:0@1".into(), 1, HEADER));
    ok(&mut e, typed("!"));
    let text = |e: &Engine| {
        let blocks = e.story_blocks().expect("the box is open");
        blocks[0].as_paragraph().expect("text").text.clone()
    };
    assert_eq!(text(&e), format!("{IN}!"));
    ok(&mut e, Command::Undo);
    ok(&mut e, Command::Undo);
    assert_eq!(story(&e), (BOX, "h1:0@4".into(), 1, HEADER));
    assert_eq!(text(&e), IN);
}

/// What an IME composes stands in the box on every page with that header, and
/// is committed there.
#[test]
fn a_composition_shows_in_the_box() {
    let mut e = in_box(1);
    let doc = content(&e);
    ok(&mut e, Command::BeginComposition { at: None });
    let compose = Command::UpdateComposition {
        text: "\u{4F60}\u{597D}".into(),
        target_range: None,
    };
    ok(&mut e, compose);
    let shown = |e: &Engine| -> Vec<u32> {
        let snap = e.layout_snapshot.borrow();
        let pages = &snap.as_ref().expect("a layout").pages;
        let first = |page: &PageBox| {
            let mut floats = page.floats.iter();
            let f = floats.find(|f| matches!(f.anchor, layout::FloatAnchorRef::Header { .. }));
            let frame = f.expect("the header's box").text_box.as_deref();
            let Some(LayoutBlock::Paragraph(p)) = frame.expect("a box").blocks.first() else {
                panic!("a paragraph");
            };
            let runs = p.lines.iter().flat_map(|line| &line.runs);
            runs.map(|run| run.source_range.end).max().unwrap_or(0)
        };
        pages.iter().map(first).collect()
    };
    let long = (IN.len() + "\u{4F60}\u{597D}".len()) as u32;
    assert_eq!(shown(&e), vec![long; shown(&e).len()], "on every page");
    ok(&mut e, Command::EndComposition { commit: false });
    assert!(content(&e) == doc);
    ok(&mut e, Command::BeginComposition { at: None });
    let compose = Command::UpdateComposition {
        text: "\u{4F60}".into(),
        target_range: None,
    };
    ok(&mut e, compose);
    ok(&mut e, Command::EndComposition { commit: true });
    assert_eq!(says(&e)[0], format!("\u{4F60}{IN}"));
}

/// The event log alone does the same.
#[test]
fn a_recovery_goes_the_same_way() {
    let mut live = in_header(1);
    let im = header_box(&mut live);
    let snapshot = live.snapshot_bytes().expect("a snapshot");
    let into = press(&live, &im, 1, (9.0, 6.0));
    let beside = press(&live, &im, 1, (im.rect.w + 40.0, 4.0));
    let mut log_tail = Vec::new();
    for cmd in [
        into.clone(),
        typed("one "),
        beside,
        typed("two "),
        into,
        typed("three "),
        Command::StepOut,
        Command::StepIn,
        typed(" four"),
        Command::Undo,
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
    assert_eq!(story(&back), story(&live));
    let selected = |e: &Engine| e.selection.as_ref().map(|s| s.caret.clone());
    assert_eq!(selected(&back), selected(&live));
}

fn query(text: &str) -> bridge::FindQuery {
    bridge::FindQuery {
        text: text.into(),
        ..Default::default()
    }
}

#[test]
fn find_goes_into_the_box_and_replaces_there() {
    let mut e = engine_with(document());
    ok(&mut e, caret_to(0));
    let go = Command::GoToMatch {
        query: query("inner"),
        to: bridge::MatchTarget::Next,
    };
    ok(&mut e, go);
    assert_eq!(story(&e), (BOX, "h1:0@0/1@0".into(), 0, HEADER));
    let replace = Command::ReplaceMatch {
        query: query("inner"),
        replacement: "innermost".into(),
    };
    ok(&mut e, replace);
    assert_eq!(told(e.undo.current(), true), ["innermost"]);
    /* Everywhere, with the box open: the text in front of its anchor grows
    in the header, and the open box is still the same one. */
    ok(&mut e, Command::StepOut);
    ok(&mut e, Command::StepOut);
    ok(&mut e, typed("in "));
    let all = Command::ReplaceAllMatches {
        query: query("in"),
        replacement: "within".into(),
    };
    ok(&mut e, all);
    let now = story(&e);
    assert_eq!((now.0, now.1.as_str()), (BOX, "h1:0@0"));
    assert_eq!(says(&e)[0], "within the header");
    /* From there to the body's box. */
    let go = Command::GoToMatch {
        query: query("the body"),
        to: bridge::MatchTarget::Next,
    };
    ok(&mut e, go);
    assert_eq!(story(&e), (BOX, "0@5".into(), 0, None));
}

/// A tool of the header, pressed while the caret is in its box, is about the
/// header, and the box stays open.
#[test]
fn the_tools_of_the_header_work_in_its_box() {
    let mut e = in_box(0);
    let number = Command::InsertPageNumbers {
        area: Area::Header,
        place: bridge::PageNumberPlace::Center,
        with_count: false,
        role: None,
    };
    ok(&mut e, number);
    assert_eq!(story(&e).0, BOX);
    ok(&mut e, typed("typed "));
    let doc = e.undo.current();
    let header = StoryRef::of(StoryRoot::Header("h1".into()));
    let tree = doc.story_tree(&header).expect("the header");
    let (host, byte) = tree.text_box_addresses()[0].clone();
    let text = &tree.text_box_at(&host, byte).expect("the box").body[0];
    let text = text.as_paragraph().map(|p| p.text.as_str());
    assert_eq!(text, Some(format!("typed {IN}").as_str()));
    /* "Different first page" shows another header: that one is entered. */
    let title_page = Command::SetTitlePage {
        enabled: true,
        slot: None,
    };
    ok(&mut e, title_page);
    assert_eq!(story(&e).0, HEADER);
}

/// A header a later section takes over from the one before gets its own copy;
/// the caret stays in the box of the copy.
#[test]
fn an_unlinked_header_keeps_the_open_box() {
    let mut e = engine_with(document());
    let end = Command::SetSelection {
        range: BridgeLogicalRange {
            start: bpos_top(1, 2),
            end: bpos_top(1, 2),
        },
        caret: bpos_top(1, 2),
    };
    ok(&mut e, end);
    let cut = Command::InsertSectionBreak {
        at: None,
        kind: bridge::SectionBreakKind::NextPage,
    };
    ok(&mut e, cut);
    ok(&mut e, Command::ExpandLayout { target_y: 1.0e6 });
    let snap = e.layout_snapshot.borrow();
    let last = snap.as_ref().expect("a layout").pages.len() as u32 - 1;
    drop(snap);
    ok(&mut e, enter(last));
    let im = header_box(&mut e);
    ok(&mut e, select(&im));
    ok(&mut e, Command::StepIn);
    let shown = e.bridge_story_ref().expect("in the box");
    assert_eq!((shown.linked, shown.section_index), (true, 1));
    ok(&mut e, Command::SetHeaderFooterLink { linked: false });
    let shown = e.bridge_story_ref().expect("in the box");
    assert!(!shown.linked && shown.rid.ends_with(":0@0") && !shown.rid.starts_with("h1:"));
    ok(&mut e, typed("!"));
    assert_eq!(says(&e)[1], "second!", "the copy");
    assert_eq!(told_in(e.undo.current(), "h1", false)[1], "second");
    ok(&mut e, Command::SetHeaderFooterLink { linked: true });
    assert_eq!(story(&e), (HEADER, "h1".into(), last, None));
}

#[test]
fn what_is_typed_in_review_mode_is_recorded_and_rejected() {
    let mut e = in_box(0);
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    ok(&mut e, typed("new "));
    assert_eq!(says(&e)[0], format!("new {IN}"));
    let changes = e.undo.current().revision_entries().len();
    assert_eq!(changes, 1, "one change, in the header's box");
    ok(&mut e, Command::RejectAllRevisions);
    assert_eq!(says(&e)[0], IN);
    assert!(!e.undo.current().has_revisions());
}

#[test]
fn a_protected_document_refuses_the_text_of_the_box() {
    let mut doc = document();
    doc.settings.protection = Some(engine::DocumentProtection {
        edit: Some(engine::ProtectionEdit::ReadOnly),
        enforcement: true,
        ..Default::default()
    });
    let mut e = engine_with(doc);
    ok(&mut e, enter(0));
    let im = header_box(&mut e);
    let into = press(&e, &im, 0, (9.0, 6.0));
    ok(&mut e, into);
    let doc = content(&e);
    let evt = send(&mut e, typed("x"));
    assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
    assert!(content(&e) == doc);
    let evt = apply(&mut e, Command::StepOut);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}
