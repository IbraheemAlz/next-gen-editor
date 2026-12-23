//! Epic #555 — the TEXT rows of the cursor-behaviour matrix, driven
//! through real `Command`s on a laid-out engine (the clean-room cursor memo
//! `plans/cleanroom/memos/onlyoffice-cursor-memo.md`). The real-UI twin is
//! `ts/e2e/text-cursor-matrix.spec.ts`.
//!
//! * Row 2 (memo §1, §3) — the caret never rests inside a grapheme cluster
//!   and Left / Right step one cluster per press, ligatures included
//!   (`grapheme_slots`).
//! * Row 14 (memo §3, #570) — a field is atomic for the selection, not for
//!   the caret.
//! * Row 20 (memo §5) — Ctrl+Left / Ctrl+Right stop at three classes:
//!   text, punctuation, separators (`engine::words`, issue #598).
//! * Row 37 (memo §10) — an empty IME commit leaves the document and the
//!   selection as they were; a composition over a selection replaces it in
//!   the preview from its start (#571); a click while composing does not
//!   move the commit — it lands where it was composed, the caret stays at
//!   the click (#663).

use super::*;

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
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// An engine over `text` with the shell's Arabic default (Amiri, whose
/// ligatures are the cluster-wider-than-a-grapheme case) beside the Latin
/// face.
fn engine_for(text: &str) -> Engine {
    /* Issue #731 — `text` as typed into a new document. */
    let mut e = tests::test_engine_with_doc(seeded_document(text));
    let bytes = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf").to_vec();
    let font = LoadedFont::parse("test-arabic".to_string(), bytes).expect("amiri");
    e.fonts.insert("test-arabic".to_string(), Arc::new(font));
    e
}

fn caret_at(e: &mut Engine, offset: u32) {
    let p = bpos_top(0, offset);
    apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: p.clone(),
                end: p.clone(),
            },
            caret: p,
        },
    );
}

/// The collapsed caret after `cmd`.
fn caret_after(e: &mut Engine, cmd: Command) -> u32 {
    match apply(e, cmd) {
        Event::SelectionChanged { range, .. } => {
            assert_eq!(range.start, range.end, "a collapsed caret");
            range.start.offset
        }
        other => panic!("{other:?}"),
    }
}

fn press(e: &mut Engine, direction: MoveDirection) -> u32 {
    caret_after(
        e,
        Command::MoveCaret {
            direction,
            extend: false,
        },
    )
}

fn boundaries(text: &str) -> Vec<u32> {
    grapheme_slots::grapheme_boundaries(text)
}

/* ------------------------------------------------------------------ */
/* Row 2                                                               */

/// `كَتَبَّ`: three clusters (each letter with its harakat). Amiri shapes
/// `تَبَّ` as ONE ligature glyph, so the line used to offer caret stops at
/// 0, 4 and the end only — Left from 4 jumped over two clusters — and the
/// fatha glyph added a stop for the cluster byte at the far edge of its
/// base. Every stop is now a grapheme boundary, every boundary a stop.
#[test]
fn every_caret_stop_is_a_grapheme_boundary_and_a_ligature_is_split() {
    let text = "كَتَبَّ";
    let mut e = engine_for(text);
    let geom = e.document_geometry().expect("geometry");
    assert_eq!(geom.len(), 1);
    let line = &geom[0];
    assert!(line.rtl, "precondition: an RTL paragraph");
    let bounds = boundaries(text);
    assert_eq!(bounds, vec![0, 4, 8, 14]);
    let mut bytes: Vec<u32> = line.slots.iter().map(|s| s.byte).collect();
    bytes.sort_unstable();
    bytes.dedup();
    assert_eq!(bytes, bounds, "one stop per cluster boundary");
    /* Right-to-left: each later boundary sits further left. */
    let x = |b: u32| line.slots.iter().find(|s| s.byte == b).expect("stop").x;
    assert!(x(0) > x(4) && x(4) > x(8) && x(8) > x(14), "visual order");

    /* Left (logical forward in an RTL paragraph): one cluster per press. */
    caret_at(&mut e, 0);
    let walked: Vec<u32> = (0..3).map(|_| press(&mut e, MoveDirection::Left)).collect();
    assert_eq!(walked, vec![4, 8, 14]);
    let back: Vec<u32> = (0..3)
        .map(|_| press(&mut e, MoveDirection::Right))
        .collect();
    assert_eq!(back, vec![8, 4, 0]);
}

