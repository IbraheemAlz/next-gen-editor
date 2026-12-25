//! Issue #865 — drop caps from the command to the page: the letter fills its
//! lines and the text goes around it (on the right for right-to-left text),
//! one undo step, the caret stays at its character, a save that keeps it, a
//! crash recovery that makes the same letter, and the refusals.

use super::*;
use bridge::{BridgeDropCap, DropCapKind, ErrorKind};
use layout::{LineBox, ParagraphBox};

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd.clone()));
    assert!(!matches!(evt, Event::Error { .. }), "{cmd:?}: {evt:?}");
    evt
}

const LATIN: &str = "Once upon a time there was a letter that wanted to be as tall as three lines \
of its paragraph. It moved into a frame of its own, the first three lines made room for it, and \
the lines below went back to the full width of the column, which is what a drop cap is for and \
what every reader of old books has seen a thousand times at the start of a chapter.";

const ARABIC: &str = "كان يا ما كان في قديم الزمان حرف أراد أن يكون بطول ثلاثة أسطر من فقرته. \
انتقل إلى إطار خاص به وأفسحت له الأسطر الثلاثة الأولى مكانا ثم عادت الأسطر التالية إلى عرض العمود \
الكامل وهذا هو الغرض من الحرف الاستهلالي الذي رآه كل قارئ للكتب القديمة ألف مرة في بداية كل فصل \
من فصول الكتاب الذي بين يديه وهو يقرأ على مهل.";

/// `before`, the paragraph under test (block 1), `after`.
fn engine(text: &str, shape: impl FnOnce(&mut engine::Paragraph)) -> Engine {
    let mut e = page_decor_tests::decor_engine(&format_docx::test_fixtures::drop_cap_docx());
    let amiri = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf");
    let amiri = LoadedFont::parse("amiri".to_owned(), amiri.to_vec()).expect("Amiri");
    e.fonts.insert("amiri".to_owned(), Arc::new(amiri));
    /* As the editor declares them: Latin text is not in the Arabic face. */
    let face = |script, id: &str| bridge::FontPriority {
        script,
        ids: vec![id.to_owned()],
    };
    let priorities = vec![
        face(bridge::Script::Latin, "test-latin"),
        face(bridge::Script::Common, "test-latin"),
        face(bridge::Script::Arabic, "amiri"),
    ];
    apply(&mut e, Command::SetFontPriority { priorities });
    let mut doc = DocumentTree::from_text("before");
    let mut p = doc.blocks[0].clone();
    let para = p.as_paragraph_mut().expect("a paragraph");
    para.text = text.to_owned();
    if text == ARABIC {
        right_to_left(para);
    }
    shape(para);
    doc.blocks.push_back(p);
    let mut after = doc.blocks[0].clone();
    after.as_paragraph_mut().expect("a paragraph").text = "after".to_owned();
    doc.blocks.push_back(after);
    e.undo = UndoStack::new(doc, 100);
    select(&mut e, bpos_top(1, 7), bpos_top(1, 7));
    e
}

fn right_to_left(p: &mut engine::Paragraph) {
    let rtl = Some(engine::TextDirection::Rtl);
    (p.props.direction, p.direct_overrides.direction) = (rtl, rtl);
}

