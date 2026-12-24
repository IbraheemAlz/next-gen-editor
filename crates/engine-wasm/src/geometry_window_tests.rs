//! Issue #922 — the lines of a few pages answer like the lines of all pages.
//!
//! Every question a command asks of the line geometry is asked twice of random
//! documents: of the pages the command picks and of the whole document.

use super::*;
use crate::tests::test_engine_with_doc;
use crate::varied_documents::{Rng, With, varied_document};
use lazy_nav::line_at_depth;

/// The seeds of a test; `SEEDS=200` tries that many from there.
fn more(seeds: std::ops::Range<u64>) -> std::ops::Range<u64> {
    let many = std::env::var("SEEDS")
        .ok()
        .and_then(|n| n.parse::<u64>().ok());
    seeds.start..many.map_or(seeds.end, |n| seeds.start + n)
}

/// A random document, laid out to its end.
fn laid_out(seed: u64, with: With) -> (Engine, Rng) {
    let mut rng = Rng::new(seed);
    let doc = varied_document(&mut rng, 30, with);
    let mut e = test_engine_with_doc(doc);
    e.lazy_layout.min_target_y = 1.0e9;
    (e, rng)
}

/// A caret stop of any line.
fn stop(rng: &mut Rng, all: &[LineGeom]) -> BridgeLogicalPos {
    let line = rng.pick(all);
    let offset = match line.slots.len() {
        0 => line.start_byte,
        n => line.slots[rng.below(n)].byte,
    };
    BridgeLogicalPos {
        path: line.path.clone(),
        offset,
    }
}

/// Every number of a line, so nearly equal is not equal.
fn all_of(line: Option<&LineGeom>) -> String {
    format!("{line:?}")
}