/// Decomposed accents in an LTR paragraph: `e` + U+0301 is one step, and
/// no stop sits between a base and its mark.
#[test]
fn a_base_and_its_combining_mark_are_one_caret_step() {
    let text = "e\u{301}te\u{301}";
    let mut e = engine_for(text);
    let bounds = boundaries(text);
    assert_eq!(bounds, vec![0, 3, 4, 7]);
    for line in e.document_geometry().expect("geometry") {
        for s in &line.slots {
            assert!(
                bounds.contains(&s.byte),
                "stop at {} is inside a cluster",
                s.byte
            );
        }
    }
    caret_at(&mut e, 0);
    let walked: Vec<u32> = (0..3)
        .map(|_| press(&mut e, MoveDirection::Right))
        .collect();
    assert_eq!(walked, vec![3, 4, 7]);
}

/// A click anywhere along the line (and past its ink) resolves to a
/// cluster boundary — never between a letter and its harakat, never inside
/// the ligature's middle cluster boundary's neighbours.
#[test]
fn a_click_never_lands_inside_a_cluster() {
    for text in [
        "كَتَبَّ",
        "e\u{301}te\u{301}",
        "a\u{1F469}\u{200D}\u{1F469}\u{200D}\u{1F467}b",
    ] {
        let mut e = engine_for(text);
        let bounds = boundaries(text);
        let geom = e.document_geometry().expect("geometry");
        let line = &geom[0];
        let (lo, hi) = line
            .slots
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), s| {
                (a.min(s.x), b.max(s.x))
            });
        let y = line.y_top + line.height / 2.0;
        let mut seen = std::collections::BTreeSet::new();
        let mut x = lo - 10.0;
        while x <= hi + 10.0 {
            let pos = match apply(
                &mut e,
                Command::HitTest {
                    at: BridgePoint { x, y },
                },
            ) {
                Event::HitResult { pos } => pos,
                other => panic!("{other:?}"),
            };
            assert!(
                bounds.contains(&pos.offset),
                "{text:?}: click at x={x} landed at {}",
                pos.offset
            );
            seen.insert(pos.offset);
            x += 1.0;
        }
        assert_eq!(
            seen.into_iter().collect::<Vec<_>>(),
            bounds,
            "{text:?}: every boundary is reachable by a click"
        );
    }
}

/* ------------------------------------------------------------------ */
/* Row 20                                                              */

fn forward_stops(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut off = 0;
    while off < text.len() {
        off = word_stop_forward(text, off);
        out.push(off);
    }
    out
}

fn backward_stops(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut off = text.len();
    while off > 0 {
        off = word_stop_backward(text, off);
        out.push(off);
    }
    out
}

/// Punctuation is a word stop of its own; separators are skipped after a
/// word (Ctrl+Right) and before one (Ctrl+Left).
#[test]
fn punctuation_is_its_own_word_stop() {
    assert_eq!(forward_stops("word, next"), vec![4, 6, 10]);
    assert_eq!(backward_stops("word, next"), vec![6, 4, 0]);
    /* A run of punctuation is one stop. */
    assert_eq!(forward_stops("wait... go"), vec![4, 8, 10]);
    assert_eq!(backward_stops("wait... go"), vec![8, 4, 0]);
    /* From inside a word: its end-side neighbours. */
    assert_eq!(word_stop_forward("word, next", 2), 4);
    assert_eq!(word_stop_backward("word, next", 8), 6);
    /* From inside the separators. */
    assert_eq!(word_stop_forward("a   b", 2), 4);
    assert_eq!(word_stop_backward("a   b", 3), 0);
}

