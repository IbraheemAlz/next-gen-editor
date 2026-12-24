//! Issue #1321 — a reader of a tagged file's structure tree gets every text in
//! the order it is read, a right-to-left one too, and the page's own codes stay
//! as they are painted. `test_support::structure_tree` reads the tree and checks
//! it against the parent tree.

use super::semantic_tests::{contains, export_with, page, para, stack};
use super::test_support::structure_tree;
use super::*;

/// The tagged file of `blocks`, one page each. A PDF/A-1b one is written plain,
/// a PDF/UA one packed: the same tree in both.
fn tagged(pages: Vec<Vec<LayoutBlock>>, texts: &[&str], sem: &PdfSemantics) -> Vec<u8> {
    let stack = stack();
    let pages: Vec<PageBox> = pages.into_iter().map(page).collect();
    let of = |profile| {
        let options = PdfExportOptions::new(profile).with_tagging(true);
        export_with(&pages, &stack, texts, sem, options)
    };
    let (plain, packed) = (of(PdfProfile::A1b), of(PdfProfile::Ua1));
    assert_eq!(structure_tree(&plain), structure_tree(&packed));
    plain
}

fn told(of: &[(&str, &str)]) -> Vec<(String, String)> {
    of.iter().map(|&(e, t)| (e.into(), t.into())).collect()
}

fn paragraph(text: &str, id: u32, marker: Option<&str>, rtl: bool) -> LayoutBlock {
    LayoutBlock::Paragraph(para(&stack(), text, id, marker, rtl))
}

fn of_paragraphs(paragraphs: Vec<ParagraphSemantics>) -> PdfSemantics {
    PdfSemantics {
        paragraphs,
        ..Default::default()
    }
}

/// Words, numbers and Latin letters in one line, vowel signs, the letters of لا
/// and of لله, Arabic digits, and Arabic words in an English line.
#[test]
fn a_right_to_left_text_is_told_from_its_beginning() {
    let texts = [
        "في سنة 2026 أطلقت شركة Microsoft الإصدار 5.0 بسعر 25% أقل.",
        "الْحَمْدُ لِلَّهِ رَبِّ الْعَالَمِينَ",
        "لا إله إلا الله",
        "بلغ العدد ١٢٣٤ في ٢٠٢٦/١٢/٢٥",
        "The word سلام means peace and محمد علي is a name.",
        "لا",
    ];
    let blocks = (0..).zip(texts);
    let blocks = blocks.map(|(id, text)| paragraph(text, id, None, id != 4));
    let pdf = tagged(vec![blocks.collect()], &texts, &PdfSemantics::default());
    let told: Vec<(String, String)> = structure_tree(&pdf);
    let expected = texts.map(|text| ("P".to_string(), text.to_string()));
    assert_eq!(told, expected);
}

/// The lines of a long paragraph follow each other, and a word at the end of a
/// line is parted from the first one of the next.
#[test]
fn a_paragraph_of_several_lines_is_one_text() {
    let text = "الشعوب والثقافات المختلفة في هذا العالم الواسع ".repeat(6);
    let text = text.trim_end();
    let block = paragraph(text, 0, None, true);
    let lines = block.as_paragraph().unwrap().lines.len();
    assert!(lines > 2, "precondition: {lines} lines");
    let pdf = tagged(vec![vec![block]], &[text], &PdfSemantics::default());
    assert_eq!(structure_tree(&pdf), told(&[("P", text)]));
}

/// What is painted as it is read needs nothing more.
#[test]
fn a_left_to_right_text_is_told_by_the_file_itself() {
    let texts = ["Plain words, 25% of them.", "1 + 1 = 2"];
    let blocks = (0..).zip(texts);
    let blocks = blocks.map(|(id, text)| paragraph(text, id, Some("1."), false));
    let pdf = tagged(vec![blocks.collect()], &texts, &PdfSemantics::default());
    assert!(!contains(&pdf, b"/ActualText"));
    assert_eq!(
        structure_tree(&pdf),
        told(&[("P", "1.Plain words, 25% of them."), ("P", "1.1 + 1 = 2"),])
    );
}

/// Issue #797 — a right-to-left line paints the text in front of a link last,
/// and the next line, the text behind the link, right after it. The tree has the
/// link between the two all the same, with its element and its annotation.
#[test]
fn a_link_stays_a_link_between_its_words() {
    let link = "موقع الشركة";
    let behind = "لمعرفة المزيد من الأخبار ".repeat(8);
    let text = format!("زوروا {link} {}", behind.trim_end());
    let start = text.find(link).unwrap() as u32;
    let sem = of_paragraphs(vec![ParagraphSemantics {
        links: vec![LinkSpan {
            start,
            end: start + link.len() as u32,
            target: LinkTarget::Uri("https://a.example/".into()),
        }],
        ..Default::default()
    }]);
    let block = paragraph(&text, 0, None, true);
    assert!(block.as_paragraph().unwrap().lines.len() > 1);
    let pdf = tagged(vec![vec![block]], &[&text], &sem);
    let behind = format!(" {}", behind.trim_end());
    assert_eq!(
        structure_tree(&pdf),
        told(&[("P/Span", "زوروا "), ("P/Link", link), ("P/Span", &behind)])
    );
    assert!(contains(&pdf, b"/Type /OBJR"), "the link's annotation");
}

