//! Issue #922 — what one keystroke costs in a long document, and where the
//! time goes. Timing harnesses only, all ignored: the equality proofs live
//! in `incremental_layout_tests`, the browser numbers in `tools/perf`.
//!
//! `cargo test -p engine-wasm --release --lib profile_long_document -- --ignored --nocapture`

use super::*;
use bridge::MoveDirection;
use std::time::Instant;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

/// Milliseconds `f` took, with its answer.
fn timed<T>(f: impl FnOnce() -> T) -> (f64, T) {
    let t = Instant::now();
    let v = f();
    (t.elapsed().as_secs_f64() * 1000.0, v)
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
}

/// One client command as the worker runs it: the dispatch, then what every
/// document change is followed by (`handleClientCommand`): the screen-reader
/// delta and the comment highlights. Answers (command, broadcasts) in ms.
fn keystroke(e: &mut Engine, cmd: Command) -> (f64, f64) {
    let before = e.document_mutation_seq();
    let (ms, evt) = timed(|| block_on(e.apply(cmd)));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    let (after, ()) = timed(|| {
        if e.document_mutation_seq() != before {
            std::hint::black_box(e.build_a11y_delta());
        }
        std::hint::black_box(e.comment_highlights_event());
    });
    (ms, after)
}

/// The perf fixture as the shell lays it out.
fn shell_engine(label: &str) -> Engine {
    in_the_shell(paragraph_cache_tests::perf_fixture(label))
}

/// A document as the shell lays it out: its faces, its default size, its scale
/// at one device pixel per CSS pixel.
fn in_the_shell(doc: DocumentTree) -> Engine {
    let mut e = paragraph_cache_tests::shell_font_engine(doc);
    let shell = RenderConfig::shell_default();
    let cfg = e.layout_cfg.as_mut().expect("a layout config");
    cfg.px_size = shell.px_size;
    cfg.line_height = shell.line_height;
    cfg.scale = shell.scale;
    cfg.base_scale = shell.base_scale;
    e
}

