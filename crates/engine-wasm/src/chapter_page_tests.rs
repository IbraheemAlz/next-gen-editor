//! Issue #1194 — pages counted in their chapter: "2-14".

use super::tests::{BREAK, doc_of, heads, shown, under};
use super::*;
use crate::box_field_tests::{boxes, screen, with_box, with_fields};
use crate::live_field_tests::painted;
use crate::shared_page_tests::{apply, block_on};
use crate::tests::test_engine_with_doc;
use crate::varied_documents::Rng;
use bridge::{CaptionChapter, ChapterSeparator};
use engine::numbering::ListSynthesisKind;
use engine::{Block, InChapter, LogicalPos, PageNumType};

fn at(block: u32) -> LogicalPos {
    LogicalPos::new(EngineBlockPath::top(block), 0)
}

/// `doc` with its pages counted under headings of `level`.
fn counted(mut doc: DocumentTree, level: u8, separator: engine::ChapterSeparator) -> DocumentTree {
    doc.body_section.page_num = PageNumType {
        chapter: Some(InChapter { level, separator }),
        ..doc.body_section.page_num
    };
    doc
}

/// `doc` with a number at its headings `blocks`: "1.", "2."
fn numbered(mut doc: DocumentTree, blocks: &[u32]) -> DocumentTree {
    let mut list = None;
    for &b in blocks {
        let kind = ListSynthesisKind::Number;
        let (next, joined) = doc.toggle_list_on_range_joining(at(b), at(b), kind, list);
        doc = next.unwrap_or(doc);
        list = joined;
    }
    doc
}

/// Five pages: a preface, two chapters on one page, a page without a heading, a
/// third chapter, and an annex without a number.
fn thesis(line: &str) -> DocumentTree {
    let text = |t: &str| ("", t.to_owned());
    let title = |t: &str| ("Heading1", t.to_owned());
    let doc = doc_of(&[
        text("Preface"),
        text(BREAK),
        title("One"),
        text(line),
        title("Two"),
        text(BREAK),
        text(line),
        text(BREAK),
        title("Three"),
        text(BREAK),
        title("Annex"),
    ]);
    numbered(doc, &[2, 4, 8])
}

#[test]
fn a_page_shows_the_number_of_its_chapter_in_front_of_its_own() {
    let hyphen = engine::ChapterSeparator::Hyphen;
    let line = || with_fields("{PAGE|9} of {NUMPAGES|9}");
    let doc = under(&thesis("text"), line());
    assert_eq!(shown(doc.clone())[1], "2 of 5", "as long as nobody asks");
    /* The first heading of a page, as a header names it; in front of the first
    heading, and under one without a number, the page's number stands alone. */
    let pages = ["1 of 5", "1-2 of 5", "2-3 of 5", "3-4 of 5", "5 of 5"];
    assert_eq!(shown(counted(doc.clone(), 1, hyphen)), pages);
    /* Without such a heading, too. */
    let alone = ["1 of 5", "2 of 5", "3 of 5", "4 of 5", "5 of 5"];
    assert_eq!(shown(counted(doc.clone(), 2, hyphen)), alone);
    assert_eq!(shown(counted(doc.clone(), 0, hyphen)), alone);
    assert_eq!(shown(counted(doc, 200, hyphen)), alone);
    for (separator, second) in [
        (engine::ChapterSeparator::Period, "1.II"),
        (engine::ChapterSeparator::Colon, "1:II"),
        (engine::ChapterSeparator::EmDash, "1\u{2014}II"),
        (engine::ChapterSeparator::EnDash, "1\u{2013}II"),
    ] {
        let doc = under(&thesis("text"), with_fields("{PAGE \\* ROMAN|9}"));
        assert_eq!(shown(counted(doc, 1, separator))[1], second);
    }
}

