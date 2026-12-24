use super::*;
use crate::box_field_tests::{boxes, screen, with_box, with_fields};
use crate::live_field_tests::painted_lines;
use crate::shared_page_tests::{INCH, LETTER, apply, sect};
use crate::tests::test_engine_with_doc;
use crate::varied_documents::Rng;
use engine::Block;

/// Paragraphs, each in a style or in none; a field at every `{CODE|stored}`.
pub(super) fn doc_of(texts: &[(&str, String)]) -> DocumentTree {
    let blocks = texts.iter().map(|(_, t)| Block::Paragraph(with_fields(t)));
    let mut doc = DocumentTree::from_text("");
    doc.blocks = blocks.collect();
    for (b, (style, _)) in (0..).zip(texts).filter(|(_, (s, _))| !s.is_empty()) {
        let at = || engine::LogicalPos::new(EngineBlockPath::top(b), 0);
        doc = doc.set_paragraph_style(at(), at(), Some((*style).to_owned()));
    }
    doc
}

/// `doc` with `line` as the header of all its pages.
pub(super) fn under(doc: &DocumentTree, line: engine::Paragraph) -> DocumentTree {
    doc.with_updated_header_part("ngeHdr1317", vec![Block::Paragraph(line)])
        .set_section_hf_ref_at(
            engine::LogicalPos::new(EngineBlockPath::top(0), 0),
            true,
            engine::HeaderFooterRole::Default,
            Some("ngeHdr1317"),
        )
}

/// What the header of every page paints.
pub(super) fn heads(doc: &DocumentTree, pages: &[PageBox]) -> Vec<String> {
    let of = |page: &PageBox| {
        let band = page.header.as_ref().expect("a header");
        let rid = band.source_rid.as_deref().expect("its part");
        let lines = band.blocks.iter().zip(&doc.headers[rid]);
        let text = |(block, source): (&LayoutBlock, &Block)| {
            let source = source.as_paragraph().expect("text");
            let shown = painted_lines(block.as_paragraph().expect("text"), source);
            shown.concat().replace('\u{FFFC}', "")
        };
        lines.map(text).collect::<Vec<_>>().join("\n")
    };
    pages.iter().map(of).collect()
}

pub(super) fn shown(doc: DocumentTree) -> Vec<String> {
    let e = test_engine_with_doc(doc);
    heads(e.undo.current(), &screen(&e))
}

pub(super) const BREAK: &str = "\u{000C}";

/// Five pages: a preface, two chapters on one page, a page without a heading,
/// a third chapter and another page of it.
fn report() -> DocumentTree {
    let text = |t: &str| ("", t.to_owned());
    let title = |t: &str| ("Heading1", t.to_owned());
    doc_of(&[
        text("Preface"),
        text(BREAK),
        title("One"),
        text("text"),
        title("Two"),
        text(BREAK),
        text("more of it"),
        text(BREAK),
        title("Three"),
        text(BREAK),
        text("the end"),
    ])
}

#[test]
fn every_header_names_the_chapter_of_its_page() {
    let line = with_fields("{STYLEREF \"Heading 1\"|x} to {STYLEREF 1 \\l|x}, {PAGE|1}");
    assert_eq!(
        shown(under(&report(), line)),
        [
            "One to One, 1",
            "One to Two, 2",
            "Two to Two, 3",
            "Three to Three, 4",
            "Three to Three, 5"
        ]
    );
    let none = shown(under(&report(), with_fields("{STYLEREF 2|x}")));
    assert_eq!(none.len(), 5);
    let said = "Error! No text of specified style in document.";
    assert!(none.iter().all(|head| head == said), "{none:?}");
    /* What is no style of this document says what the file says. */
    let kept = shown(under(&report(), with_fields("{STYLEREF Nobody|as it was}")));
    assert!(kept.iter().all(|head| head == "as it was"), "{kept:?}");
}