/// UAX #29 keeps a contraction whole (the class model works on its
/// segments), a full stop ends a word even inside a number (issue #743:
/// `3` `.` `14 `), and an inline object is a word by itself.
#[test]
fn contractions_numbers_and_objects() {
    assert_eq!(forward_stops("isn't done"), vec![6, 10]);
    assert_eq!(forward_stops("3.14 pi"), vec![1, 2, 5, 7]);
    let obj = "a\u{FFFC}\u{FFFC}b";
    assert_eq!(forward_stops(obj), vec![1, 4, 7, 8]);
    assert_eq!(backward_stops(obj), vec![7, 4, 1, 0]);
}

/// No Arabic-specific rule: a tatweel and harakat are part of their word,
/// the Arabic comma is punctuation.
#[test]
fn arabic_tatweel_and_harakat_stay_inside_their_word() {
    let w1 = "كتـــاب";
    let w2 = "جدّيد";
    let text = format!("go {w1}، {w2} end");
    let b = |s: &str| s.len();
    assert_eq!(
        forward_stops(&text),
        vec![
            b("go "),
            b(&format!("go {w1}")),
            b(&format!("go {w1}، ")),
            b(&format!("go {w1}، {w2} ")),
            text.len(),
        ]
    );
    assert_eq!(
        backward_stops(&text),
        vec![
            b(&format!("go {w1}، {w2} ")),
            b(&format!("go {w1}، ")),
            b(&format!("go {w1}")),
            b("go "),
            0,
        ]
    );
}

/// Through the command: Ctrl+Right in an LTR paragraph, flipped in an RTL
/// one (Ctrl+Left walks logically forward there).
#[test]
fn word_moves_through_the_command_follow_the_classes_and_flip_in_rtl() {
    let mut e = engine_for("word, next");
    caret_at(&mut e, 0);
    let walked: Vec<u32> = (0..3)
        .map(|_| press(&mut e, MoveDirection::WordRight))
        .collect();
    assert_eq!(walked, vec![4, 6, 10]);

    let rtl = "كتـــاب جدّيد";
    let mut e = engine_for(rtl);
    caret_at(&mut e, 0);
    let mid = "كتـــاب ".len() as u32;
    assert_eq!(press(&mut e, MoveDirection::WordLeft), mid);
    assert_eq!(press(&mut e, MoveDirection::WordLeft), rtl.len() as u32);
    assert_eq!(press(&mut e, MoveDirection::WordRight), mid);
}

/// Ctrl+Backspace / Ctrl+Delete reach exactly as far as the word moves.
#[test]
fn word_deletion_uses_the_same_stops() {
    let mut e = engine_for("word, next");
    caret_at(&mut e, 0);
    apply(
        &mut e,
        Command::DeleteAtCaret {
            forward: true,
            by_word: true,
        },
    );
    assert_eq!(e.undo.current().nth_paragraph(0).unwrap().text, ", next");
    let mut e = engine_for("word, next");
    caret_at(&mut e, 6);
    apply(
        &mut e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: true,
        },
    );
    assert_eq!(e.undo.current().nth_paragraph(0).unwrap().text, "wordnext");
}

/* ------------------------------------------------------------------ */
/* Row 37                                                              */

