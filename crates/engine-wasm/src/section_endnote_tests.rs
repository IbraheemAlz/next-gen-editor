//! Issue #1183 — the endnotes of a section (`<w:pos w:val="sectEnd"/>`) stand
//! between its text and that of the next section on the page, in every reader
//! of the page: both painters, the clicks, the pages laid out so far. Where
//! exactly: `layout::paginate::shared_page_note_tests`.

use super::cell_note_tests::{caret_at, insert, ok};
use super::shared_page_tests::{CONTINUOUS, INCH, LETTER, at_scale_1, build, open, sect};
use super::varied_documents::Rng;
use super::*;
use engine::{NoteKind, NotePosition};
use format_docx::test_fixtures::{note_reference, note_xml, notes_docx};
use render::scene::DisplayCmd;

/// Three sections on one page, the first in two columns: five lines, one, two.
/// The first two have an endnote each, at the end of its section.
fn three_sections() -> Engine {
    let two = r#"<w:cols w:num="2" w:space="720"/>"#;
    let mut e = open(&[
        (sect("", LETTER, INCH, two), &["aa", "bb", "cc", "dd", "ee"]),
        (sect(CONTINUOUS, LETTER, INCH, ""), &["ff"]),
        (sect(CONTINUOUS, LETTER, INCH, ""), &["gg", "hh"]),
    ]);
    let mut doc = e.undo.current().clone();
    doc.endnote_props.position = Some(NotePosition::SectEnd);
    e.undo.push(doc);
    for (block, note) in [(1, "first note"), (5, "second note")] {
        caret_at(&mut e, &bpos_top(block, 2));
        insert(&mut e, NoteKind::Endnote, note);
    }
    e
}

/// `(what, top, bottom)` on the page, from its top down.
fn stack(page: &PageBox) -> Vec<(String, f32, f32)> {
    let mut all = Vec::new();
    for (i, b) in page.blocks.iter().enumerate() {
        let top = page.margins.top + b.origin().y;
        all.push((format!("text {i}"), top, top + b.size().height));
    }
    for note in &page.endnotes.entries {
        let top = page.endnotes.y + note.origin.y;
        all.push((
            format!("note {}", note.id),
            top,
            top + note.content_height(),
        ));
    }
    all.sort_by(|a, b| a.1.total_cmp(&b.1));
    all
}

#[test]
fn a_page_shows_each_section_with_its_endnotes_below() {
    let mut e = three_sections();
    let pages = build(&e);
    assert_eq!(pages.len(), 1);
    let all = stack(&pages[0]);
    let names: Vec<&str> = all.iter().map(|(what, ..)| what.as_str()).collect();
    assert_eq!(
        names,
        [
            "text 0", "text 3", "text 1", "text 4", "text 2", "note 1", "text 5", "note 2",
            "text 6", "text 7"
        ]
    );
    for pair in all[4..].windows(2) {
        assert!(pair[0].2 <= pair[1].1 + 0.01, "{pair:?}");
    }

    /* A press on a line of text sets the caret there, one on a note opens it. */
    for (what, top, bottom) in &all[4..] {
        let at = bridge::Point {
            x: 80.0,
            y: (top + bottom) / 2.0,
        };
        ok(&mut e, Command::PlaceCaretAtPoint { page: 0, at });
        let there = match &e.active_story {
            StoryTarget::Note { id, .. } => format!("note {id}"),
            StoryTarget::Body => {
                let caret = e.selection.as_ref().expect("a caret").caret.clone();
                match caret.path.steps.first() {
                    Some(bridge::PathStep::Block { idx }) => format!("text {idx}"),
                    other => panic!("{other:?}"),
                }
            }
            _ => panic!("{what}: neither the text nor a note"),
        };
        assert_eq!(&there, what);
    }
}

