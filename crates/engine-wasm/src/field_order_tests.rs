//! Issue #1289 — a page number stands on the side of an Arabic word where Word
//! has it: in a header and a footer on the word's left, everywhere else like
//! typed digits; on the page and in the PDF, under the arrows, in what is copied
//! and in what a screen reader is told.

use super::nav_cursor_tests::{apply, engine_with};
use super::visual_walk_tests::{Runs, there_and_back};
use super::*;
use bridge::HeaderFooterArea;
use format_docx::test_fixtures::{note_reference, note_separators, notes_docx};

/// An Arabic word; `@` in every line below.
const WORD: &str = "\u{0635}\u{0641}\u{062D}\u{0629}";

/// `said` as a file has it: `[`…`]` is marked `<w:rtl/>`, `{CODE|stored}` is a
/// field.
fn paragraph(said: &str, rtl: bool) -> engine::Paragraph {
    let mut p = engine::Paragraph::default();
    p.props.direction = rtl.then_some(engine::TextDirection::Rtl);
    let (mut marked, mut code, mut field) = (0, None::<String>, None);
    for c in said.replace('@', WORD).chars() {
        let at = p.text.len() as u32;
        match (c, &mut code) {
            ('[', _) => marked = at,
            (']', _) => p.spans.push(engine::StyleRun {
                start: marked,
                end: at,
                style: engine::SpanStyle {
                    rtl: Some(true),
                    ..Default::default()
                },
            }),
            ('{', _) => code = Some(String::new()),
            ('|', Some(_)) => field = Some((at, code.take().expect("a code"))),
            ('}', _) => {
                let (start, instruction) = field.take().expect("a result");
                p.fields.push(engine::Field {
                    start,
                    end: at,
                    instruction,
                    span: None,
                    source: None,
                });
            }
            (c, Some(code)) => code.push(c),
            (c, None) => p.text.push(c),
        }
    }
    p
}

/// `p` in the body, in a header and in a footer of one page, each time in the
/// text, in a table cell and in a text box, and in a footnote.
fn everywhere(p: &engine::Paragraph) -> DocumentTree {
    let block = || engine::Block::Paragraph(p.clone());
    let story = || {
        let table = super::field_cell_tests::table_of(vec![vec![vec![block()]]]);
        let boxed = super::box_field_tests::with_box(Default::default(), vec![p.clone()], 4);
        let boxed = engine::Block::Paragraph(boxed);
        vec![block(), engine::Block::Table(table), boxed]
    };
    let notes = note_separators("footnote", "")
        + "<w:footnote w:id=\"1\"><w:p><w:r><w:t>note</w:t></w:r></w:p></w:footnote>";
    let body = format!("<w:p>{}</w:p><w:sectPr/>", note_reference("footnote", 1));
    let bytes = notes_docx(&body, &notes, "", "", "");
    let mut doc = format_docx::read_docx(&bytes).expect("a document").document;
    doc.footnote_stories.get_mut(&1).expect("the note").body = vec![block()];
    for (at, block) in story().into_iter().enumerate() {
        doc.blocks.insert(at, block);
    }
    let at = || engine::LogicalPos::new(engine::BlockPath::top(0), 0);
    let role = engine::HeaderFooterRole::Default;
    doc.with_updated_header_part("head", story())
        .with_updated_footer_part("foot", story())
        .set_section_hf_ref_at(at(), true, role, Some("head"))
        .set_section_hf_ref_at(at(), false, role, Some("foot"))
}

