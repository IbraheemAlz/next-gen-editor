//! Issues #840 / #872 — two things a paragraph and a section say about the
//! page: `<w:widowControl w:val="0"/>` lets one line stand alone at a page's
//! edge, and an exact margin (`<w:pgMar w:top>` / `w:bottom` below zero) keeps
//! the body where it is whatever the header or the footer needs.

use super::*;
use format_docx::test_fixtures::{PAGE_MARGINS_LINES, docx_with_body, page_margins_docx};

fn open(bytes: &[u8]) -> Engine {
    let doc = format_docx::read_docx(bytes).expect("read").document;
    super::tests::test_engine_with_doc(doc)
}

fn pages(engine: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = engine.build_pages(1.0, false, None).expect("pages");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

/* ---- #840 ---------------------------------------------------------------- */

/// `filler` one-line paragraphs, then one of several lines whose `<w:pPr>` is
/// `ppr`.
fn break_docx(filler: usize, ppr: &str) -> Vec<u8> {
    let short = "<w:p><w:r><w:t>short</w:t></w:r></w:p>".repeat(filler);
    let long = "sphinx of black quartz judge my vow ".repeat(12);
    docx_with_body(&format!(
        "{short}<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>{long}</w:t></w:r></w:p>"
    ))
}

/// How many lines of the last paragraph stand on each page it is on.
fn lines_per_page(engine: &Engine) -> Vec<usize> {
    let last = engine.undo.current().blocks.len() as u32 - 1;
    let (pages, _, paths, _) = engine.build_pages(1.0, false, None).expect("pages");
    pages
        .iter()
        .zip(&paths)
        .flat_map(|(page, paths)| page.blocks.iter().zip(paths))
        .filter(|(_, path)| **path == EngineBlockPath::top(last))
        .filter_map(|(b, _)| b.as_paragraph().map(|p| p.lines.len()))
        .collect()
}

#[test]
fn a_paragraph_that_switches_widow_control_off_may_leave_one_line_alone() {
    let (mut alone, mut breaks) = (0, 0);
    for filler in 20..70 {
        let off = lines_per_page(&open(&break_docx(filler, "<w:widowControl w:val=\"0\"/>")));
        let on = lines_per_page(&open(&break_docx(filler, "")));
        assert_eq!(off.iter().sum::<usize>(), on.iter().sum::<usize>());
        assert!(on.iter().sum::<usize>() >= 4, "several lines: {on:?}");
        if on.len() > 1 {
            breaks += 1;
            assert!(on.iter().all(|n| *n > 1), "Word's default: {on:?}");
        }
        if off.len() > 1 && off.contains(&1) {
            alone += 1;
            assert_ne!(off, on, "the paragraph's own word decides");
        }
    }
    assert!(alone > 0, "the sweep never left a line alone");
    assert!(breaks > 0, "the sweep never broke the paragraph");
}

/* ---- #872 ---------------------------------------------------------------- */

/// Letter, points.
const PAGE_H: f32 = 792.0;

/// Page-relative `(top of the first line, bottom of the last)` of every page's
/// body, points.
fn body_extents(pages: &[PageBox]) -> Vec<(f32, f32)> {
    pages
        .iter()
        .map(|p| {
            let (first, last) = (p.blocks.first(), p.blocks.last());
            let bottom = |b: &LayoutBlock| b.origin().y + b.size().height;
            (
                p.margins.top + first.map_or(f32::NAN, |b| b.origin().y),
                p.margins.top + last.map_or(f32::NAN, bottom),
            )
        })
        .collect()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// Twelve lines of header and of footer need about 150 pt of an edge that has
/// 72 pt.
#[test]
fn an_exact_margin_keeps_the_body_in_place_under_a_tall_header_and_footer() {
    let plain = pages(&open(&page_margins_docx(1440, 1440, 0, 0)));
    let want = body_extents(&plain);
    assert!(near(want[0].0, 72.0), "{want:?}");
    let line = plain[0].blocks[0].size().height;
    assert!(want[0].1 <= PAGE_H - 72.0 && want[0].1 > PAGE_H - 72.0 - line);

    for bands in [(0, 0), (1, 1), (12, 12)] {
        let exact = pages(&open(&page_margins_docx(-1440, -1440, bands.0, bands.1)));
        assert_eq!(
            body_extents(&exact),
            want,
            "{bands:?} lines of header, footer"
        );
        for p in &exact {
            assert_eq!((p.margins.top, p.margins.bottom), (72.0, 72.0));
            assert_eq!((p.body_top(), p.body_bottom()), (72.0, PAGE_H - 72.0));
            /* The bands stand where they always do. */
            assert_eq!(p.header_band_top(), 36.0);
        }
    }

    /* An ordinary margin gives way, each edge by its own band. */
    let soft = pages(&open(&page_margins_docx(1440, 1440, 12, 12)));
    let (top, bottom) = body_extents(&soft)[0];
    let header = soft[0].header.as_ref().expect("header").content_height();
    assert!(near(top, 36.0 + header), "{top}");
    assert!(near(soft[0].body_top(), top));
    assert!(bottom <= soft[0].footer_band_top());
    assert_eq!(soft[0].body_bottom(), soft[0].footer_band_top());
    let mixed = pages(&open(&page_margins_docx(-1440, 1440, 12, 12)));
    let (top, bottom) = body_extents(&mixed)[0];
    assert!(near(top, 72.0), "{top}");
    assert!(bottom <= mixed[0].footer_band_top());
    let blocks = |pages: &[PageBox]| pages.iter().map(|p| p.blocks.len()).sum::<usize>();
    assert_eq!(blocks(&soft), PAGE_MARGINS_LINES);
    assert_eq!(blocks(&mixed), PAGE_MARGINS_LINES);
}

/// The binding gutter at the top widens the distance, and the margin stays
/// exact.
#[test]
fn a_gutter_at_the_top_joins_an_exact_margin() {
    let mut doc = format_docx::read_docx(&page_margins_docx(-1440, 1440, 12, 0))
        .expect("read")
        .document;
    doc.body_section.geometry.gutter = 36.0;
    doc.settings.gutter_at_top = true;
    let laid = pages(&super::tests::test_engine_with_doc(doc));
    assert!(near(body_extents(&laid)[0].0, 108.0));
}

/// What the shell is told: page setup shows the distance, and the header's
/// zone ends where the body begins, so a click on a line under the header's
/// text is a click on the line.
#[test]
fn page_setup_shows_the_distance_and_keeps_the_sign() {
    let mut engine = open(&page_margins_docx(-1440, -1440, 12, 0));
    let at = || BridgeLogicalPos {
        path: BridgeBlockPath::top(0),
        offset: 0,
    };
    let margins = |e: &mut Engine, [top, right, bottom, left]: [f32; 4]| {
        let margins = engine::PageMargins::all(top, right, bottom, left);
        let change = engine::PageSetupChange {
            margins,
            ..Default::default()
        };
        let scope = e.section_scope("SetPageMargins", Some(at()));
        e.do_set_page_setup("SetPageMargins", scope, change);
    };
    let shown = |e: &Engine| {
        let g = e
            .section_geometry_for_caret(&BridgeBlockPath::top(0))
            .expect("geometry");
        (g.margin_top_pt, g.margin_right_pt, g.margin_bottom_pt)
    };
    let stored = |e: &Engine| {
        let g = e.undo.current().body_section.geometry;
        (g.margin_top, g.margin_right, g.margin_bottom)
    };
    assert_eq!(shown(&engine), (72.0, 72.0, 72.0));

    /* A page turned round, a new side margin: the edges stay exact. */
    let turned = engine::PageSetupChange {
        landscape: Some(true),
        ..Default::default()
    };
    let scope = engine.section_scope("SetPageOrientation", Some(at()));
    engine.do_set_page_setup("SetPageOrientation", scope, turned);
    assert_eq!(stored(&engine), (-72.0, 72.0, -72.0));
    margins(&mut engine, [72.0, 90.0, 72.0, 72.0]);
    assert_eq!(stored(&engine), (-72.0, 90.0, -72.0));
    assert_eq!(shown(&engine), (72.0, 90.0, 72.0));
    let depth = engine.undo.depth();
    margins(&mut engine, [72.0, 90.0, 72.0, 72.0]);
    assert_eq!(engine.undo.depth(), depth, "the same margins again");

    /* Another distance is an ordinary margin. */
    margins(&mut engine, [50.0, 90.0, 72.0, 72.0]);
    assert_eq!(stored(&engine), (50.0, 90.0, -72.0));
    let saved = format_docx::save_docx(engine.undo.current()).expect("save");
    let back = format_docx::read_docx(&saved).expect("reopen").document;
    let g = back.body_section.geometry;
    assert_eq!((g.margin_top, g.margin_bottom), (50.0, -72.0));
}