/// The two separator lines, 2 inches long, as `(top, bottom of the text above,
/// top of the note below)`.
#[test]
fn both_painters_draw_a_separator_over_each() {
    let mut e = three_sections();
    let pages = build(&e);
    let page = &pages[0];
    let rules = page.endnotes.separator_rules(page);
    let all = stack(page);
    let edge = |what: &str| all.iter().find(|(w, ..)| w == what).expect("there");
    for ((_, top, width, height), (above, below)) in rules
        .iter()
        .zip([("text 2", "note 1"), ("text 5", "note 2")])
    {
        assert_eq!(*width, 144.0);
        assert!(
            edge(above).2 <= *top && top + height <= edge(below).1,
            "{top}"
        );
    }

    let cmds = render::scene::build_document_scene(&pages, 0.0).cmds;
    let painted = cmds.iter().filter_map(|cmd| match cmd {
        DisplayCmd::FillRect { rect, .. } => Some((rect.y0 as f32, rect.width() as f32)),
        _ => None,
    });
    let expected: Vec<(f32, f32)> = rules.iter().map(|r| (r.1, r.2)).collect();
    /* On the screen on whole pixels (issue #1213). */
    let painted: Vec<(f32, f32)> = painted.collect();
    assert_eq!(painted.len(), expected.len());
    for (a, b) in painted.iter().zip(&expected) {
        assert!((a.0 - b.0).abs() < 0.52 && a.1 == b.1, "{a:?} {b:?}");
    }

    let conformance = PdfConformance::Plain;
    let Event::PdfExported { bytes, .. } = ok(
        &mut e,
        Command::ExportPdf {
            conformance,
            page_background: None,
        },
    ) else {
        panic!("no PDF");
    };
    let mut in_pdf = Vec::new();
    for stream in format_pdf::test_support::content_streams(&bytes) {
        let text = String::from_utf8_lossy(&stream).into_owned();
        let words: Vec<&str> = text.split_whitespace().collect();
        for (i, _) in words.iter().enumerate().filter(|(_, w)| **w == "re") {
            let number = |back: usize| words[i - back].parse::<f32>().expect("a number");
            in_pdf.push((page.size.height - number(3) - number(1), number(2)));
        }
    }
    assert_eq!(in_pdf.len(), expected.len());
    for (a, b) in in_pdf.iter().zip(&expected) {
        assert!(
            (a.0 - b.0).abs() < 0.05 && (a.1 - b.1).abs() < 0.05,
            "{a:?} {b:?}"
        );
    }
}

/// Text in columns above endnotes is evened out when the last of it is there:
/// a page laid out only so far says that it is not final.
#[test]
fn a_page_in_columns_with_endnotes_to_come_is_provisional() {
    let two = r#"<w:cols w:num="2" w:space="720"/>"#;
    let mut e = open(&[(sect("", LETTER, INCH, two), &["line"; 1200])]);
    caret_at(&mut e, &bpos_top(0, 4));
    insert(&mut e, NoteKind::Endnote, "a note");
    let full = build(&e);
    let last = full.last().expect("a page");
    let depth = |x: f32| {
        let column = last.blocks.iter().filter(|b| b.origin().x == x);
        column.count()
    };
    let columns = [depth(0.0), depth(252.0)];
    assert_eq!(columns[0] + columns[1], last.blocks.len());
    assert!(columns[0] - columns[1] <= 1, "{columns:?}");
    /* The caret is in the note, and its page was laid out (#1451). */
    e.invalidate_layout_snapshot();
    for step in 1..4 {
        e.ensure_layout_snapshot(1.0, false, Some(step as f32 * 700.0))
            .expect("band");
        let snap = e.layout_snapshot.borrow();
        let s = snap.as_ref().expect("a layout");
        assert!(!s.info.is_full_layout);
        assert_eq!(s.info.open_from_page, Some(s.pages.len() - 1));
        let open = layout::verify_prefix_open(&s.pages, &full, s.info.open_from_page);
        assert_eq!(open, Ok(()));
    }
}