/// An empty commit — the composed text emptied before the end, which is
/// what the shell now sends for a cancelled composition — leaves the
/// document and the selection exactly as they were before it began.
#[test]
fn an_empty_ime_commit_restores_the_text_and_the_selection() {
    let mut e = engine_for("Hello world!");
    let (a, b) = (bpos_top(0, 6), bpos_top(0, 11));
    apply(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: a.clone(),
                end: b.clone(),
            },
            caret: b.clone(),
        },
    );
    let depth = e.undo.depth();
    apply(&mut e, Command::BeginComposition { at: None });
    apply(
        &mut e,
        Command::UpdateComposition {
            text: "に".into(),
            target_range: None,
        },
    );
    apply(
        &mut e,
        Command::UpdateComposition {
            text: String::new(),
            target_range: None,
        },
    );
    match apply(&mut e, Command::EndComposition { commit: true }) {
        Event::SelectionChanged { range, .. } => {
            assert_eq!((range.start, range.end), (a, b), "the selection survives");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        e.undo.current().nth_paragraph(0).unwrap().text,
        "Hello world!"
    );
    assert_eq!(e.undo.depth(), depth, "no undo step");
}

/// The laid-out runs of body paragraph 0 WITH the live composition:
/// `(source range in the previewed text, underlined, struck)`.
fn preview_runs(e: &Engine) -> Vec<(std::ops::Range<u32>, bool, bool)> {
    let (pages, ..) = e.build_pages(e.scale(), true, None).expect("layout");
    let Some(LayoutBlock::Paragraph(p)) = pages[0].blocks.first() else {
        panic!("a paragraph");
    };
    let mut runs: Vec<_> = p
        .lines
        .iter()
        .flat_map(|l| l.runs.iter())
        .map(|r| {
            (
                r.source_range.clone(),
                r.attrs.underline.is_visible(),
                r.attrs.strike,
            )
        })
        .collect();
    runs.sort_by_key(|(r, ..)| r.start);
    runs
}

/// The end of the previewed text (every byte the paragraph lays out).
fn preview_len(e: &Engine) -> u32 {
    preview_runs(e)
        .iter()
        .map(|(r, ..)| r.end)
        .max()
        .unwrap_or(0)
}

/// The byte ranges of the runs with `pick` set, merged.
fn preview_ranges(e: &Engine, pick: impl Fn(bool, bool) -> bool) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for (r, underlined, struck) in preview_runs(e) {
        if !pick(underlined, struck) {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.1 == r.start => last.1 = r.end,
            _ => out.push((r.start, r.end)),
        }
    }
    out
}

fn select(e: &mut Engine, anchor: u32, caret: u32) {
    apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(0, anchor),
                end: bpos_top(0, caret),
            },
            caret: bpos_top(0, caret),
        },
    );
}

fn compose(e: &mut Engine, text: &str) -> Event {
    apply(
        e,
        Command::UpdateComposition {
            text: text.into(),
            target_range: None,
        },
    )
}