/// One long table, a heading in some of its rows.
#[test]
fn a_title_in_a_table_over_pages_counts_where_its_row_stands() {
    let row = |n: usize| {
        let (style, text) = match n {
            10 => ("Heading1", "First".to_owned()),
            70 => ("Heading1", "Second".to_owned()),
            75 => ("Heading1", "Third".to_owned()),
            _ => ("Normal", format!("row {n}")),
        };
        format!(
            "<w:tr><w:tc><w:tcPr><w:tcW w:w=\"9000\" w:type=\"dxa\"/></w:tcPr><w:p><w:pPr>\
             <w:pStyle w:val=\"{style}\"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p></w:tc></w:tr>"
        )
    };
    let table = format!(
        "<w:tbl><w:tblGrid><w:gridCol w:w=\"9000\"/></w:tblGrid>{}</w:tbl><w:p/>",
        (0..150).map(row).collect::<String>()
    );
    let bytes =
        format_docx::test_fixtures::settings_docx(&table, &sect("", LETTER, INCH, ""), "", "");
    let doc = format_docx::read_docx(&bytes).expect("reads").document;
    let line = with_fields("{STYLEREF 1|x} to {STYLEREF 1 \\l|x}");
    let heads = shown(under(&doc, line));
    let (second, others) = heads.split_first().expect("a page");
    assert_eq!(second, "First to First");
    assert_eq!(others[0], "Second to Third");
    assert!(others.len() > 1, "{heads:?}");
    assert!(
        others[1..].iter().all(|h| h == "Third to Third"),
        "{heads:?}"
    );
}

/// A dictionary: every page names its first and its last word.
#[test]
fn words_in_a_character_style_count_on_the_page_they_stand_on() {
    let mut text = String::new();
    let mut spans = Vec::new();
    for n in 0..60 {
        let start = text.len() as u32;
        text += &format!("word{n:02}");
        let style = engine::SpanStyle {
            char_style: Some("Entry".into()),
            ..Default::default()
        };
        let end = text.len() as u32;
        spans.push(engine::StyleRun { start, end, style });
        text += &format!(": {}. ", ["what it means"; 9].join(", "));
    }
    let mut doc = doc_of(&[("", text)]);
    let style = engine::CharacterStyle {
        id: "Entry".into(),
        name: "Entry".into(),
        ..Default::default()
    };
    doc.char_styles.insert("Entry".into(), style);
    if let Some(Block::Paragraph(p)) = doc.blocks.get_mut(0) {
        p.spans = spans;
    }
    let line = with_fields("{STYLEREF Entry|x}-{STYLEREF Entry \\l|x}");
    let heads = shown(under(&doc, line));
    assert!(heads.len() > 1, "{heads:?}");
    let ends: Vec<_> = heads.iter().filter_map(|h| h.split_once('-')).collect();
    assert_eq!(ends.first().map(|e| e.0), Some("word00"));
    assert_eq!(ends.last().map(|e| e.1), Some("word59"));
    let number = |word: &str| word.trim_start_matches("word").parse::<u32>().expect("one");
    for (page, next) in ends.iter().zip(&ends[1..]) {
        assert_eq!(number(page.1) + 1, number(next.0), "{ends:?}");
    }
}

#[test]
fn a_box_in_the_header_and_an_export_say_it_too() {
    let boxed = vec![with_fields("[{STYLEREF 1 \\l|x}]")];
    let doc = under(&report(), with_box(with_fields("head"), boxed, 3));
    let e = test_engine_with_doc(doc);
    let pages = screen(&e);
    let said: Vec<_> = pages.iter().flat_map(|page| boxes(&page.floats)).collect();
    let expected = ["[One]", "[Two]", "[Two]", "[Three]", "[Three]"];
    assert_eq!(said, expected);
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::A1b) else {
        panic!("exported");
    };
    let pages = format_pdf::test_support::extracted_text(&bytes);
    for (text, said) in pages.iter().zip(expected) {
        assert!(text.contains(said), "{said}: {text}");
    }
}