/// A number stands in front of its item, and a list in an item stays a list.
#[test]
fn a_list_tells_its_numbers_and_its_items() {
    let texts = ["المادة الأولى", "الفقرة الثانية", "Third item"];
    let item = |level, marker: &str| ParagraphSemantics {
        list: Some(ListSemantics {
            level,
            marker: marker.into(),
        }),
        ..Default::default()
    };
    let sem = of_paragraphs(vec![item(0, "10."), item(1, "أ."), item(0, "11.")]);
    let blocks = vec![
        paragraph(texts[0], 0, Some("10."), true),
        paragraph(texts[1], 1, Some("أ."), true),
        paragraph(texts[2], 2, Some("11."), false),
    ];
    let pdf = tagged(vec![blocks], &texts, &sem);
    assert_eq!(
        structure_tree(&pdf),
        told(&[
            ("L/LI/Lbl", "10."),
            ("L/LI/LBody/Span", texts[0]),
            ("L/LI/LBody/L/LI/Lbl", "أ."),
            ("L/LI/LBody/L/LI/LBody", texts[1]),
            ("L/LI/Lbl", "11."),
            ("L/LI/LBody", texts[2]),
        ])
    );
}

/// The number of a heading is told with it, a space between the two.
#[test]
fn a_numbered_heading_is_told_with_its_number() {
    let text = "المقدمة العامة";
    let sem = of_paragraphs(vec![ParagraphSemantics {
        heading: Some(1),
        title: text.into(),
        list: Some(ListSemantics::default()),
        lang: Some("ar".into()),
        ..Default::default()
    }]);
    let block = paragraph(text, 0, Some("1."), true);
    let pdf = tagged(vec![vec![block]], &[text], &sem);
    assert_eq!(structure_tree(&pdf), told(&[("H1", "1. المقدمة العامة")]));
    assert!(contains(&pdf, b"/Lang (ar)"));
}

/// Each page tells its own part of a paragraph that goes on over the page's
/// end.
#[test]
fn a_paragraph_on_two_pages_is_told_page_by_page() {
    let text = "الشعوب والثقافات المختلفة في هذا العالم الواسع ".repeat(6);
    let text = text.trim_end();
    let whole = para(&stack(), text, 0, None, true);
    let (mut head, mut tail) = (whole.clone(), whole);
    let cut = head.lines[2].source_start as usize;
    head.lines.truncate(2);
    tail.lines.drain(..2);
    let blocks = [head, tail].map(|part| vec![LayoutBlock::Paragraph(part)]);
    let pdf = tagged(blocks.to_vec(), &[text], &PdfSemantics::default());
    let (first, second) = text.split_at(cut);
    assert_eq!(
        structure_tree(&pdf),
        told(&[("P/Span", first), ("P/Span", second)])
    );
}

/// The cell of a table holds its text without an element of its own.
#[test]
fn a_cell_tells_its_text() {
    let cell = |cell, header| ParagraphSemantics {
        cells: vec![CellSemantics {
            cell,
            header,
            ..Default::default()
        }],
        ..Default::default()
    };
    let texts = ["الاسم", "المدينة"];
    let sem = of_paragraphs(vec![cell(0, true), cell(1, false)]);
    let blocks = (0..).zip(texts);
    let blocks = blocks.map(|(id, text)| paragraph(text, id, None, true));
    let pdf = tagged(vec![blocks.collect()], &texts, &sem);
    assert_eq!(
        structure_tree(&pdf),
        told(&[("Table/TR/TH", texts[0]), ("Table/TR/TD", texts[1])])
    );
}

/// A field that shows its value of this page (issue #784) is told as shown,
/// though the document stores another text for it.
#[test]
fn a_field_is_told_as_it_is_shown() {
    use layout::{LiveText, ReadsAs};
    let (stored, shown) = ("يوم س", "يوم الأحد");
    let mut p = para(&stack(), shown, 0, None, true);
    let run = &mut p.lines[0].runs[0];
    let clusters: Vec<u32> = run.glyphs.iter().map(|g| g.cluster).collect();
    /* All of the value stands at the one letter that is stored. */
    let field = stored.find('س').unwrap() as u32;
    for g in run.glyphs.iter_mut() {
        g.cluster = g.cluster.min(field);
    }
    run.source_range = 0..stored.len() as u32;
    run.reads_as = Some(ReadsAs::Live(std::sync::Arc::new(LiveText {
        text: shown.into(),
        clusters,
    })));
    let pages = vec![vec![LayoutBlock::Paragraph(p)]];
    let pdf = tagged(pages, &[stored], &PdfSemantics::default());
    assert_eq!(structure_tree(&pdf), told(&[("P", shown)]));
}

/// The content of the page is that of a file without all this: its codes stand
/// as they are painted, with no mark more in them.
#[test]
fn the_page_itself_stays_as_it_is_painted() {
    let texts = ["كلمة ثم كلمة", "Words"];
    let blocks = vec![
        paragraph(texts[0], 0, None, true),
        paragraph(texts[1], 1, None, false),
    ];
    let pdf = tagged(vec![blocks], &texts, &PdfSemantics::default());
    let content = test_support::content_streams(&pdf).concat();
    let content = String::from_utf8_lossy(&content).into_owned();
    assert_eq!(content.matches(" BDC").count(), 2, "{content}");
    assert_eq!(content.matches("BMC").count(), 0, "{content}");
    let painted = test_support::extracted_text(&pdf).concat();
    let from_its_end: String = texts[0].chars().rev().collect();
    assert_eq!(painted, format!("{from_its_end}\nWords\n"));
}