/// Issue #571 (memo §10: a composition REPLACES the selection) — composing
/// over `world` in `Hello world!` anchors at the selection's start and the
/// preview no longer lays the selected text out: no glyph for the replaced
/// range, the underlined composition in its place. The engine's selection
/// is untouched, so a cancel brings `world` back, still selected; a commit
/// is ONE undo step. In review mode the preview strikes the selection
/// behind the composed text, as the commit marks it.
#[test]
fn a_composition_over_a_selection_replaces_it_in_the_preview() {
    let mut e = engine_for("Hello world!");
    let at6 = bpos_top(0, 6);
    let start_caret = match apply(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: at6.clone(),
                end: at6.clone(),
            },
            caret: at6,
        },
    ) {
        Event::SelectionChanged { caret, .. } => caret,
        other => panic!("{other:?}"),
    };
    select(&mut e, 6, 11);
    let (replaces, caret) = match apply(&mut e, Command::BeginComposition { at: None }) {
        Event::CompositionUpdated {
            at,
            replaces,
            caret,
            ..
        } => {
            assert_eq!(at, bpos_top(0, 6), "anchored at the selection's start");
            (replaces, caret)
        }
        other => panic!("{other:?}"),
    };
    let replaces = replaces.expect("the selection is replaced");
    assert_eq!((replaces.start.offset, replaces.end.offset), (6, 11));
    let caret = caret.expect("the caret at the composition");
    assert!(
        (caret.x - start_caret.x).abs() < 0.5,
        "{caret:?} vs {start_caret:?}"
    );
    /* Composing has started: `world` is already gone from the preview. */
    assert_eq!(preview_len(&e), utf8_len("Hello !"));
    compose(&mut e, "日本");
    assert_eq!(
        preview_len(&e),
        utf8_len("Hello 日本!"),
        "no glyph for `world`"
    );
    assert_eq!(
        preview_ranges(&e, |u, _| u),
        vec![(6, 6 + utf8_len("日本"))],
        "the underlined composition sits where the selection was"
    );
    /* An empty / cancelled commit: `world` is back, still selected. */
    compose(&mut e, "");
    match apply(&mut e, Command::EndComposition { commit: true }) {
        Event::SelectionChanged { range, .. } => {
            assert_eq!((range.start.offset, range.end.offset), (6, 11));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(preview_len(&e), utf8_len("Hello world!"));
    assert_eq!(
        e.undo.current().nth_paragraph(0).unwrap().text,
        "Hello world!"
    );

    /* A commit replaces the selection as one undo step. */
    let depth = e.undo.depth();
    apply(&mut e, Command::BeginComposition { at: None });
    compose(&mut e, "日本");
    apply(&mut e, Command::EndComposition { commit: true });
    assert_eq!(
        e.undo.current().nth_paragraph(0).unwrap().text,
        "Hello 日本!"
    );
    assert_eq!(e.undo.depth(), depth + 1, "one undo step");
    apply(&mut e, Command::Undo);
    assert_eq!(
        e.undo.current().nth_paragraph(0).unwrap().text,
        "Hello world!"
    );

    /* Review mode: the selection stays on screen, struck, after the
    composed text — what the commit will produce. */
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    select(&mut e, 6, 11);
    apply(&mut e, Command::BeginComposition { at: None });
    compose(&mut e, "日本");
    let comp_end = 6 + utf8_len("日本");
    assert_eq!(preview_len(&e), utf8_len("Hello 日本world!"));
    assert_eq!(preview_ranges(&e, |_, s| s), vec![(comp_end, comp_end + 5)]);
    compose(&mut e, "");
    apply(&mut e, Command::EndComposition { commit: true });
    assert_eq!(
        e.undo.current().nth_paragraph(0).unwrap().text,
        "Hello world!"
    );
}

fn utf8_len(s: &str) -> u32 {
    s.len() as u32
}

/// Issues #571 / #598 — composing over a double-clicked word (the word and
/// the separator after it) previews what the commit produces: the commit
/// keeps that separator before the next word (`typing_replace_end`), so the
/// preview does not glue the composed text to it.
#[test]
fn a_composition_over_a_double_clicked_word_keeps_its_trailing_space() {
    let mut e = engine_for("one two three");
    select(&mut e, 4, 8);
    apply(&mut e, Command::BeginComposition { at: None });
    compose(&mut e, "X");
    assert_eq!(preview_len(&e), utf8_len("one X three"));
    apply(&mut e, Command::EndComposition { commit: true });
    assert_eq!(
        e.undo.current().nth_paragraph(0).unwrap().text,
        "one X three"
    );
}

/// Issue #571 — the header / footer band previews through the same splice:
/// composing over a selection in a header lays the band out without it.
#[test]
fn a_composition_over_a_header_selection_replaces_it_in_the_band() {
    let mut e = engine_for("Body");
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
        },
    );
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "Head words".into(),
        },
    );
    select(&mut e, 5, 10);
    apply(&mut e, Command::BeginComposition { at: None });
    compose(&mut e, "X");
    let (pages, ..) = e.build_pages(e.scale(), true, None).expect("layout");
    let band = pages[0].header.as_ref().expect("the header band");
    let Some(LayoutBlock::Paragraph(p)) = band.blocks.first() else {
        panic!("a band paragraph");
    };
    let end = p
        .lines
        .iter()
        .flat_map(|l| l.runs.iter())
        .map(|r| r.source_range.end)
        .max();
    assert_eq!(end, Some(utf8_len("Head X")), "`words` is not laid out");
}