/// Two sections, of two pages and of three.
#[test]
fn a_page_knows_its_section_and_how_long_that_is() {
    let field = |code: &str| {
        format!("<w:fldSimple w:instr=\"{code}\"><w:r><w:t>9</w:t></w:r></w:fldSimple>")
    };
    let line = |text: &str| {
        let (said, of) = (field("SECTION"), field("SECTIONPAGES \\* ROMAN"));
        format!("<w:p><w:r><w:t>{text}</w:t></w:r>{said}{of}</w:p>")
    };
    let page = "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>";
    let ends = format!("<w:p><w:pPr>{}</w:pPr></w:p>", sect("", LETTER, INCH, ""));
    let body = [
        line("a"),
        page.into(),
        line("b"),
        ends,
        line("c"),
        page.into(),
        line("d"),
        page.into(),
        line("e"),
    ];
    let bytes = format_docx::test_fixtures::settings_docx(
        &body.concat(),
        &sect("", LETTER, INCH, ""),
        "",
        "",
    );
    let doc = format_docx::read_docx(&bytes).expect("reads").document;
    let doc = under(
        &doc,
        with_fields("{SECTION \\* ALPHABETIC|x}: {SECTIONPAGES|x}"),
    );
    let e = test_engine_with_doc(doc);
    let pages = screen(&e);
    assert_eq!(heads(e.undo.current(), &pages[..2]), ["A: 2", "A: 2"]);
    let doc = e.undo.current();
    let mut said = String::new();
    for (page, paths) in pages
        .iter()
        .zip(&e.build_pages(1.0, false, None).expect("it").2)
    {
        for (block, path) in page.blocks.iter().zip(paths) {
            let source = doc.paragraph_at_path(path).expect("text");
            said += &painted_lines(block.as_paragraph().expect("text"), source).concat();
        }
    }
    let said: String = said.split_whitespace().collect();
    assert_eq!(said, "a1IIb1IIc2IIId2IIIe2III");
}

/// Issue #1337 — a header that begins to ask is answered on all of its pages,
/// though none of them is laid out for a letter in it.
#[test]
fn a_header_that_asks_anew_is_answered_on_every_page() {
    let mut e = test_engine_with_doc(under(&report(), with_fields("in: ")));
    e.lazy_layout.min_target_y = 1.0e9;
    let layout = |e: &Engine| {
        e.ensure_layout_snapshot(e.scale(), true, e.band_target())
            .expect("a layout");
        let snapshot = e.layout_snapshot.borrow();
        let pages = &snapshot.as_ref().expect("a snapshot").pages;
        let asked = pages.iter().filter(|p| !p.decor.texts.is_empty()).count();
        (heads(e.undo.current(), pages), asked)
    };
    let before = layout(&e);
    assert_eq!(before.1, 0);
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    let chapter = Command::InsertField {
        at: None,
        kind: bridge::FieldKind::ChapterTitle,
    };
    let bands = incremental_layout::tally().bands;
    apply(&mut e, chapter);
    let (now, asked) = layout(&e);
    assert_eq!(asked, 5);
    assert_eq!(now, shown(e.undo.current().clone()), "as laid out in full");
    let chapters: Vec<_> = now.iter().map(|head| head.replace("in: ", "")).collect();
    assert_eq!(chapters, ["One", "One", "Two", "Three", "Three"]);
    let (at, text) = (None, "!".into());
    apply(&mut e, Command::InsertText { at, text });
    let (longer, _) = layout(&e);
    assert_eq!(longer, shown(e.undo.current().clone()), "a letter more");
    assert!(longer != now);
    for was in [(now, asked), before] {
        apply(&mut e, Command::Undo);
        assert_eq!(layout(&e), was);
    }
    assert!(incremental_layout::tally().bands >= bands + 4);
}