/// Small sections, most of them on the page of the one in front, in one to
/// three columns, with footnotes and the endnotes of each section behind it.
fn sections_with_notes(rng: &mut Rng) -> DocumentTree {
    let mut body = String::new();
    let mut notes = [String::new(), String::new()];
    let mut id = 0;
    let sections = 3 + rng.below(5);
    for section in 0..sections {
        let front = if rng.chance(80) { CONTINUOUS } else { "" };
        let columns = 1 + rng.below(3);
        let columns = format!("<w:cols w:num=\"{columns}\" w:space=\"200\"/>");
        let sect = sect(front, (6000, 6400), [600; 3], &columns);
        let lines = 1 + rng.below(6);
        for line in 0..lines {
            let words = "word ".repeat(1 + rng.below(24));
            let mut refers = String::new();
            for (part, notes) in ["footnote", "endnote"].into_iter().zip(&mut notes) {
                if rng.chance(25) {
                    id += 1;
                    refers += &note_reference(part, id);
                    *notes += &note_xml(part, id, "", &"note ".repeat(1 + rng.below(40)));
                }
            }
            let ends = section + 1 < sections && line + 1 == lines;
            let sect = if ends { sect.as_str() } else { "" };
            body +=
                &format!("<w:p><w:pPr>{sect}</w:pPr><w:r><w:t>{words}</w:t></w:r>{refers}</w:p>");
        }
        if section + 1 == sections {
            body += &sect;
        }
    }
    let docx = notes_docx(&body, &notes[0], &notes[1], "", "");
    let mut doc = format_docx::read_docx(&docx).expect("a document").document;
    doc.endnote_props.position = Some(NotePosition::SectEnd);
    if rng.chance(40) {
        doc.footnote_props.position = Some(NotePosition::BeneathText);
    }
    doc
}

/// No line of text and no note on top of each other, whatever the document.
/// Not asked: text in columns whose footnotes grow while the last of them is
/// filled (issue #1056).
#[test]
fn nothing_on_a_page_stands_on_a_note() {
    let (mut reopened, mut both, mut checked) = (0, 0, 0);
    for seed in 1..=40 {
        let doc = sections_with_notes(&mut Rng::new(seed));
        let at_the_bottom = doc.footnote_props.position.is_none();
        let e = at_scale_1(doc);
        let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
        if !info.degradations.is_empty() {
            continue;
        }
        checked += 1;
        for (i, page) in pages.iter().enumerate() {
            let mut all: Vec<(&str, f32, f32, f32, f32)> = Vec::new();
            for b in &page.blocks {
                let (at, size) = (b.origin(), b.size());
                let top = page.margins.top + at.y;
                all.push(("text", at.x, at.x + size.width, top, top + size.height));
            }
            for (what, band) in [("endnote", &page.endnotes), ("footnote", &page.footnotes)] {
                for n in &band.entries {
                    let ends = n.blocks.iter().map(|b| b.origin().y + b.size().height);
                    let top = band.y + n.origin.y;
                    let bottom = top + ends.fold(0.0, f32::max);
                    all.push((what, n.origin.x, n.origin.x + n.width, top, bottom));
                }
            }
            reopened += usize::from(!page.endnotes.reopened.is_empty());
            both += usize::from(!page.endnotes.is_empty() && !page.footnotes.is_empty());
            for (k, a) in all.iter().enumerate() {
                for b in &all[k + 1..] {
                    if at_the_bottom && (a.0, b.0) == ("text", "footnote") {
                        continue;
                    }
                    let beside = a.2 <= b.1 + 0.5 || b.2 <= a.1 + 0.5;
                    let apart = a.4 <= b.3 + 0.5 || b.4 <= a.3 + 0.5;
                    assert!(beside || apart, "seed {seed}, page {i}: {a:?} {b:?}");
                }
            }
        }
    }
    assert!(
        reopened > 5 && both > 5 && checked > 30,
        "{reopened} {both} {checked}"
    );
}