/// The text of body paragraph `i`.
fn para_text(e: &Engine, i: u32) -> String {
    e.undo
        .current()
        .nth_paragraph(i)
        .expect("paragraph")
        .text
        .clone()
}

/// `(block, offset)` of both ends of a `SelectionChanged`'s range.
fn range_ends(evt: &Event) -> ((usize, u32), (usize, u32)) {
    let Event::SelectionChanged { range, .. } = evt else {
        panic!("{evt:?}");
    };
    let at = |p: &BridgeLogicalPos| {
        let block = match p.path.steps.first() {
            Some(bridge::PathStep::Block { idx }) => *idx as usize,
            other => panic!("{other:?}"),
        };
        (block, p.offset)
    };
    (at(&range.start), at(&range.end))
}

fn set_selection(e: &mut Engine, anchor: (usize, u32), caret: (usize, u32)) -> Event {
    let (a, c) = (
        bpos_top(anchor.0 as u32, anchor.1),
        bpos_top(caret.0 as u32, caret.1),
    );
    let (start, end) = ordered(a, c.clone());
    apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange { start, end },
            caret: c,
        },
    )
}

/// `Alpha beta` / `Gamma delta`.
fn two_paragraph_engine() -> Engine {
    let mut e = engine_for("Alpha betaGamma delta");
    caret_at(&mut e, 10);
    apply(
        &mut e,
        Command::SplitParagraph {
            at: Some(bpos_top(0, 10)),
        },
    );
    assert_eq!(
        (para_text(&e, 0), para_text(&e, 1)),
        ("Alpha beta".into(), "Gamma delta".into())
    );
    e
}

/// Issue #663 (memo §10: the composition works inside the run at the
/// caret) — a click ends a composition by blurring the hidden textarea, so
/// the shell's `PlaceCaretAtPoint` reaches the engine BEFORE the
/// `EndComposition` the browser's `compositionend` posts. The composed
/// text still lands where it was composed, as ONE undo step; the caret
/// stays at the click. Undo puts back the text and the caret the
/// composition started from; Redo the click's caret.
#[test]
fn a_click_while_composing_commits_where_it_was_composed() {
    let mut e = two_paragraph_engine();
    set_selection(&mut e, (0, 5), (0, 5));
    let depth = e.undo.depth();
    apply(&mut e, Command::BeginComposition { at: None });
    compose(&mut e, "日本");
    /* The click: the caret moves to `Gam|ma` while still composing. */
    set_selection(&mut e, (1, 3), (1, 3));
    /* The browser's compositionend, through the shell: the final text,
    then the commit. The update does not move the shell's caret back. */
    match compose(&mut e, "日本") {
        Event::CompositionUpdated {
            at,
            replaces,
            caret,
            ..
        } => {
            assert_eq!(at, bpos_top(0, 5), "still composing at Alpha|");
            assert!(replaces.is_none() && caret.is_none());
        }
        other => panic!("{other:?}"),
    }
    let end = apply(&mut e, Command::EndComposition { commit: true });
    assert_eq!(
        para_text(&e, 0),
        "Alpha日本 beta",
        "committed where composed"
    );
    assert_eq!(para_text(&e, 1), "Gamma delta", "nothing at the click");
    assert_eq!(range_ends(&end), ((1, 3), (1, 3)), "the caret at the click");
    assert_eq!(e.undo.depth(), depth + 1, "one undo step");

    let undone = apply(&mut e, Command::Undo);
    assert_eq!(para_text(&e, 0), "Alpha beta");
    assert_eq!(
        range_ends(&undone),
        ((0, 5), (0, 5)),
        "Undo restores the caret the composition started from"
    );
    let redone = apply(&mut e, Command::Redo);
    assert_eq!(para_text(&e, 0), "Alpha日本 beta");
    assert_eq!(range_ends(&redone), ((1, 3), (1, 3)));
}