/// 300 headings, a header that names them: a letter costs its page, a letter in
/// a heading its page and the headers of its chapter.
#[test]
fn a_letter_costs_its_own_page() {
    let mut rng = Rng::new(1317);
    let mut texts = Vec::new();
    for n in 0..300 {
        texts.push(("Heading1", format!("Chapter {n}")));
        for _ in 0..1 + rng.below(30) {
            texts.push(("", "some words of the text ".repeat(1 + rng.below(9))));
        }
    }
    let doc = under(
        &doc_of(&texts),
        with_fields("{STYLEREF 1|x}/{STYLEREF 1 \\l|x}"),
    );
    let mut e = test_engine_with_doc(doc);
    e.lazy_layout.min_target_y = 1.0e9;
    let snapshot = |e: &Engine| {
        e.ensure_layout_snapshot(e.scale(), true, e.band_target())
            .expect("a layout");
        let snapshot = e.layout_snapshot.borrow();
        let snapshot = snapshot.as_ref().expect("a snapshot");
        let stamps: Vec<u64> = snapshot.facts.iter().map(|f| f.stamp).collect();
        (heads(e.undo.current(), &snapshot.pages), stamps)
    };
    let mut was = snapshot(&e);
    assert!(was.0.len() > 100, "{} pages", was.0.len());
    let titles: Vec<usize> = (0..texts.len())
        .filter(|&i| !texts[i].0.is_empty())
        .collect();
    for at in [1, titles[150] + 1, titles[150], titles[0], titles[299]] {
        let before = incremental_layout::tally();
        let text = "Q".into();
        let at_block = Some(bpos_top(at as u32, 0));
        apply(&mut e, Command::InsertText { at: at_block, text });
        let now = snapshot(&e);
        let after = incremental_layout::tally();
        let laid_out = after.fresh_pages - before.fresh_pages;
        assert!(
            laid_out <= 3 * (after.layouts - before.layouts),
            "{laid_out} pages"
        );
        assert_eq!(after.lost, before.lost);
        let other = |(a, b): &(&u64, &u64)| a != b;
        let painted = was.1.iter().zip(&now.1).filter(other).count();
        let titled = was.0.iter().zip(&now.0).filter(|(a, b)| a != b).count();
        assert!(painted <= titled + 3, "{painted} painted, {titled} titled");
        if texts[at].0.is_empty() {
            assert!(
                titled <= laid_out,
                "{titled} titled for a letter of the text"
            );
        } else {
            assert!(titled > 0, "block {at}");
        }
        was = now;
    }
    let fresh = shown(e.undo.current().clone());
    assert_eq!(was.0, fresh, "as laid out in full");
}

/// F9 stores what the first page shows, in one undo step, and has nothing to do
/// the next time; a save leaves a header nobody edited alone.
#[test]
fn an_update_stores_the_first_page_and_a_save_nothing() {
    let doc = under(&report(), with_fields("{STYLEREF 1 \\l|x}"));
    let mut e = test_engine_with_doc(doc);
    let stored = |doc: &DocumentTree| {
        let part = &doc.headers["ngeHdr1317"][0];
        part.as_paragraph().expect("text").text.clone()
    };
    let mut doc = e.undo.current().clone();
    doc.hf_dirty = Default::default();
    e.undo.push(doc);
    let (saved, _) = e.restamped_document(false);
    assert_eq!(stored(&saved), "x");
    let depth = e.undo.depth();
    apply(&mut e, Command::UpdateFields);
    assert_eq!(
        (stored(e.undo.current()).as_str(), e.undo.depth()),
        ("One", depth + 1)
    );
    apply(&mut e, Command::UpdateFields);
    assert_eq!(e.undo.depth(), depth + 1, "nothing left to store");
}

/// Every key asks which page fields the text has. It reads what it changed:
/// one paragraph of many, one row of a long table. The answer is the one a
/// walk over everything gives.
#[test]
fn a_key_reads_its_own_paragraph_for_page_fields() {
    let read = || READ.with(std::cell::Cell::get);
    let row = |text: &str| engine::TableRow {
        cells: vec![engine::TableCell {
            blocks: vec![Block::Paragraph(with_fields(text))],
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut doc = doc_of(&vec![("", "text".to_owned()); 300]);
    let rows = (0..100).map(|_| row("cell"));
    doc.blocks.push_back(Block::Table(engine::Table {
        rows: rows.collect(),
        ..Default::default()
    }));
    let sections = doc.effective_sections();
    let first = Asked::of(&doc, &sections, None);
    assert!(!first.needs_every_page());

    let mut last = (doc, first);
    let table = last.0.blocks.len() - 1;
    for (in_table, text, all) in [
        (false, "{NUMPAGES|9}", true),
        (true, "{SECTIONPAGES|9}", true),
        (false, "letters", true),
        (true, "more letters", false),
    ] {
        let mut doc = last.0.clone();
        match doc.blocks.get_mut(if in_table { table } else { 150 }) {
            Some(Block::Table(t)) => *t.rows.get_mut(50).expect("a row") = row(text),
            Some(block) => *block = Block::Paragraph(with_fields(text)),
            None => panic!("a block"),
        }
        let before = read();
        let asked = Asked::of(&doc, &sections, Some((&last.0, &last.1)));
        let cost = read() - before;
        assert!(cost <= 8, "{text}: {cost} paragraphs");
        assert_eq!(asked.needs_every_page(), all, "{text}");
        let whole = Asked::of(&doc, &sections, None);
        assert_eq!(whole.needs_every_page(), all, "{text}");
        last = (doc, asked);
    }
}
