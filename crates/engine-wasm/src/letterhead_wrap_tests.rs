//! Issue #1360 — the text of a letter runs around what its header and its
//! footer hold, on every page, however many pages and paragraphs it has.

use super::tests::{
    LOGO, Object, Rect, field, lines_of, open, pages_of, paragraph, rect_of, words,
};
use super::*;

/// The text area of a page is 480 x 680 pt, from (60, 60) on.
///
/// It hangs 120 pt into the text from above, at its left edge.
const CREST: Object<'_> = Object {
    size: (120, 150),
    down: ("page", 30),
    ..LOGO
};
/// It stands 120 pt up into the text from below, at its right edge.
const SEAL: Object<'_> = Object {
    size: (120, 150),
    across: ("column", 360),
    down: ("page", 620),
    ..LOGO
};

/// Lines of `page` beside its objects; none of them is over one.
#[track_caller]
fn beside(page: &PageBox, what: &str) -> usize {
    let mut lines: Vec<Rect> = Vec::new();
    lines_of(
        &page.blocks,
        (page.margins.left, page.margins.top),
        &mut lines,
    );
    let mut found = 0;
    for f in &page.floats {
        let [x0, y0, x1, y1] = rect_of(f);
        for l in lines.iter().filter(|l| l[1] < y1 - 0.1 && l[3] > y0 + 0.1) {
            /* The space a line ends with hangs. */
            let clear = l[0] > x1 - 4.5 || l[2] < x0 + 4.5;
            assert!(clear, "{what}: {l:?} over {:?}", [x0, y0, x1, y1]);
            found += 1;
        }
    }
    found
}

/// The text of every paragraph of the body, page after page: nothing is lost
/// and nothing stands there twice.
#[track_caller]
fn assert_all_text(e: &Engine, pages: &[PageBox]) {
    let mut seen: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
    for p in pages.iter().flat_map(|page| &page.blocks) {
        let Some(p) = p.as_paragraph() else { continue };
        for run in p.lines.iter().flat_map(|l| &l.runs) {
            let r = &run.source_range;
            let ranges = seen.entry(p.source_paragraph_id).or_default();
            ranges.push((r.start, r.end));
        }
    }
    for (id, block) in e.undo.current().blocks.iter().enumerate() {
        let Some(para) = block.as_paragraph() else {
            continue;
        };
        let mut ranges = seen.remove(&(id as u32)).unwrap_or_default();
        ranges.sort_unstable();
        let mut at = 0;
        for (start, end) in ranges {
            assert_eq!(start, at, "paragraph {id}");
            at = end;
        }
        assert_eq!(at as usize, para.text.len(), "paragraph {id}");
    }
}

/// `n` paragraphs of three lines.
fn letter(n: usize, props: &str) -> String {
    paragraph(props, &[words(6)]).repeat(n)
}

fn arabic(n: usize) -> String {
    let text = "رسالة من المكتب إلى جميع القراء في المدينة ".repeat(7);
    let run = format!("<w:r><w:rPr><w:rtl/></w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>");
    paragraph("<w:bidi/>", &[run]).repeat(n)
}

/// Headings that stay with the paragraph below them.
fn chapters(n: usize) -> String {
    let heading = paragraph("<w:keepNext/>", &[words(1)]);
    [heading, letter(2, "")].concat().repeat(n)
}

#[test]
fn no_line_stands_over_what_a_header_or_a_footer_holds() {
    let long = paragraph("", &[words(400)]);
    let bodies = [
        ("one long paragraph", long),
        ("20 paragraphs", letter(20, "")),
        ("40 paragraphs", letter(40, "")),
        ("80 paragraphs", letter(80, "")),
        ("120 paragraphs", letter(120, "")),
        ("from right to left", arabic(80)),
    ];
    assert_clear(&bodies, 5);
}