#[test]
fn a_caret_finds_the_same_line_in_its_pages_as_in_all() {
    for seed in more(0..2) {
        /* [`reachable_at_x`] takes a table cell for as wide as its parts are
        apart: with a row cut between two columns, or a header row repeated
        in both, the lines of the other pages are in the way. */
        let with = With {
            columns: seed % 2 == 0,
            tables: seed % 2 == 1,
            ..With::EVERYTHING
        };
        let (mut e, mut rng) = laid_out(seed, with);
        let all = e.document_geometry().expect("all lines");
        for _ in 0..10 {
            let caret = stop(&mut rng, &all);
            for hint in [LineHint::Following, LineHint::Preceding] {
                e.caret_line_hint = hint;
                let near = e.geometry_at_caret(&caret).expect("lines");
                assert!(near.len() <= all.len());
                let cur = caret_line(&all, &caret, hint);
                assert_eq!(
                    all_of(caret_line(&near, &caret, hint)),
                    all_of(cur),
                    "seed {seed}: {caret:?}"
                );
                let Some(cur) = cur else { continue };
                let ideal = slot_x_for_byte(cur, caret.offset);
                for up in [false, true] {
                    let near = e.geometry_beside_caret(&caret, None, up).expect("lines");
                    let from = caret_line(&near, &caret, hint).expect("the caret's line");
                    assert_eq!(
                        all_of(vertical_target(&near, from, ideal, up)),
                        all_of(vertical_target(&all, cur, ideal, up)),
                        "seed {seed}: {caret:?} up {up}"
                    );
                    let step = 40.0 * (1 + rng.below(60)) as f32;
                    let y = if up {
                        cur.y_top - step
                    } else {
                        cur.y_top + step
                    };
                    let near = e
                        .geometry_at_depth(y, cur.y_top, ideal, !up)
                        .expect("lines");
                    assert_eq!(
                        all_of(line_at_depth(&near, y, cur.y_top, ideal, !up)),
                        all_of(line_at_depth(&all, y, cur.y_top, ideal, !up)),
                        "seed {seed}: {caret:?} to {y}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_point_finds_the_same_place_in_its_pages_as_in_all() {
    for seed in more(10..12) {
        let (e, mut rng) = laid_out(seed, With::EVERYTHING);
        let all = e.document_geometry().expect("all lines");
        let depth = all.iter().fold(0.0_f32, |d, l| d.max(l.y_top)) + 400.0;
        for _ in 0..60 {
            let at = BridgePoint {
                x: rng.below(800) as f32 - 40.0,
                y: rng.below(depth as usize + 200) as f32 - 100.0,
            };
            let near = e.geometry_at_point(at).expect("lines");
            assert_eq!(
                hit_test_geom_hinted(&near, at.x, at.y),
                hit_test_geom_hinted(&all, at.x, at.y),
                "seed {seed}: {at:?}"
            );
            assert_eq!(
                word_target_geom(&near, at.x, at.y),
                word_target_geom(&all, at.x, at.y),
                "seed {seed}: {at:?}"
            );
        }
    }
}

#[test]
fn a_selection_is_drawn_from_its_pages_as_from_all() {
    for seed in more(20..22) {
        let (e, mut rng) = laid_out(seed, With::EVERYTHING);
        let all = e.document_geometry().expect("all lines");
        let mut comment_lines = None;
        for _ in 0..15 {
            let from = stop(&mut rng, &all);
            let to = stop(&mut rng, &all);
            let kind = derive_selection_kind(e.undo.current(), &from, &to);
            let sel = SelectionState {
                anchor: from.clone(),
                caret: to.clone(),
                ideal_x: None,
                kind,
            };
            let near = e.geometry_of_selection(&sel).expect("lines");
            assert_eq!(
                all_of(caret_line(&near, &to, LineHint::Following)),
                all_of(caret_line(&all, &to, LineHint::Following)),
                "seed {seed}: {sel:?}"
            );
            let (start, end) = ordered(from, to);
            assert_eq!(
                selection_rects_geom(&near, &start, &end),
                selection_rects_geom(&all, &start, &end),
                "seed {seed}: {sel:?}"
            );
            if let SelectionKind::TableCells {
                table_path,
                from_row,
                from_col,
                to_row,
                to_col,
            } = &sel.kind
            {
                let path = bridge_to_engine_path(table_path.clone());
                let table = e.undo.current().table_at_path(&path).expect("the table");
                let cells = |lines: &[LineGeom]| {
                    let mut rects = table_cell_rects(
                        lines, table, table_path, *from_row, *from_col, *to_row, *to_col,
                    );
                    let key = |r: &BridgeRect| [r.y, r.x, r.w, r.h];
                    rects.sort_by(|a, b| key(a).partial_cmp(&key(b)).expect("numbers"));
                    rects
                };
                assert_eq!(cells(&near), cells(&all), "seed {seed}: {sel:?}");
            }
            let pages = {
                let snap = e.layout_snapshot.borrow();
                let snap = snap.as_ref().expect("laid out");
                snap.whole(snap.pages_of(&start.path, &end.path).unwrap_or(0..0))
            };
            let drawn = e.lines_on(pages, &mut comment_lines).expect("lines");
            assert_eq!(
                selection_rects_geom(drawn, &start, &end).len(),
                selection_rects_geom(&all, &start, &end).len(),
                "seed {seed}: a comment from {start:?} to {end:?}"
            );
        }
    }
}

/// Where Go To Page puts the caret, read off every line there is; the lines
/// of the pages in front come first.
fn page_start_of_all(all: &[LineGeom], in_front: usize) -> Option<BridgeLogicalPos> {
    let start_of = |l: &LineGeom| BridgeLogicalPos {
        path: l.path.clone(),
        offset: l.start_byte,
    };
    let drawn_here = |l: &&LineGeom| {
        caret_line(all, &start_of(l), LineHint::Following)
            .is_some_and(|drawn| core::ptr::eq(drawn, *l))
    };
    let (before, from_here) = all.split_at(in_front);
    from_here
        .iter()
        .find(drawn_here)
        .or_else(|| before.iter().rev().find(drawn_here))
        .map(start_of)
}

#[test]
fn a_page_starts_where_all_lines_say() {
    for seed in more(26..27) {
        let (e, _) = laid_out(seed, With::EVERYTHING);
        let all = e.document_geometry().expect("all lines");
        let pages = e
            .layout_snapshot
            .borrow()
            .as_ref()
            .expect("laid out")
            .pages
            .len();
        let lines_of = |i: usize| e.body_lines(|_| Some(i..i + 1)).expect("lines").len();
        let mut in_front = 0;
        for idx in 0..pages {
            /* A few pages of each document, never the same ones. */
            if idx % (1 + pages / 8) == seed as usize % 3 {
                assert_eq!(
                    e.page_start(idx).expect("a layout"),
                    page_start_of_all(&all, in_front),
                    "seed {seed}: page {idx}"
                );
            }
            in_front += lines_of(idx);
        }
        assert_eq!(in_front, all.len());
    }
}

/// The point of it: a caret in a long document reads a page or two.
#[test]
fn a_caret_in_a_long_document_reads_few_lines() {
    let text = |i: usize| engine::Paragraph {
        text: format!("Paragraph {i} of a long document"),
        ..Default::default()
    };
    let blocks = (0..1_200).map(|i| engine::Block::Paragraph(text(i)));
    let mut e = test_engine_with_doc(DocumentTree {
        blocks: blocks.collect(),
        ..Default::default()
    });
    e.lazy_layout.min_target_y = 1.0e9;
    let all = e.document_geometry().expect("all lines").len();
    let near = e.geometry_at_caret(&bpos_top(800, 3)).expect("lines");
    assert!(all >= 1_200);
    assert!(near.len() < 120, "{} lines for one caret", near.len());
    let below = e
        .geometry_beside_caret(&bpos_top(800, 3), None, false)
        .expect("lines");
    assert!(below.len() < 240, "{} lines for one Down", below.len());
}

/// Issue #1144 — so do a press and every step of a drag, however many pages
/// are laid out.
#[test]
fn a_press_and_a_drag_read_the_pages_around_the_point() {
    let read = |pages: u32| {
        let text = |i: u32| {
            engine::Block::Paragraph(engine::Paragraph {
                text: format!("Page {i} of a long document"),
                props: engine::ParaProperties {
                    page_break_before: i > 0,
                    ..Default::default()
                },
                ..Default::default()
            })
        };
        let mut e = test_engine_with_doc(DocumentTree {
            blocks: (0..pages).map(text).collect(),
            ..Default::default()
        });
        e.lazy_layout.min_target_y = 1.0e9;
        e.document_geometry().expect("every page laid out");
        let page = pages * 4 / 5;
        let at = |x| BridgePoint { x, y: 170.0 };
        [
            Command::PlaceCaretAtPoint {
                page,
                at: at(200.0),
            },
            Command::ExtendSelectionToPoint {
                page,
                at: at(400.0),
            },
            Command::ExtendSelectionToPoint {
                page: page + 1,
                at: at(300.0),
            },
        ]
        .map(|cmd| {
            geometry_window::PAGES_READ.set(0);
            let reply = shared_page_tests::apply(&mut e, cmd);
            assert!(matches!(reply, Event::SelectionChanged { .. }), "{reply:?}");
            geometry_window::PAGES_READ.get()
        })
    };
    let long = read(100);
    assert_eq!(long, read(20));
    assert!(long.iter().all(|&n| n <= 8), "{long:?}");
}