/// The text, a box in it, and what leads to a page.
#[test]
fn the_text_says_it_like_the_header() {
    let hyphen = engine::ChapterSeparator::Hyphen;
    let doc = counted(thesis("[{PAGE|9}]"), 1, hyphen);
    let e = test_engine_with_doc(doc);
    let pages = painted(&e);
    assert!(pages[1].contains("[1-2]"), "{pages:?}");
    assert!(pages[2].contains("[2-3]"), "{pages:?}");

    let mut doc = counted(thesis("text"), 1, hyphen);
    let boxed = with_box(with_fields("box"), vec![with_fields("({PAGE|9})")], 2);
    doc.blocks.set(6, Block::Paragraph(boxed));
    let e = test_engine_with_doc(doc);
    let pages = screen(&e);
    assert_eq!(boxes(&pages[2].floats), ["(2-3)"]);

    /* A contents and a reference: what they store is what the page says. */
    let mut e = test_engine_with_doc(counted(thesis("text"), 1, hyphen));
    let contents = Command::InsertToc {
        at: Some(bpos_top(0, 0)),
        switches: Default::default(),
    };
    apply(&mut e, contents);
    apply(&mut e, Command::UpdateFields);
    let entries: Vec<String> = e
        .undo
        .current()
        .blocks
        .iter()
        .filter_map(Block::as_paragraph)
        .filter(|p| p.text.contains('\t'))
        .map(|p| p.text.rsplit('\t').next().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(entries, ["1-2", "1-2", "3-4", "5"]);
    let depth = e.undo.depth();
    apply(&mut e, Command::UpdateFields);
    assert_eq!(e.undo.depth(), depth, "nothing left to store");
}

/// Two sections, only the second counted by chapter: each follows its own rule,
/// and a chapter goes on over the break between them.
#[test]
fn every_section_has_its_own_rule() {
    let doc = under(&thesis("text"), with_fields("{PAGE|9}"));
    let mut doc = doc;
    let first = doc.body_section.clone();
    if let Some(Block::Paragraph(p)) = doc.blocks.get_mut(3) {
        p.section_end = Some(Box::new(first));
    }
    doc.body_section.page_num = PageNumType {
        start: Some(1),
        format: engine::PageNumFormat::LowerRoman,
        chapter: Some(InChapter {
            level: 1,
            separator: engine::ChapterSeparator::Colon,
        }),
    };
    let said = shown(doc);
    assert_eq!(said, ["1", "2", "2:i", "2:ii", "3:iii", "iv"]);
}

/// The command: asked, answered, undone, saved and read again.
#[test]
fn it_is_set_and_saved_like_word_does() {
    let doc = under(&thesis("text"), with_fields("{PAGE|9}"));
    let mut e = test_engine_with_doc(doc);
    let set = |chapter| Command::SetPageNumbering {
        format: "decimal".into(),
        start_at: Some(3),
        chapter,
    };
    let of = |e: &Engine| {
        let path = BridgeBlockPath::top(0);
        let g = e.section_geometry_for_caret(&path).expect("a section");
        g.page_number_chapter
    };
    let depth = e.undo.depth();
    for level in [0, 10, 255] {
        let separator = ChapterSeparator::Hyphen;
        let refused = block_on(e.apply(set(Some(CaptionChapter { level, separator }))));
        let Event::Error { kind, .. } = refused else {
            panic!("a chapter of level {level}")
        };
        assert_eq!(kind, Some(bridge::ErrorKind::InvalidArgument));
    }
    assert_eq!((e.undo.depth(), of(&e)), (depth, None));
    let all = [
        ChapterSeparator::Hyphen,
        ChapterSeparator::Period,
        ChapterSeparator::Colon,
        ChapterSeparator::EmDash,
        ChapterSeparator::EnDash,
    ];
    for (n, separator) in (1..).zip(all) {
        let chapter = CaptionChapter {
            level: 1,
            separator,
        };
        for _ in 0..2 {
            apply(&mut e, set(Some(chapter)));
            assert_eq!(e.undo.depth(), depth + n, "once is enough");
            assert_eq!(of(&e), Some(chapter));
        }
        let sign = captions::chapter_from_wire(chapter).separator.sign();
        let second = format!("1{sign}4");
        assert_eq!(heads(e.undo.current(), &screen(&e))[1], second);
        let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
            panic!("saved")
        };
        let again = format_docx::read_docx(&bytes).expect("reads").document;
        assert_eq!(
            again.body_section.page_num,
            e.undo.current().body_section.page_num
        );
        assert_eq!(shown(again)[1], second);
    }
    apply(&mut e, set(None));
    assert_eq!(of(&e), None);
    apply(&mut e, Command::Undo);
    assert_eq!(heads(e.undo.current(), &screen(&e))[1], "1\u{2013}4");
}

/// A letter costs its own page, a heading that comes, goes or loses its number
/// the headers of the chapters behind it. The lines of a page that stays are
/// made again only when a text says its page. Every time as laid out in full.
#[test]
fn pages_that_stay_are_told_their_new_number() {
    for in_text in [false, true] {
        pages_that_stay(in_text);
    }
}

/// What an edit does to the numbers of the pages.
#[derive(Clone, Copy, PartialEq)]
enum Does {
    Nothing,
    Something,
    /// The chapters behind it are counted anew, the last one over pages that
    /// stay.
    CountsAnew,
    /// A heading without a number is no chapter: what it does to the pages is
    /// only compared with a layout made in full.
    AsItComes,
}