fn select(e: &mut Engine, anchor: BridgeLogicalPos, caret: BridgeLogicalPos) {
    e.selection = Some(SelectionState {
        anchor,
        caret,
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
}

fn cap(kind: DropCapKind) -> BridgeDropCap {
    BridgeDropCap {
        kind,
        lines: 3,
        distance_pt: 3.6,
        font_family: None,
    }
}

fn set(at: u32, drop_cap: BridgeDropCap) -> Command {
    Command::SetDropCap {
        at: Some(bpos_top(at, 0)),
        drop_cap,
        measured: None,
    }
}

/// What the menu shows.
fn shown(e: &mut Engine) -> Option<BridgeDropCap> {
    match e.selection_changed() {
        Event::SelectionChanged { drop_cap, .. } => drop_cap,
        other => panic!("{other:?}"),
    }
}

fn ends(e: &Engine) -> (BridgeLogicalPos, BridgeLogicalPos) {
    let s = e.selection.as_ref().expect("a selection");
    (s.anchor.clone(), s.caret.clone())
}

fn pages_of(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

fn paragraphs(page: &PageBox) -> Vec<&ParagraphBox> {
    page.blocks
        .iter()
        .filter_map(LayoutBlock::as_paragraph)
        .collect()
}

/// Left and right edge of a line's text without the space it ends with.
fn ink(line: &LineBox) -> (f32, f32) {
    let glyphs = || line.runs.iter().flat_map(|r| &r.glyphs);
    let width: f32 = glyphs().map(|g| g.x_advance).sum();
    (line.origin.x, line.origin.x + width)
}

/// Where a line's first run stands, from the top of its paragraph: on the
/// line's baseline, moved by its `w:position`.
fn stands_at(line: &LineBox) -> f32 {
    line.origin.y + line.baseline - line.runs[0].attrs.baseline_shift_px
}

/// How tall a capital of the line's first run is.
fn capital(e: &Engine, line: &LineBox) -> f32 {
    let run = &line.runs[0];
    let fonts = e.font_stack(&e.layout_cfg.as_ref().expect("a config").font_id);
    let face = fonts.face(&run.font).expect("a face");
    face.metrics(run.attrs.px_size).cap_height
}

#[test]
fn the_letter_fills_its_lines_and_the_text_goes_around_it() {
    /* The mark of a right-to-left paragraph is in the taller Arabic face:
    that sizes its last line, not the letter. */
    for (text, rtl) in [(LATIN, false), (ARABIC, true), (LATIN, true)] {
        let mut e = engine(text, |p| {
            if rtl {
                right_to_left(p);
            }
        });
        let first = text.chars().next().expect("a letter").len_utf8() as u32;
        let depth = e.undo.depth();
        assert_eq!(shown(&mut e).map(|c| c.kind), Some(DropCapKind::None));

        apply(&mut e, set(1, cap(DropCapKind::Dropped)));
        assert_eq!(e.undo.depth(), depth + 1, "one step");
        assert_eq!(shown(&mut e), Some(cap(DropCapKind::Dropped)));
        assert_eq!(ends(&e).1, bpos_top(2, 7 - first), "the same character");

        let pages = pages_of(&e);
        let blocks = paragraphs(&pages[0]);
        let [_, frame, body, _] = blocks[..] else {
            panic!("{} paragraphs", blocks.len());
        };
        let letter = &frame.lines[0];
        let (left, right) = ink(letter);
        let column = body.size.width;
        let edge = if rtl { column - right } else { left };
        assert!(edge.abs() < 0.01, "at the leading edge, not {edge}");

        /* From the first line's capitals to the third line's baseline. */
        let baseline = frame.origin.y + stands_at(letter);
        let line = |i: usize| &body.lines[i];
        let base = |i: usize| body.origin.y + line(i).origin.y + line(i).baseline;
        assert!((baseline - base(2)).abs() < 0.01);
        let (top, capitals) = (
            baseline - capital(&e, letter),
            base(0) - capital(&e, line(0)),
        );
        assert!((top - capitals).abs() < 0.6, "{top} beside {capitals}");

        for i in 0..body.lines.len() {
            let (l, r) = ink(line(i));
            let gap = if rtl { left - r } else { l - right };
            assert_eq!(gap > 3.5, i < 3, "line {i}: {gap} from the letter");
        }
        assert!(body.lines.len() > 4);

        /* In the margin the text keeps its lines. */
        apply(&mut e, set(2, cap(DropCapKind::InMargin)));
        let pages = pages_of(&e);
        let blocks = paragraphs(&pages[0]);
        let (l, r) = ink(&blocks[1].lines[0]);
        let gap = if rtl { l - column } else { -r };
        assert!((gap - 3.6).abs() < 0.01, "{gap} in front of the column");
        assert!(blocks[2].lines[0].origin.x < 40.0 || !rtl);

        block_on(e.apply(Command::Undo));
        block_on(e.apply(Command::Undo));
        assert_eq!(e.undo.current().blocks.len(), 3);
        assert_eq!(ends(&e).1, bpos_top(1, 7));
    }
}

/// A text of fewer lines than its letter: the letter is no smaller, hangs from
/// the first line's capitals, and what follows runs beside it (issue #983).
#[test]
fn what_follows_a_short_text_runs_beside_the_letter() {
    let size = |e: &Engine, letter: &LineBox| capital(e, letter);
    let mut long = engine(LATIN, |_| {});
    apply(&mut long, set(1, cap(DropCapKind::Dropped)));
    let long_page = pages_of(&long).remove(0);
    let long_blocks = paragraphs(&long_page);
    let tall = size(&long, &long_blocks[1].lines[0]);
    let three_lines = 3.0 * long_blocks[2].lines[0].height;

    for (text, rtl) in [
        ("One line", false),
        ("One line", true),
        (&LATIN[..100], false),
    ] {
        let mut e = engine(text, |p| {
            if rtl {
                right_to_left(p);
            }
        });
        apply(&mut e, set(1, cap(DropCapKind::Dropped)));
        let pages = pages_of(&e);
        let blocks = paragraphs(&pages[0]);
        let [before, frame, body, after] = blocks[..] else {
            panic!("{} paragraphs", blocks.len());
        };
        assert!(body.lines.len() < 3, "{} lines", body.lines.len());
        let (letter, first) = (&frame.lines[0], &body.lines[0]);
        assert!(
            (size(&e, letter) - tall).abs() < 0.3,
            "{text}: another size"
        );

        let baseline = frame.origin.y + stands_at(letter);
        let top = baseline - capital(&e, letter);
        let capitals = body.origin.y + first.origin.y + first.baseline - capital(&e, first);
        assert!((top - capitals).abs() < 0.6, "{top} beside {capitals}");
        assert!(top > before.origin.y + before.size.height);
        /* It is as high as three lines, and what follows stands right below
        the text, beside it. */
        assert!((letter.height - three_lines).abs() < first.height);
        let gap = after.origin.y - body.origin.y - body.size.height;
        assert!(gap.abs() < 0.01, "{gap} below the text");
        let ((left, right), (l, r)) = (ink(letter), ink(&after.lines[0]));
        let gap = if rtl { left - r } else { l - right };
        assert!(gap > 3.5, "{gap} from the letter");

        /* In the margin it is in nobody's way. */
        apply(&mut e, set(2, cap(DropCapKind::InMargin)));
        let pages = pages_of(&e);
        let blocks = paragraphs(&pages[0]);
        let gap = blocks[3].origin.y - blocks[2].origin.y - blocks[2].size.height;
        assert!(gap.abs() < 0.01, "{gap} below the text");
    }
}

#[test]
fn an_alignment_does_not_move_the_letter_and_an_indent_does() {
    for alignment in [
        engine::Alignment::Start,
        engine::Alignment::Center,
        engine::Alignment::End,
        engine::Alignment::Justify,
        engine::Alignment::HighKashida,
    ] {
        for indent in [0, 720] {
            let mut e = engine(LATIN, |p| {
                p.props.alignment = Some(alignment);
                p.direct_overrides.alignment = Some(alignment);
                p.props.indent.start_twips = indent;
                p.direct_overrides.indent.start_twips = indent;
            });
            apply(&mut e, set(1, cap(DropCapKind::Dropped)));
            let pages = pages_of(&e);
            let blocks = paragraphs(&pages[0]);
            let (left, right) = ink(&blocks[1].lines[0]);
            assert!(
                (left - indent as f32 / 20.0).abs() < 0.01,
                "{alignment:?}: {left}"
            );
            for line in &blocks[2].lines[..3] {
                assert!(ink(line).0 > right + 3.5, "{alignment:?}");
            }
        }
    }
}

/// Issue #992 — the two paragraphs are one on the page: a page break before
/// either of them comes before the letter.
#[test]
fn a_page_break_before_the_paragraph_comes_before_its_letter() {
    let breaks = |p: &mut engine::Paragraph, on: bool| {
        p.props.page_break_before = Some(on);
        p.direct_overrides.page_break_before = Some(on);
    };
    let mut made = engine(LATIN, |p| breaks(p, true));
    assert_eq!(pages_of(&made).len(), 2);
    apply(&mut made, set(1, cap(DropCapKind::Dropped)));

    let of_file = |frame: bool, text: bool| {
        let mut e = engine(LATIN, |_| {});
        apply(&mut e, set(1, cap(DropCapKind::Dropped)));
        let mut doc = e.undo.current().clone();
        for (block, on) in [(1, frame), (2, text)] {
            breaks(doc.blocks[block].as_paragraph_mut().expect("text"), on);
        }
        e.undo = UndoStack::new(doc, 100);
        e
    };
    for (what, e) in [
        ("made here", made),
        ("on both", of_file(true, true)),
        ("on the text", of_file(false, true)),
        ("on the letter", of_file(true, false)),
    ] {
        let pages = pages_of(&e);
        let blocks: Vec<usize> = pages.iter().map(|p| p.blocks.len()).collect();
        assert_eq!(blocks, [1, 3], "{what}: before | letter, text, after");
        let blocks = paragraphs(&pages[1]);
        let (letter, text) = (blocks[0], blocks[1]);
        assert_eq!(letter.origin.y, text.origin.y, "{what}");
        assert!(text.lines[0].origin.x > 10.0, "{what}: beside the letter");
    }
}

#[test]
fn the_same_again_is_nothing_and_none_puts_the_letter_back() {
    let mut e = engine(LATIN, |_| {});
    let before = e.undo.current().blocks[1].clone();
    let mut wanted = cap(DropCapKind::Dropped);
    wanted.font_family = Some("amiri".to_owned());
    wanted.distance_pt = 7.213;
    /* No drop cap at a paragraph without one: nothing. */
    let depth = e.undo.depth();
    apply(&mut e, set(1, BridgeDropCap::default()));
    assert_eq!(e.undo.depth(), depth);

    select(&mut e, bpos_top(0, 2), bpos_top(2, 3));
    apply(&mut e, set(1, wanted.clone()));
    assert_eq!(e.undo.depth(), depth + 1);
    assert_eq!(ends(&e), (bpos_top(0, 2), bpos_top(3, 3)));
    for at in [1, 2] {
        apply(&mut e, set(at, wanted.clone()));
        assert_eq!(e.undo.depth(), depth + 1, "the same again");
    }
    select(&mut e, bpos_top(1, 1), bpos_top(1, 1));
    let shown_now = shown(&mut e).expect("a drop cap");
    assert_eq!(shown_now.font_family.as_deref(), Some("amiri"));
    assert_eq!(shown_now.distance_pt, 7.2, "whole twips");

    /* Saved, opened again: the same, and still nothing to change. */
    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("not saved");
    };
    let reopened = format_docx::read_docx(&bytes).expect("reopen").document;
    let mut other = engine(LATIN, |_| {});
    other.undo = UndoStack::new(reopened, 100);
    select(&mut other, bpos_top(2, 0), bpos_top(2, 0));
    assert_eq!(shown(&mut other), Some(shown_now.clone()));
    let step = other.undo.depth();
    apply(&mut other, set(2, wanted));
    assert_eq!(other.undo.depth(), step);

    apply(&mut e, set(2, BridgeDropCap::default()));
    assert_eq!(e.undo.depth(), depth + 2);
    assert_eq!(ends(&e).1, bpos_top(1, 1));
    let (was, now) = (
        before.as_paragraph().expect("a paragraph"),
        e.undo.current().blocks[1]
            .as_paragraph()
            .expect("a paragraph"),
    );
    assert_eq!(now.text, was.text);
    assert_eq!(now.spans, was.spans);
    assert_eq!(now.props, was.props);
    assert_eq!(e.undo.current().blocks.len(), 3);
}

#[test]
fn what_cannot_have_one_and_what_cannot_be_recorded_is_refused() {
    let refused = |e: &mut Engine, cmd: Command, kind: ErrorKind| {
        let (depth, doc) = (e.undo.depth(), e.undo.current().to_plain_text());
        let evt = block_on(e.apply(cmd));
        assert!(
            matches!(&evt, Event::Error { kind: Some(k), .. } if *k == kind),
            "{evt:?}"
        );
        assert_eq!(e.undo.depth(), depth);
        assert_eq!(e.undo.current().to_plain_text(), doc);
    };
    let mut e = engine(" starts with a space", |_| {});
    assert_eq!(shown(&mut e), None);
    refused(
        &mut e,
        set(1, cap(DropCapKind::Dropped)),
        ErrorKind::InvalidArgument,
    );
    /* Taking away what is not there is no error. */
    apply(&mut e, set(1, BridgeDropCap::default()));

    let mut e = engine(LATIN, |_| {});
    apply(&mut e, set(1, cap(DropCapKind::Dropped)));
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    for change in [BridgeDropCap::default(), cap(DropCapKind::InMargin)] {
        refused(&mut e, set(2, change), ErrorKind::CannotTrackChange);
    }
    apply(&mut e, set(2, cap(DropCapKind::Dropped)));
}

/// Backspace before the text and Delete behind the letter: the two are one
/// paragraph to the reader, so the letter goes back; the next press deletes.
#[test]
fn the_key_that_would_join_letter_and_text_puts_the_letter_back() {
    for (caret, forward, then) in [
        (bpos_top(2, 0), false, &LATIN[1..]),
        (bpos_top(1, 1), true, &LATIN.replacen('n', "", 1)[..]),
    ] {
        let mut e = engine(LATIN, |_| {});
        apply(&mut e, set(1, cap(DropCapKind::Dropped)));
        let depth = e.undo.depth();
        select(&mut e, caret.clone(), caret);
        let key = Command::DeleteAtCaret {
            forward,
            by_word: false,
        };
        let text = |e: &Engine| e.undo.current().paragraph_text(1).map(str::to_owned);
        apply(&mut e, key.clone());
        assert_eq!(text(&e).as_deref(), Some(LATIN));
        assert_eq!(ends(&e).1, bpos_top(1, 1), "behind the letter");
        assert_eq!(e.undo.depth(), depth + 1);
        apply(&mut e, key.clone());
        assert_eq!(text(&e).as_deref(), Some(then));
        assert_eq!(e.undo.depth(), depth + 2, "a step of its own");

        /* Not while the change would have to be recorded. */
        apply(&mut e, Command::Undo);
        apply(&mut e, Command::Undo);
        apply(&mut e, Command::ToggleTrackChanges { enabled: true });
        let evt = block_on(e.apply(key));
        assert!(
            matches!(
                &evt,
                Event::Error {
                    kind: Some(ErrorKind::CannotTrackChange),
                    ..
                }
            ),
            "{evt:?}"
        );
        assert_eq!(e.undo.current().blocks.len(), 4);
    }
}

/// A recovery replays the journal on an engine without fonts: the letter has
/// the size the live session gave it.
#[test]
fn a_replay_without_fonts_makes_the_same_letter() {
    let mut live = engine(LATIN, |_| {});
    let base = live.undo.current().clone();
    let mut journal = Vec::new();
    for cmd in [
        set(1, cap(DropCapKind::Dropped)),
        set(
            1,
            BridgeDropCap {
                lines: 5,
                ..cap(DropCapKind::InMargin)
            },
        ),
    ] {
        apply(&mut live, cmd.clone());
        let entry = live.journal_entry_for(&cmd, true);
        assert!(
            matches!(
                entry,
                Command::SetDropCap {
                    measured: Some(_),
                    ..
                }
            ),
            "{entry:?}"
        );
        journal.push(entry);
    }
    let mut cold = tests::test_engine_with_doc(DocumentTree::from_text(""));
    cold.undo = UndoStack::new(base, 100);
    cold.layout_cfg = None;
    cold.fonts.clear();
    for cmd in journal {
        block_on(cold.apply(cmd));
    }
    let blocks = |e: &Engine| engine::snapshot::encode(&e.undo.current().blocks).expect("encodes");
    assert!(blocks(&cold) == blocks(&live), "another letter");
}

/// Every line beside the letter is the text's own to click, to select a word
/// in and to walk to with the arrow keys; the letter is reached where it
/// stands, and nothing of it reaches into the lines above and below.
#[test]
fn the_text_beside_the_letter_is_clicked_and_walked_like_any_other() {
    for (text, rtl) in [(LATIN, false), (ARABIC, true)] {
        let mut e = engine(text, |p| {
            if rtl {
                right_to_left(p);
            }
            p.props.spacing.before_twips = 240;
        });
        apply(&mut e, set(1, cap(DropCapKind::Dropped)));
        let pages = pages_of(&e);
        let blocks = paragraphs(&pages[0]);
        let [before, frame, body, _] = blocks[..] else {
            panic!("{} paragraphs", blocks.len());
        };
        let (left, top) = (pages[0].margins.left, pages[0].body_top());
        let (letter_l, letter_r) = ink(&frame.lines[0]);
        let on_letter = left + (letter_l + letter_r) / 2.0;
        let line_y = |p: &ParagraphBox, i: usize| {
            top + p.origin.y + p.lines[i].origin.y + p.lines[i].height / 2.0
        };
        let line_x = |i: usize, part: f32| {
            let (l, r) = ink(&body.lines[i]);
            left + l + (r - l) * part
        };
        let click = |e: &mut Engine, x: f32, y: f32| {
            let at = BridgePoint { x, y };
            apply(e, Command::PlaceCaretAtPoint { page: 0, at });
            ends(e).1
        };
        let bytes = |i: usize| {
            let runs = || body.lines[i].runs.iter().map(|r| &r.source_range);
            let start = runs().map(|r| r.start).min().unwrap();
            (start, runs().map(|r| r.end).max().unwrap())
        };
        for i in 0..4 {
            for part in [0.05, 0.5, 0.95] {
                let at = click(&mut e, line_x(i, part), line_y(body, i));
                assert_eq!(at.path, bpos_top(2, 0).path, "line {i} at {part}");
                let (start, end) = bytes(i);
                assert!((start..=end).contains(&at.offset), "line {i}: {at:?}");
            }
        }
        /* Below the letter, at the same x, is the fourth line; above it the
        paragraph before; the gap above is shared as the lines below it. */
        for (y, block) in [
            (line_y(body, 0), 1),
            (line_y(body, 2), 1),
            (line_y(body, 3), 2),
            (line_y(before, 0), 0),
        ] {
            assert_eq!(click(&mut e, on_letter, y).path, bpos_top(block, 0).path);
        }
        let gap = top + body.origin.y - 3.0;
        assert_eq!(click(&mut e, line_x(0, 0.5), gap).path, bpos_top(2, 0).path);
        assert_eq!(click(&mut e, on_letter, gap).path, bpos_top(1, 0).path);

        /* Down from the paragraph above and back, over the middle. */
        let walk = |e: &mut Engine, direction| {
            apply(
                e,
                Command::MoveCaret {
                    direction,
                    extend: false,
                },
            );
            ends(e).1
        };
        click(&mut e, line_x(1, 0.5), line_y(body, 1));
        let first = walk(&mut e, MoveDirection::Up);
        assert_eq!(first.path, bpos_top(2, 0).path);
        assert!(first.offset <= bytes(0).1);
        assert_eq!(walk(&mut e, MoveDirection::Up).path, bpos_top(0, 0).path);
        assert_eq!(walk(&mut e, MoveDirection::Down).path, bpos_top(2, 0).path);
        let second = walk(&mut e, MoveDirection::Down);
        assert_eq!(second.path, bpos_top(2, 0).path);
        assert!(second.offset >= bytes(1).0);

        /* A selected letter is marked as high as the lines it stands beside. */
        let first = text.chars().next().unwrap().len_utf8() as u32;
        select(&mut e, bpos_top(1, 0), bpos_top(1, first));
        let Event::SelectionChanged { rects, .. } = e.selection_changed() else {
            panic!("a selection");
        };
        let [mark] = rects.as_slice() else {
            panic!("{rects:?}");
        };
        let edge = |i: usize| top + body.origin.y + body.lines[i].origin.y;
        assert!((mark.y - edge(0)).abs() < 0.01, "{mark:?}");
        assert!((mark.y + mark.h - edge(2) - body.lines[2].height).abs() < 0.01);
    }
}

/// Issue #1268 — the word that is selected is dropped as a whole, in one step,
/// and a recovery that has no fonts makes the same of it. A place somebody
/// names takes one letter, whatever is selected.
#[test]
fn a_selected_word_is_dropped_as_a_whole() {
    let word = "كان".len();
    let texts = |e: &Engine| -> Vec<String> {
        let doc = e.undo.current();
        let all = 0..doc.blocks.len();
        all.map(|i| doc.nth_paragraph(i as u32).unwrap().text.clone())
            .collect()
    };
    let mut e = engine(ARABIC, |_| {});
    let base = e.undo.current().clone();
    let depth = e.undo.depth();
    /* Ctrl+Shift+arrow takes the space along. */
    let (from, to) = (bpos_top(1, 0), bpos_top(1, word as u32 + 1));
    select(&mut e, from.clone(), to.clone());
    let live = Command::SetDropCap {
        at: None,
        drop_cap: cap(DropCapKind::Dropped),
        measured: None,
    };
    apply(&mut e, live.clone());
    let capped = texts(&e);
    assert_eq!(capped, ["before", "كان", &ARABIC[word..], "after"]);
    assert_eq!(e.undo.depth(), depth + 1);
    assert_eq!(ends(&e), (bpos_top(2, 0), bpos_top(2, 0)));
    let pages = pages_of(&e);
    assert_eq!(paragraphs(&pages[0])[1].lines.len(), 1, "on one line");

    let entry = e.journal_entry_for(&live, true);
    let mut cold = tests::test_engine_with_doc(DocumentTree::from_text(""));
    cold.undo = UndoStack::new(base, 100);
    cold.layout_cfg = None;
    cold.fonts.clear();
    select(&mut cold, from.clone(), to.clone());
    block_on(cold.apply(entry));
    assert_eq!(texts(&cold), capped);

    apply(&mut e, Command::Undo);
    assert_eq!(texts(&e)[1], ARABIC);
    select(&mut e, from, to);
    apply(&mut e, set(1, cap(DropCapKind::Dropped)));
    assert_eq!(texts(&e)[1], "ك", "a place of its own");
}