/// Issue #663 — the click lands in the composition's own paragraph: after
/// the composition, the caret shifts past the committed text (it stays in
/// front of the same character); before it, it stays put.
#[test]
fn a_click_in_the_same_paragraph_keeps_its_character() {
    let mut e = engine_for("Hello world!");
    caret_at(&mut e, 2);
    apply(&mut e, Command::BeginComposition { at: None });
    compose(&mut e, "日本");
    caret_at(&mut e, 8);
    let end = apply(&mut e, Command::EndComposition { commit: true });
    assert_eq!(para_text(&e, 0), "He日本llo world!");
    let wo_r = 8 + utf8_len("日本");
    assert_eq!(
        range_ends(&end),
        ((0, wo_r), (0, wo_r)),
        "still in front of `r`"
    );

    let mut e = engine_for("Hello world!");
    caret_at(&mut e, 8);
    apply(&mut e, Command::BeginComposition { at: None });
    compose(&mut e, "日本");
    caret_at(&mut e, 2);
    let end = apply(&mut e, Command::EndComposition { commit: true });
    assert_eq!(para_text(&e, 0), "Hello wo日本rld!");
    assert_eq!(range_ends(&end), ((0, 2), (0, 2)));

    /* A drag that made a selection keeps it, shifted. */
    let mut e = engine_for("Hello world!");
    caret_at(&mut e, 0);
    apply(&mut e, Command::BeginComposition { at: None });
    compose(&mut e, "X");
    set_selection(&mut e, (0, 6), (0, 11));
    let end = apply(&mut e, Command::EndComposition { commit: true });
    assert_eq!(para_text(&e, 0), "XHello world!");
    assert_eq!(
        range_ends(&end),
        ((0, 7), (0, 12)),
        "`world` still selected"
    );
}

/// Issue #663 with #571 — composing over a selection replaces THAT
/// selection at the commit, not the one a click made meanwhile: `world` is
/// replaced, the caret stays at the click (a click inside the replaced
/// text lands after the committed text).
#[test]
fn a_click_while_composing_over_a_selection_replaces_the_composed_selection() {
    let mut e = engine_for("Hello world!");
    select(&mut e, 6, 11);
    apply(&mut e, Command::BeginComposition { at: None });
    compose(&mut e, "日本");
    caret_at(&mut e, 1);
    let end = apply(&mut e, Command::EndComposition { commit: true });
    assert_eq!(para_text(&e, 0), "Hello 日本!");
    assert_eq!(range_ends(&end), ((0, 1), (0, 1)));

    let mut e = engine_for("Hello world!");
    select(&mut e, 6, 11);
    apply(&mut e, Command::BeginComposition { at: None });
    compose(&mut e, "日本");
    caret_at(&mut e, 8);
    let end = apply(&mut e, Command::EndComposition { commit: true });
    assert_eq!(para_text(&e, 0), "Hello 日本!");
    let after = 6 + utf8_len("日本");
    assert_eq!(range_ends(&end), ((0, after), (0, after)));
}

/// Issue #663 — a composition whose story is no longer the edited one
/// (composing in the body, then the header is entered) is dropped: its
/// positions address the body, so committing them into the header would
/// write somewhere else entirely.
#[test]
fn a_composition_left_behind_by_a_story_switch_is_dropped() {
    let mut e = engine_for("Body text");
    caret_at(&mut e, 4);
    apply(&mut e, Command::BeginComposition { at: None });
    compose(&mut e, "X");
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
        },
    );
    let depth = e.undo.depth();
    apply(&mut e, Command::EndComposition { commit: true });
    assert_eq!(para_text(&e, 0), "Body text");
    assert_eq!(e.undo.depth(), depth, "nothing committed");
    assert!(e.composition.is_none());
}