fn pages_that_stay(in_text: bool) {
    let mut rng = Rng::new(1194);
    let mut texts = Vec::new();
    for n in 0..80 {
        texts.push(("Heading1", format!("Chapter {n}")));
        let paragraphs = if n == 79 { 200 } else { 1 + rng.below(20) };
        for _ in 0..paragraphs {
            let words = "some words of the text ".repeat(1 + rng.below(9));
            let page = match in_text && rng.chance(30) {
                true => "on page {PAGE|9} ",
                false => "",
            };
            texts.push(("", page.to_owned() + &words));
        }
    }
    let titles: Vec<u32> = (0..)
        .zip(&texts)
        .filter(|(_, (style, _))| !style.is_empty())
        .map(|(b, _)| b)
        .collect();
    let doc = under(&doc_of(&texts), with_fields("{PAGE|9}"));
    let doc = numbered(doc, &titles);
    let mut e = test_engine_with_doc(counted(doc, 1, engine::ChapterSeparator::Hyphen));
    e.lazy_layout.min_target_y = 1.0e9;
    let look = |e: &Engine| {
        e.ensure_layout_snapshot(e.scale(), true, e.band_target())
            .expect("a layout");
        let snapshot = e.layout_snapshot.borrow();
        let snapshot = snapshot.as_ref().expect("a snapshot");
        let doc = e.undo.current();
        let mut said = String::new();
        for (page, paths) in snapshot.pages.iter().zip(&snapshot.page_paths) {
            for (block, path) in page.blocks.iter().zip(paths) {
                let source = doc.paragraph_at_path(path).expect("text");
                let shown = block.as_paragraph().expect("text");
                said += &crate::live_field_tests::painted_lines(shown, source).join("|");
            }
        }
        (heads(doc, &snapshot.pages), said)
    };
    let mut was = look(&e);
    assert!(was.0.len() > 40, "{} pages", was.0.len());
    assert!(was.0.last().expect("one").starts_with("80-"), "{:?}", was.0);
    /* The first heading on its page, a paragraph of that page in front of it. */
    let first = {
        let snapshot = e.layout_snapshot.borrow();
        let paths = &snapshot.as_ref().expect("a snapshot").page_paths;
        let found = paths[20..].iter().find_map(|page| {
            let mut tops = page.iter().map(EngineBlockPath::top_block_index);
            let at = tops.position(|b| titles.contains(&b))?;
            (at > 1).then(|| page[at].top_block_index())
        });
        found.expect("one")
    };
    let range = |b: u32| BridgeLogicalRange {
        start: bpos_top(b, 0),
        end: bpos_top(b, 1),
    };
    let style = |b: u32, id: &str| Command::ApplyStyle {
        range: Some(range(b)),
        style_id: Some(id.into()),
    };
    let letter = |b: u32| Command::InsertText {
        at: Some(bpos_top(b, 0)),
        text: "Q".into(),
    };
    let no_number = Command::ToggleList {
        range: Some(range(first)),
        kind: bridge::ListKind::Off,
    };
    let edits = [
        ("a letter", Does::Nothing, letter(first + 1)),
        ("no heading", Does::Something, style(first, "Normal")),
        ("a heading again", Does::Something, Command::Undo),
        ("no number", Does::CountsAnew, no_number),
        ("a number again", Does::CountsAnew, Command::Undo),
        (
            "one in front",
            Does::AsItComes,
            style(first - 1, "Heading1"),
        ),
        ("none in front", Does::AsItComes, Command::Undo),
        (
            "a letter in the last one",
            Does::Nothing,
            letter(titles[79]),
        ),
    ];
    for (what, does, cmd) in edits {
        let before = incremental_layout::tally();
        apply(&mut e, cmd);
        let now = look(&e);
        let after = incremental_layout::tally();
        let again = after.lost - before.lost;
        if does != Does::AsItComes {
            assert_eq!(was.0 != now.0, does != Does::Nothing, "{what}");
        }
        if does == Does::Nothing {
            let fresh = after.fresh_pages - before.fresh_pages;
            let layouts = after.layouts - before.layouts;
            assert!(fresh <= 3 * layouts, "{what}: {fresh} pages");
            assert_eq!(again, 0, "{what}");
        }
        let mut full = test_engine_with_doc(e.undo.current().clone());
        full.lazy_layout.min_target_y = 1.0e9;
        assert_eq!(now, look(&full), "{what}");
        if does == Does::CountsAnew && !in_text {
            assert_eq!(again, 0, "{what}");
        }
        was = now;
    }
}