fn place_caret(e: &mut Engine, block: u32, offset: u32) {
    e.selection = Some(SelectionState {
        anchor: bpos_top(block, offset),
        caret: bpos_top(block, offset),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
}

fn insert(text: &str) -> Command {
    Command::InsertText {
        at: None,
        text: text.to_string(),
    }
}

fn arrow(direction: MoveDirection) -> Command {
    Command::MoveCaret {
        direction,
        extend: false,
    }
}

/// What [`rows_of`] measures.
const KEYS: [&str; 8] = [
    "letter",
    "arrow",
    "Enter",
    "Backspace",
    "undo",
    "click",
    "drag",
    "composing",
];

/// Letter, arrow, Enter, Backspace, undo where the caret is, then a click on
/// page `page` and one step of a drag from there (issue #1144), and a letter
/// more of a word an input method composes: the median of each, as (command +
/// broadcasts).
fn rows_of(e: &mut Engine, rounds: usize, page: usize) -> String {
    let page = page as u32;
    let mut rows: [Vec<(f64, f64)>; KEYS.len()] = Default::default();
    for round in 0..rounds {
        let caret = e.selection.clone();
        rows[0].push(keystroke(e, insert("x")));
        rows[1].push(keystroke(e, arrow(MoveDirection::Right)));
        rows[2].push(keystroke(e, Command::SplitParagraph { at: None }));
        rows[3].push(keystroke(
            e,
            Command::DeleteAtCaret {
                forward: false,
                by_word: false,
            },
        ));
        rows[4].push(keystroke(e, Command::Undo));
        keystroke(e, Command::BeginComposition { at: None });
        for text in ["k", "ka"] {
            let (text, target_range) = (text.to_string(), None);
            let update = Command::UpdateComposition { text, target_range };
            rows[7].push(keystroke(e, update));
        }
        keystroke(e, Command::EndComposition { commit: false });
        let at = |down: f32| bridge::Point {
            x: 200.0,
            y: 160.0 + 20.0 * round as f32 + down,
        };
        let click = Command::PlaceCaretAtPoint { page, at: at(0.0) };
        rows[5].push(keystroke(e, click));
        let drag = Command::ExtendSelectionToPoint { page, at: at(90.0) };
        rows[6].push(keystroke(e, drag));
        e.selection = caret;
    }
    medians(&rows)
}

/// The median of each of `rows`, as (command + broadcasts).
fn medians(rows: &[Vec<(f64, f64)>]) -> String {
    let cells = rows.iter().map(|r| {
        let cmd = median(r.iter().map(|x| x.0).collect());
        let after = median(r.iter().map(|x| x.1).collect());
        format!("{:>18}", format!("{cmd:>8.2} + {after:>6.2}"))
    });
    cells.collect::<Vec<_>>().join(" ")
}

/// A table of 5,000 rows: the caret in front of it, and in its middle.
#[test]
#[ignore = "manual timing harness, not a correctness gate"]
fn profile_long_table() {
    for whole in [false, true] {
        for row in [None, Some(20), Some(2500)] {
            let mut e = shell_engine("table-5000r");
            if whole {
                e.lazy_layout.min_target_y = 1.0e9;
            }
            block_on(e.apply(arrow(MoveDirection::Right)));
            e.build_a11y_delta();
            let caret = match row {
                None => bpos_top(0, 3),
                Some(r) => BridgeLogicalPos {
                    path: BridgeBlockPath {
                        steps: vec![
                            bridge::PathStep::Block { idx: 1 },
                            bridge::PathStep::Cell { row: r, col: 1 },
                            bridge::PathStep::Block { idx: 0 },
                        ],
                    },
                    offset: 2,
                },
            };
            place_caret(&mut e, 0, 0);
            if let Some(s) = e.selection.as_mut() {
                (s.anchor, s.caret) = (caret.clone(), caret);
            }
            let pages = e.layout_snapshot.borrow().as_ref().map(|s| s.pages.len());
            let cells = rows_of(&mut e, 5, 0);
            eprintln!("whole={whole:<5} row={row:?} pages={pages:?}  {cells}");
        }
    }
}

/// The rows of the report table ([`KEYS`]) on a page behind the middle of
/// what is laid out, with the first pages only and with every page laid out:
/// of plain text, and of the same text with a picture, 300 comments and a
/// tracked change on its first and on its last page, in two views.
#[test]
#[ignore = "manual timing harness, not a correctness gate"]
fn profile_long_document() {
    const ROUNDS: usize = 9;
    use bridge::MarkupView::{AllMarkup, SimpleMarkup};
    let head = KEYS.map(|k| format!("{k:>18}")).join(" ");
    eprintln!(
        "{:<24} {:<12} {:>6}  {head}",
        "fixture", "laid out", "pages"
    );
    for (label, view) in [
        ("50p", AllMarkup),
        ("500p", AllMarkup),
        ("review-500p", AllMarkup),
        ("review-500p", SimpleMarkup),
    ] {
        for whole in [false, true] {
            let mut e = shell_engine(label);
            if whole {
                e.lazy_layout.min_target_y = 1.0e9;
            }
            block_on(e.apply(Command::SetMarkupView { view }));
            block_on(e.apply(arrow(MoveDirection::Right)));
            e.build_a11y_delta();
            let (pages, page, at) = {
                let snap = e.layout_snapshot.borrow();
                let s = snap.as_ref().expect("laid out");
                let page = s.page_paths.len() * 4 / 5;
                let top = s.page_paths[page.min(s.page_paths.len() - 1)]
                    .first()
                    .and_then(EngineBlockPath::last_block_index)
                    .unwrap_or(0);
                (s.pages.len(), page, top)
            };
            place_caret(&mut e, at, 5);
            let cells = rows_of(&mut e, ROUNDS, page);
            eprintln!(
                "{:<24} {:<12} {pages:>6}  {cells}",
                format!(
                    "{label} {}",
                    if view == SimpleMarkup { "simple" } else { "" }
                ),
                if whole { "all pages" } else { "first pages" },
            );
        }
    }
}

/// Issue #1293 — a letter typed at the end of a paragraph of 630 letters: in
/// words, and as one word that goes over all its lines.
#[test]
#[ignore = "manual timing harness, not a correctness gate"]
fn profile_a_letter_in_a_long_word() {
    let words = "the quick brown fox jumps over a lazy dog ".repeat(15);
    let word = words.replace(' ', "x");
    for (what, text) in [("in words", words), ("one word", word)] {
        let end = text.len() as u32;
        let mut e = in_the_shell(DocumentTree::from_paragraphs([text]));
        place_caret(&mut e, 0, end);
        let key = |_| {
            let (command, broadcasts) = keystroke(&mut e, insert("x"));
            command + broadcasts
        };
        let ms = median((0..60).map(key).collect());
        println!("a letter at the end of 630, {what}: {ms:.2} ms");
    }
}

/// Issue #1337 — a letter and Backspace in a footnote and in a header of 500
/// pages, with the first pages only and with every page laid out.
#[test]
#[ignore = "manual timing harness, not a correctness gate"]
fn profile_a_letter_beside_the_text() {
    let note = Command::InsertFootnote {
        at: Some(bpos_top(1, 0)),
    };
    let header = Command::EnterHeaderFooter {
        page: 0,
        area: bridge::HeaderFooterArea::Header,
        slot: None,
    };
    for (name, enter) in [("footnote", note), ("header", header)] {
        for whole in [false, true] {
            let mut e = shell_engine("500p");
            if whole {
                e.lazy_layout.min_target_y = 1.0e9;
            }
            place_caret(&mut e, 0, 0);
            keystroke(&mut e, enter.clone());
            keystroke(&mut e, insert("some words"));
            let mut rows = [Vec::new(), Vec::new()];
            for _ in 0..9 {
                rows[0].push(keystroke(&mut e, insert("x")));
                let delete = Command::DeleteAtCaret {
                    forward: false,
                    by_word: false,
                };
                rows[1].push(keystroke(&mut e, delete));
            }
            let pages = e.layout_snapshot.borrow().as_ref().map(|s| s.pages.len());
            eprintln!("{name:<9} whole={whole:<5} {pages:?}  {}", medians(&rows));
        }
    }
}

/// The parts of one keystroke, each called on its own over the same state.
#[test]
#[ignore = "manual timing harness, not a correctness gate"]
fn profile_long_document_parts() {
    for label in ["50p", "500p"] {
        let mut e = shell_engine(label);
        e.lazy_layout.min_target_y = 1.0e9;
        block_on(e.apply(arrow(MoveDirection::Right)));
        let scale = e.scale();
        let best = |f: &mut dyn FnMut()| {
            (0..5)
                .map(|_| timed(&mut *f).0)
                .fold(f64::INFINITY, f64::min)
        };
        let doc = e.undo.current().clone();
        eprintln!("== {label}: {} blocks", doc.blocks.len());
        let row = |name: &str, ms: f64| eprintln!("   {name:<44} {ms:>9.3} ms");
        row(
            "build_pages (warm caches)",
            best(&mut || {
                std::hint::black_box(e.build_pages(scale, true, Some(1.0e9)).is_ok());
            }),
        );
        row(
            "  note_markers",
            best(&mut || {
                std::hint::black_box(doc.note_markers());
            }),
        );
        row(
            "  effective_sections",
            best(&mut || {
                std::hint::black_box(doc.effective_sections());
            }),
        );
        let sections = doc.effective_sections();
        row(
            "  page_texts::Asked::of",
            best(&mut || {
                std::hint::black_box(page_texts::Asked::of(&doc, &sections, None).total);
            }),
        );
        {
            let snap = e.layout_snapshot.borrow();
            let pages = &snap.as_ref().expect("laid out").pages;
            row(
                "  clone of the pages",
                best(&mut || {
                    std::hint::black_box(pages.clone());
                }),
            );
            row(
                "  geometry_fingerprint",
                best(&mut || {
                    std::hint::black_box(layout::geometry_fingerprint(pages));
                }),
            );
            let gap = render::scene::PAGE_GAP_PT * scale;
            row(
                "build_document_scene",
                best(&mut || {
                    std::hint::black_box(render::scene::build_document_scene(pages, gap));
                }),
            );
            let old: Vec<_> = pages
                .iter()
                .map(render::scene::build_single_page_scene)
                .collect();
            row(
                "build_single_page_scene x pages",
                best(&mut || {
                    for p in pages {
                        std::hint::black_box(render::scene::build_single_page_scene(p));
                    }
                }),
            );
            let new: Vec<_> = pages
                .iter()
                .map(render::scene::build_single_page_scene)
                .collect();
            row(
                "display list == display list x pages",
                best(&mut || {
                    std::hint::black_box(old == new);
                }),
            );
        }
        row(
            "body_lines",
            best(&mut || {
                std::hint::black_box(e.body_lines(|_| None).is_ok());
            }),
        );
        row(
            "document_geometry",
            best(&mut || {
                std::hint::black_box(e.document_geometry().is_ok());
            }),
        );
        row(
            "selection_changed",
            best(&mut || {
                std::hint::black_box(e.selection_changed());
            }),
        );
        row(
            "build_a11y_nodes",
            best(&mut || {
                std::hint::black_box(e.build_a11y_nodes());
            }),
        );
        let nodes = e.build_a11y_nodes();
        let again = e.build_a11y_nodes();
        row(
            "diff_a11y of two equal trees",
            best(&mut || {
                std::hint::black_box(a11y_delta::diff_a11y(&nodes, &again));
            }),
        );
        row(
            "comment_highlights_event",
            best(&mut || {
                std::hint::black_box(e.comment_highlights_event());
            }),
        );
    }
}

/// One kind of keystroke over and over, for a sampling profiler:
/// `KEY=letter|arrow|enter|backspace|undo|down DOC=500p ALL=1 ROUNDS=40`.
#[test]
#[ignore = "manual profiling loop, not a correctness gate"]
fn profile_one_key() {
    let var = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
    let mut e = shell_engine(&var("DOC", "500p"));
    if var("ALL", "1") == "1" {
        e.lazy_layout.min_target_y = 1.0e9;
    }
    block_on(e.apply(arrow(MoveDirection::Right)));
    e.build_a11y_delta();
    let blocks = e.undo.current().blocks.len() as u32;
    let at = var("AT", "").parse().unwrap_or(blocks * 4 / 5);
    place_caret(&mut e, at, 5);
    let backspace = || Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    };
    let rounds: usize = var("ROUNDS", "40").parse().expect("a number");
    let key = var("KEY", "letter");
    let mut times = Vec::new();
    for _ in 0..rounds {
        let (cmd, after) = match key.as_str() {
            "letter" => keystroke(&mut e, insert("x")),
            "arrow" => keystroke(&mut e, arrow(MoveDirection::Right)),
            "down" => keystroke(&mut e, arrow(MoveDirection::Down)),
            "enter" => keystroke(&mut e, Command::SplitParagraph { at: None }),
            "backspace" => {
                /* Joins the paragraph with the one before it. */
                place_caret(&mut e, at, 0);
                keystroke(&mut e, backspace())
            }
            "undo" => {
                block_on(e.apply(insert("x")));
                e.build_a11y_delta();
                keystroke(&mut e, Command::Undo)
            }
            other => panic!("KEY={other}"),
        };
        times.push(cmd + after);
    }
    eprintln!("{key}: median {:.2} ms", median(times));
}