/// Every box of the first page that shows the paragraph of [`everywhere`], with
/// the story it is in and whether that is a header or a footer.
fn boxes(e: &Engine) -> Vec<(String, bool, ParagraphBox)> {
    let (mut pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    let page = pages.remove(0);
    let mut out = Vec::new();
    let mut add = |story: &str, in_band: bool, blocks: &[LayoutBlock]| {
        for block in blocks {
            match block {
                LayoutBlock::Paragraph(pb) => out.push((story.to_string(), in_band, pb.clone())),
                LayoutBlock::Table(t) => {
                    let inner = t
                        .rows
                        .iter()
                        .flat_map(|r| &r.cells)
                        .flat_map(|c| &c.content);
                    let inner = inner.filter_map(|b| b.as_paragraph());
                    out.extend(inner.map(|pb| (format!("a cell of {story}"), in_band, pb.clone())));
                }
            }
        }
    };
    add("the body", false, &page.blocks[..2]);
    for (story, band) in [("the header", &page.header), ("the footer", &page.footer)] {
        add(story, true, &band.as_ref().expect("a band").blocks[..2]);
    }
    for frame in &page.floats {
        let Some(shown) = frame.text_box.as_deref() else {
            continue;
        };
        let in_band = matches!(
            frame.anchor,
            layout::FloatAnchorRef::Header { .. } | layout::FloatAnchorRef::Footer { .. }
        );
        let story = if in_band { "a band" } else { "the body" };
        add(&format!("a box of {story}"), in_band, &shown.blocks);
    }
    for entry in &page.footnotes.entries {
        add("a footnote", false, &entry.blocks);
    }
    out
}

/// The line `pb` paints of `source`, from left to right.
fn seen(pb: &ParagraphBox, source: &engine::Paragraph) -> String {
    let of_run = |run: &layout::VisualRun| {
        let text = match &run.reads_as {
            Some(layout::ReadsAs::Live(live)) => live.text.as_str(),
            _ => &source.text[run.source_range.start as usize..run.source_range.end as usize],
        };
        match run.direction {
            ShapingDirection::Rtl => text.chars().rev().collect(),
            ShapingDirection::Ltr => text.to_string(),
        }
    };
    let backwards: String = WORD.chars().rev().collect();
    let runs = pb.lines.iter().flat_map(|line| &line.runs);
    runs.map(of_run)
        .collect::<String>()
        .replace(&backwards, "@")
}

/// What Word prints, from left to right: in a left-to-right paragraph of the
/// text and of a header or footer, then in a right-to-left one of both.
const LINES: [(&str, [&str; 2], [&str; 2]); 9] = [
    /* `Page 2 / صفحة 2`, the footer of the issue. */
    (
        "Page {PAGE|9} / [@ ]{PAGE|9}",
        ["Page 1 /  @1", "Page 1 / 1 @"],
        ["1 @Page 1 / ", "1 @Page 1 / "],
    ),
    (
        "[@ ]{PAGE|9}[ @ ]{NUMPAGES|9}",
        [" @1 @ 1", "1 @ 1 @"],
        ["1 @ 1 @", "1 @ 1 @"],
    ),
    (
        "[@ ]{PAGE|9} end",
        [" @1 end", "1 @ end"],
        ["1 end @", " end1 @"],
    ),
    /* What is no number of the page stands like typed digits. */
    ("[@ ]{QUOTE x|12 34}", [" @12 34"; 2], ["12 34 @"; 2]),
    ("[@ ]12 34", [" @12 34"; 2], ["12 34 @"; 2]),
    ("[@] {PAGE|9}", ["@ 1"; 2], [" 1@"; 2]),
    ("{PAGE|9}[ @]", ["1@ "; 2], ["@ 1"; 2]),
    /* Arabic that is not marked, as the rules of Unicode order it. */
    ("@ {PAGE|9}", ["1 @"; 2], ["1 @"; 2]),
    ("@ {QUOTE x|12 34}", ["34 12 @"; 2], ["34 12 @"; 2]),
];

#[test]
fn a_page_number_reads_with_the_word_in_front_of_it_in_a_header_alone() {
    let mut wrong = Vec::new();
    for (said, ltr, rtl) in LINES {
        for (direction, [in_text, in_a_band]) in [(false, ltr), (true, rtl)] {
            let p = paragraph(said, direction);
            let e = engine_with(everywhere(&p));
            let boxes = boxes(&e);
            assert_eq!(boxes.len(), 10, "{said}");
            for (place, in_band, pb) in boxes {
                let expected = if in_band { in_a_band } else { in_text };
                let seen = seen(&pb, &p);
                if seen != expected {
                    wrong.push(format!("{said:?} in {place}, rtl {direction}: {seen:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} of them: {wrong:#?}", wrong.len());
}

/// A document of these paragraphs.
fn document(paragraphs: &[&engine::Paragraph]) -> DocumentTree {
    let blocks = paragraphs
        .iter()
        .map(|p| engine::Block::Paragraph((*p).clone()));
    let mut doc = DocumentTree::from_text("");
    doc.blocks = blocks.collect();
    doc
}

/// An empty document with `p` in its footer.
fn in_a_footer(p: &engine::Paragraph) -> DocumentTree {
    let at = engine::LogicalPos::new(engine::BlockPath::top(0), 0);
    let role = engine::HeaderFooterRole::Default;
    DocumentTree::from_text("")
        .with_updated_footer_part("foot", vec![engine::Block::Paragraph(p.clone())])
        .set_section_hf_ref_at(at, false, role, Some("foot"))
}

/// The first line of the footer as it is seen.
fn footer_line(e: &Engine) -> String {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let source = &e.undo.current().footers.values().next().expect("a footer")[0];
    let shown = pages[0].footer.as_ref().expect("a footer");
    let shown = shown.blocks[0].as_paragraph().expect("text");
    seen(shown, source.as_paragraph().expect("text"))
}

/// The first line of the body as it is seen.
fn first_line(e: &Engine) -> String {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let source = e.undo.current().nth_paragraph(0).expect("text");
    seen(pages[0].blocks[0].as_paragraph().expect("text"), source)
}

fn enter_footer(e: &mut Engine) {
    let (page, area, slot) = (0, HeaderFooterArea::Footer, None);
    let entered = apply(e, Command::EnterHeaderFooter { page, area, slot });
    assert!(!matches!(entered, Event::Error { .. }), "{entered:?}");
}

/// The arrows go through the line as it is seen, one way and back.
#[test]
fn the_arrows_follow_the_line() {
    let mut wrong = Vec::new();
    let goes_on = [
        "[@ ]{QUOTE x|12 34}[ @]",
        "@ {QUOTE x|12 34} @ 5",
        "ab {QUOTE x|@ 1} @",
    ];
    for said in LINES.map(|(said, ..)| said).into_iter().chain(goes_on) {
        for rtl in [false, true] {
            let p = paragraph(said, rtl);
            let mut e = engine_with(document(&[&p]));
            wrong.extend(there_and_back(&mut e, rtl, Runs::Anyhow, said).err());
            let mut e = engine_with(in_a_footer(&p));
            enter_footer(&mut e);
            wrong.extend(there_and_back(&mut e, rtl, Runs::Anyhow, said).err());
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Issue #1456 — `34 12 @`: the result of the field stands in two pieces. One
/// press with Shift takes it, and both are covered.
#[test]
fn shift_covers_a_result_in_two_pieces() {
    let (from, to) = (WORD.len() as u32 + 1, WORD.len() as u32 + 6);
    for (rtl, direction) in [(false, MoveDirection::Right), (true, MoveDirection::Left)] {
        let p = paragraph("@ {QUOTE x|12 34}", rtl);
        let mut e = engine_with(document(&[&p]));
        let caret = bpos_top(0, from);
        let range = BridgeLogicalRange {
            start: caret.clone(),
            end: caret.clone(),
        };
        apply(&mut e, Command::SetSelection { range, caret });
        let extend = true;
        let pressed = apply(&mut e, Command::MoveCaret { direction, extend });
        let Event::SelectionChanged { range, rects, .. } = pressed else {
            panic!("{pressed:?}");
        };
        assert_eq!((range.start.offset, range.end.offset), (from, to));
        let geom = e.geometry_at_caret(&bpos_top(0, from)).expect("the line");
        let result = geom[0].runs.iter().filter(|r| r.src_start >= from);
        let result: Vec<&RunGeom> = result.collect();
        assert_eq!(result.len(), 3, "two numbers and the space between them");
        for run in result {
            let xs = run.slots.iter().map(|s| s.x);
            let (left, right) = xs.fold((f32::MAX, f32::MIN), |(l, r), x| (l.min(x), r.max(x)));
            let middle = (left + right) / 2.0;
            let covers = |r: &BridgeRect| r.x <= middle && middle <= r.x + r.w;
            assert!(rects.iter().any(covers), "rtl {rtl}: {middle} of {rects:?}");
        }
    }
}

/// What was opened looks the same after a crash and in the saved file, which
/// says of its runs what it said before.
#[test]
fn the_footer_stays_after_a_crash_and_in_the_saved_file() {
    let marks = |d: &DocumentTree| {
        let footer = &d.footers.values().next().expect("a footer")[0];
        let p = footer.as_paragraph().expect("text");
        (0..p.text.len() as u32)
            .map(|at| p.style_at(at).rtl)
            .collect::<Vec<_>>()
    };
    for (said, ltr, rtl) in LINES {
        for (direction, [_, expected]) in [(false, ltr), (true, rtl)] {
            let mut e = engine_with(in_a_footer(&paragraph(said, direction)));
            assert_eq!(footer_line(&e), expected, "{said}");
            let bytes = e.snapshot_bytes().expect("a snapshot");
            let mut after = engine_with(DocumentTree::from_text(""));
            after.restore_from_bytes(&bytes).expect("restored");
            assert_eq!(footer_line(&after), expected, "{said}, after a crash");

            let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
                panic!("saved");
            };
            let again = format_docx::read_docx(&bytes).expect("a document").document;
            assert_eq!(marks(&again), marks(e.undo.current()), "{said}");
            assert_eq!(footer_line(&engine_with(again)), expected, "{said}, saved");
        }
    }
}

/// F9 fills the numbers in anew; what the author said about them stays, and so
/// does the side they stand on.
#[test]
fn a_number_that_is_updated_stays_on_its_side() {
    let update = |doc: DocumentTree| {
        let mut e = engine_with(doc);
        apply(&mut e, Command::SelectAll);
        apply(&mut e, Command::UpdateFields);
        e
    };
    for (said, [in_text, _], _) in LINES {
        let e = update(document(&[&paragraph(said, false)]));
        assert_eq!(first_line(&e), in_text, "{said}");
    }
    let e = update(document(&[&paragraph("[@ {PAGE|9}]", false)]));
    assert_eq!(first_line(&e), "1 @", "a marked number stays marked");
}

/// Behind an Arabic word in a left-to-right line, by hand: digits that are
/// typed and a number that is put in stand on the same side, in the text and in
/// a footer.
#[test]
fn a_typed_number_and_an_inserted_one_stand_on_the_same_side() {
    let digit = |c: char| {
        let (at, text) = (None, c.to_string());
        Command::InsertText { at, text }
    };
    let kind = bridge::FieldKind::Page;
    for (number, expected) in [
        (vec![digit('1'), digit('2')], "Page 12 @"),
        (vec![Command::InsertField { at: None, kind }], "Page 1 @"),
    ] {
        for in_the_footer in [false, true] {
            let mut e = engine_with(DocumentTree::from_text(""));
            let line = match in_the_footer {
                true => footer_line,
                false => first_line,
            };
            if in_the_footer {
                enter_footer(&mut e);
            }
            for c in format!("Page {WORD} ").chars() {
                apply(&mut e, digit(c));
            }
            for command in &number {
                apply(&mut e, command.clone());
            }
            assert_eq!(line(&e), expected, "footer: {in_the_footer}");
            apply(&mut e, Command::Undo);
            apply(&mut e, Command::Redo);
            assert_eq!(line(&e), expected, "footer: {in_the_footer}");
        }
    }
}

/// The footer is printed as the page shows it, and both the clipboard and a
/// screen reader get the text in the order it is read: the word, then its
/// number.
#[test]
fn the_pdf_the_copy_and_the_mirror_agree() {
    let mut e = engine_with(in_a_footer(&paragraph(
        "Page {PAGE|9} / [@ ]{PAGE|9}",
        false,
    )));

    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::A1b) else {
        panic!("exported");
    };
    /* The letters as they stand on the paper, from the left. */
    let line = format_pdf::test_support::extracted_text(&bytes).remove(0);
    let word: String = WORD.chars().rev().collect();
    assert_eq!(line.trim(), format!("Page 1 / 1 {word}"));

    enter_footer(&mut e);
    apply(&mut e, Command::SelectAll);
    let include_docx = Some(false);
    let Event::ClipboardPayload { plain, html, .. } =
        apply(&mut e, Command::GetSelectionAsClipboard { include_docx })
    else {
        panic!("copied");
    };
    let read = |text: &str, what: &str| {
        let (_, behind) = text
            .split_once(WORD)
            .unwrap_or_else(|| panic!("{what}: {text}"));
        assert!(behind.contains(['1', '9']), "{what}: {text}");
    };
    read(&plain, "the copied text");
    read(&html, "the copied page");
    read(&format!("{:?}", e.build_a11y_nodes()), "the mirror");
}

/// A line in the cache is one of the same story and the same fields: neither
/// the text's nor one of typed digits is shown in a footer, whichever was laid
/// out first.
#[test]
fn the_cache_tells_a_footer_and_a_page_number_apart() {
    let number = paragraph("[@ ]{PAGE|1}", false);
    let quote = paragraph("[@ ]{QUOTE x|1}", false);
    assert_eq!((&number.text, &number.spans), (&quote.text, &quote.spans));
    let with_text = |footer: &engine::Paragraph, text: &engine::Paragraph| {
        let mut doc = in_a_footer(footer);
        doc.blocks = std::iter::once(engine::Block::Paragraph(text.clone())).collect();
        doc
    };
    let mut e = engine_with(with_text(&number, &number));
    for (footer, text, expected) in [
        (&number, &number, ["1 @", " @1"]),
        (&quote, &number, [" @1", " @1"]),
        (&number, &quote, ["1 @", " @1"]),
        (&quote, &quote, [" @1", " @1"]),
        (&number, &number, ["1 @", " @1"]),
    ] {
        e.undo.push(with_text(footer, text));
        assert_eq!([footer_line(&e), first_line(&e)], expected);
    }
}