/* ------------------------------------------------------------------ */
/* Row 14                                                              */

/// `Due 10/23/2026 done` with a DATE field over `10/23/2026` ([4, 14)).
fn date_field_engine() -> Engine {
    let doc = DocumentTree::from_text("Due  done").insert_field_at(
        engine::LogicalPos {
            path: engine::BlockPath::top(0),
            offset: 4,
        },
        "DATE",
        "10/23/2026",
    );
    tests::test_engine_with_doc(doc)
}

/// `(anchor, caret)` offsets after `cmd`.
fn selection_after(e: &mut Engine, cmd: Command) -> (u32, u32) {
    match apply(e, cmd) {
        Event::SelectionChanged { .. } => {
            let s = e.selection.as_ref().expect("selection");
            (s.anchor.offset, s.caret.offset)
        }
        other => panic!("{other:?}"),
    }
}

fn shift(direction: MoveDirection) -> Command {
    Command::MoveCaret {
        direction,
        extend: true,
    }
}

/// The paragraph's first field's result range.
fn first_field(e: &Engine) -> (u32, u32) {
    let f = &e.undo.current().nth_paragraph(0).unwrap().fields[0];
    (f.start, f.end)
}

/// Issue #570 (memo §3) — fields are atomic for SELECTION, not for the
/// caret: Right from just before a field lands one grapheme inside its
/// result, Ctrl+Right stops inside it at a word-class change, a click in
/// the result places a caret there, and typing there grows the field (the
/// memo says nothing about typing in a result; #43's rule — Word keeps a
/// field whose cached result you edit — stands). Shift+arrows still take
/// the field whole unless both ends stay inside it.
#[test]
fn a_field_is_atomic_for_selection_but_not_for_the_caret() {
    let mut e = date_field_engine();
    assert_eq!(first_field(&e), (4, 14));

    caret_at(&mut e, 4);
    assert_eq!(press(&mut e, MoveDirection::Right), 5, "into the result");
    assert_eq!(press(&mut e, MoveDirection::Right), 6);
    caret_at(&mut e, 4);
    assert_eq!(press(&mut e, MoveDirection::WordRight), 6, "`10` | `/`");

    /* Shift+Right from the same place takes the field whole. */
    caret_at(&mut e, 4);
    assert_eq!(
        selection_after(&mut e, shift(MoveDirection::Right)),
        (4, 14)
    );
    /* Both ends inside the result: a partial selection of it. */
    caret_at(&mut e, 6);
    assert_eq!(selection_after(&mut e, shift(MoveDirection::Right)), (6, 7));
    assert_eq!(selection_after(&mut e, shift(MoveDirection::Right)), (6, 8));
    /* The focus leaves the field: the anchor grows over it. */
    caret_at(&mut e, 13);
    assert_eq!(
        selection_after(&mut e, shift(MoveDirection::Right)),
        (4, 14)
    );

    /* A click inside the result places a caret. */
    let geom = e.document_geometry().expect("geometry");
    let line = &geom[0];
    let slot = line
        .slots
        .iter()
        .find(|s| s.byte == 9)
        .expect("a caret stop inside the result");
    let y = line.y_top + line.height / 2.0;
    let at = selection_after(
        &mut e,
        Command::PlaceCaretAtPoint {
            page: 0,
            at: BridgePoint { x: slot.x, y },
        },
    );
    assert_eq!(at, (9, 9), "a caret, not the field selected");
    /* Typing there edits the cached result; the field grows. */
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "X".into(),
        },
    );
    assert_eq!(
        e.undo.current().nth_paragraph(0).unwrap().text,
        "Due 10/23X/2026 done"
    );
    assert_eq!(first_field(&e), (4, 15));
}