/// Text that is not divided wherever a page ends.
#[test]
fn no_line_of_text_that_is_kept_together_stands_over_a_letterhead() {
    let bodies = [
        ("headings", chapters(30)),
        ("kept whole", letter(60, "<w:keepLines/>")),
        (
            "without widow control",
            letter(80, "<w:widowControl w:val=\"0\"/>"),
        ),
    ];
    /* What moves on whole leaves room beside the seal. */
    assert_clear(&bodies, 1);
}

/// Under a crest, over a seal and between the two, no line of `bodies` stands
/// over one, none is lost, and `least` stand beside it on every page but the
/// last.
#[track_caller]
fn assert_clear(bodies: &[(&str, String)], least: usize) {
    let (crest, seal) = (
        paragraph("", &[CREST.run(), field("PAGE")]),
        paragraph("", &[SEAL.run(), field("PAGE")]),
    );
    let bands = [
        ("header", crest.as_str(), ""),
        ("footer", "", seal.as_str()),
        ("both", crest.as_str(), seal.as_str()),
    ];
    for (body, text) in bodies {
        for (band, header, footer) in bands {
            let what = format!("{body}, {band}");
            let e = open(text, header, footer);
            let pages = pages_of(&e);
            println!("{what}: {} pages", pages.len());
            for (i, page) in pages.iter().enumerate() {
                let lines = beside(page, &format!("{what}, page {}", i + 1));
                let enough = lines >= least || i + 1 == pages.len();
                assert!(enough, "{what}: only {lines} lines beside it");
            }
            assert_all_text(&e, &pages);
        }
    }
}

/// A letter typed costs its own pages.
#[test]
fn typing_under_a_crest_costs_its_pages() {
    use crate::picture_command_tests::send;
    let header = paragraph("", &[CREST.run()]);
    let footer = paragraph("", &[SEAL.run()]);
    for (header, footer) in [(header.as_str(), ""), ("", footer.as_str())] {
        let mut e = open(&letter(120, ""), header, footer);
        e.lazy_layout.min_target_y = 1.0e9;
        let lay = |e: &mut Engine| {
            let target = e.band_target();
            e.ensure_layout_snapshot(e.scale(), true, target)
                .expect("a layout");
            crate::incremental_layout::tally()
        };
        let at = crate::bpos_top(60, 5);
        let range = BridgeLogicalRange {
            start: at.clone(),
            end: at.clone(),
        };
        send(&mut e, Command::SetSelection { range, caret: at });
        for letter in ["a", "b", "and some more words ", "c"] {
            let before = lay(&mut e);
            let typed = Command::InsertText {
                at: None,
                text: letter.into(),
            };
            send(&mut e, typed);
            let after = lay(&mut e);
            let pages = after.pages - before.pages;
            let fresh = after.fresh_pages - before.fresh_pages;
            assert_eq!(after.lost, before.lost);
            assert!(
                pages > 9 && (1..=3).contains(&fresh),
                "{fresh} of {pages} pages"
            );
        }
    }
}

/// A layout made from the last one is the one made in full, whatever is done
/// to such a letter.
#[test]
fn a_letterhead_made_from_the_last_layout_is_the_one_made_in_full() {
    use crate::incremental_layout_tests::{Twins, something};
    use crate::varied_documents::Rng;
    let (header, footer) = (
        paragraph("", &[CREST.run(), field("PAGE")]),
        paragraph("", &[SEAL.run()]),
    );
    let body = [chapters(8), arabic(12), letter(20, "<w:keepLines/>")].concat();
    for seed in 0..2 {
        let e = open(&body, &header, &footer);
        let mut twins = Twins::new(e.undo.current().clone(), 1.0e9);
        twins.compare("opened");
        let mut rng = Rng::new(0x1360 + seed);
        for step in 0..12 {
            for cmd in something(&mut rng, twins.quick.undo.current()) {
                twins.apply(&cmd, &format!("seed {seed}, step {step}: {cmd:?}"));
            }
        }
    }
    assert_eq!(
        crate::incremental_layout::tally().lost,
        0,
        "a rule is missing"
    );
}
