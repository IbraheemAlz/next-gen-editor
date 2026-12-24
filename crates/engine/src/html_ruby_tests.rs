//! Issue #1189 — a word with a small text over it, in HTML and out of it.

use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::phonetic_guide::{CLOSE, GuideAlign, PhoneticGuide};
use crate::{
    Block, DocumentTree, MarkerRole, Paragraph, SourceMarker, SourceMarkup, TextDirection,
};

fn pasted(html: &str) -> Vec<Paragraph> {
    let doc = DocumentTree::from_text("");
    let blocks = from_html_blocks_into(html, &mut HtmlTarget::new(&doc));
    let paragraphs = blocks.into_iter().filter_map(|b| match b {
        Block::Paragraph(p) => Some(p),
        Block::Table(_) => None,
    });
    paragraphs.collect()
}

fn copied(p: Paragraph) -> String {
    let doc = DocumentTree::from_text("");
    to_clipboard_html(&[Block::Paragraph(p)], &doc).html
}

/// The words of `p` that have a small text, each with it.
fn guides(p: &Paragraph) -> Vec<(&str, PhoneticGuide)> {
    let words = p.guided_words().into_iter();
    let read = words.map(|(word, open)| {
        let text = &p.text[word.start as usize..word.end as usize];
        (text, PhoneticGuide::read(open).expect("a guide"))
    });
    read.collect()
}

fn said(p: &Paragraph) -> Vec<(&str, String)> {
    let all = guides(p).into_iter();
    all.map(|(word, guide)| (word, guide.text())).collect()
}

/// `text` with `small` over its first `word`.
fn guided(text: &str, word: &str, guide: &PhoneticGuide) -> Paragraph {
    let from = text.find(word).expect("the word");
    let marker = |at: usize, xml: &[u8], role: MarkerRole| SourceMarker {
        at: at as u32,
        xml: xml.to_vec(),
        role,
        ..SourceMarker::default()
    };
    let close_xml = CLOSE.to_vec();
    Paragraph {
        text: text.into(),
        source_markup: Some(Box::new(SourceMarkup {
            markers: vec![
                marker(
                    from,
                    &guide.open_xml(),
                    MarkerRole::Open { id: 7, close_xml },
                ),
                marker(from + word.len(), CLOSE, MarkerRole::Close { id: 7 }),
            ],
            text_len: text.len() as u32,
            ..SourceMarkup::default()
        })),
        ..Paragraph::default()
    }
}

/// Another program gets the element pages have for it; what comes back from
/// there is the guide again.
#[test]
fn a_guide_is_written_as_ruby_and_read_again() {
    for (align, css) in [
        (GuideAlign::Center, "center"),
        (GuideAlign::DistributeLetter, "space-between"),
        (GuideAlign::DistributeSpace, "space-around"),
        (GuideAlign::Left, "start"),
    ] {
        let guide = PhoneticGuide {
            align,
            ..PhoneticGuide::over("a <book>", 12.0)
        };
        let p = guided("read كتاب today", "كتاب", &guide);
        let html = copied(p);
        let element = format!(
            "read <ruby style=\"ruby-align:{css}\">كتاب<rt lang=\"en-US\" \
             style=\"font-size:6pt\">a &lt;book&gt;</rt></ruby> today"
        );
        assert!(html.contains(&element), "{html}");
        let back = pasted(&html);
        assert_eq!(back[0].text, "read كتاب today");
        let there = guides(&back[0]);
        assert_eq!(there.len(), 1);
        assert_eq!((there[0].0, there[0].1.align), ("كتاب", align));
        assert_eq!(there[0].1.text(), "a <book>");
    }
    /* Nothing to show, nothing to say. */
    let blank = guided("one", "one", &PhoneticGuide::over(" ", 12.0));
    let html = copied(blank);
    assert!(!html.contains("ruby"), "{html}");
}

/// The spellings pages have, with end tags and without.
#[test]
fn ruby_of_a_page_is_read_in_every_spelling() {
    for (html, text, words) in [
        (
            "漢<rp>(</rp><rt>かん</rt><rp>)</rp>",
            "漢",
            &[("漢", "かん")][..],
        ),
        (
            "漢<rp>(</rp><rt>かん</rt><rp>)</rp>字<rp>(</rp><rt>じ</rt><rp>)</rp>",
            "漢字",
            &[("漢", "かん"), ("字", "じ")],
        ),
        ("漢<rt>かん字<rt>じ", "漢", &[("漢", "かん字じ")]),
        (
            "<rb>漢</rb><rt>かん</rt><rb>字</rb><rt>じ</rt>",
            "漢字",
            &[("漢", "かん"), ("字", "じ")],
        ),
        ("<rb>漢<rb>字<rt>かん<rt>じ", "漢字", &[("漢字", "かんじ")]),
        (
            "<rb>漢<rtc><rt>かん</rt><rt>じ</rt></rtc>",
            "漢",
            &[("漢", "かんじ")],
        ),
        (
            " A  <b>B</b>C <rt> x\n <i>y</i>  z </rt>",
            "A BC",
            &[("A BC", "x y z")],
        ),
        ("A&amp;B<rt>&lt;x&gt;</rt>", "A&B", &[("A&B", "<x>")]),
        ("AB<rt></rt>", "AB", &[]),
        ("AB<rt><img src=\"x.png\"><br></rt>", "AB", &[]),
        /* Nothing under it: it is text. */
        ("<rt>x</rt>", "(x)", &[]),
        ("<rt>x</rt>AB<rt>y</rt>", "(x)AB", &[("(x)AB", "y")]),
    ] {
        let page = format!("<p>in <ruby>{html}</ruby> front</p>");
        let read = pasted(&page);
        assert_eq!(read.len(), 1, "{html}");
        assert_eq!(read[0].text, format!("in {text} front"), "{html}");
        let said = said(&read[0]);
        let said: Vec<_> = said.iter().map(|(w, s)| (*w, &s[..])).collect();
        assert_eq!(said, words, "{html}");
    }
    /* Without a `<ruby>` around it the element is any other one. */
    assert_eq!(pasted("<p>a<rt>b</rt><rp>c</rp></p>")[0].text, "abc");
}

/// Its sizes follow the word's, and each guide has its own ends.
#[test]
fn a_guide_of_a_page_is_as_large_as_its_word_asks() {
    let read = pasted(
        "<p dir=\"rtl\"><span style=\"font-size:20pt\"><ruby>كتاب<rt>book</rt></ruby></span> \
         <ruby>كتاب<rt>book</rt></ruby> <ruby lang=\"ja\">本<rt>ほん</rt></ruby></p>",
    );
    let p = &read[0];
    assert_eq!(p.props.direction, Some(TextDirection::Rtl));
    let there = guides(p);
    assert_eq!(there.len(), 3);
    let first = &there[0].1;
    assert_eq!((first.size_pt, first.raise_pt), (Some(10.0), Some(19.0)));
    assert_eq!(first.base_pt, Some(20.0));
    assert!(there[1].1.size_pt < Some(10.0));
    assert_eq!(there[2].1.lang.as_deref(), Some("ja-JP"));
    let markers = &p.source_markup.as_deref().expect("markup").markers;
    let ids = markers.iter().filter_map(|mk| match mk.role {
        MarkerRole::Open { id, .. } => Some(id),
        _ => None,
    });
    let ids: std::collections::HashSet<u32> = ids.collect();
    assert_eq!(ids.len(), 3, "the same word twice is two guides");
}

/// In a link, a list, a table's cell, and a paragraph that ends too early.
#[test]
fn ruby_stands_wherever_text_does() {
    let link = "<p><a href=\"https://example.com/\">see <ruby>AB<rt>x</rt></ruby></a> on</p>";
    let read = pasted(link);
    assert_eq!(said(&read[0]), [("AB", "x".to_string())]);
    assert_eq!(
        (read[0].hyperlinks[0].start, read[0].hyperlinks[0].end),
        (0, 6)
    );
    let read = pasted("<ul><li><ruby>AB<rt>x</rt></ruby></li></ul>");
    assert_eq!(said(&read[0]), [("AB", "x".to_string())]);
    let doc = DocumentTree::from_text("");
    let table = "<table><tr><td><ruby>AB<rt>x</rt></ruby></td></tr></table>";
    let blocks = from_html_blocks_into(table, &mut HtmlTarget::new(&doc));
    let Some(Block::Table(t)) = blocks.first() else {
        panic!("a table");
    };
    let Block::Paragraph(p) = &t.rows[0].cells[0].blocks[0] else {
        panic!("a paragraph");
    };
    assert_eq!(said(p), [("AB", "x".to_string())]);
    /* The word is in another paragraph than its small text: both are text. */
    let read = pasted("<div><ruby>AB<div>CD</div><rt>x</rt></ruby></div>");
    let texts: Vec<_> = read.iter().map(|p| &p.text[..]).collect();
    assert_eq!(texts, ["AB", "CD", "(x)"]);
    assert!(read.iter().all(|p| guides(p).is_empty()));
}

/// What is hidden or stands for something else has no small text either, and
/// what is long is cut.
#[test]
fn hostile_ruby_is_bounded() {
    let long = "x".repeat(50_000);
    let read = pasted(&format!("<p><ruby>A<rt>{long}</rt></ruby></p>"));
    let there = guides(&read[0]);
    assert_eq!(
        there[0].1.text().len(),
        crate::phonetic_guide::MOST_GUIDE_CHARS
    );
    for part in [
        "<ruby>A<rt>x",
        "<ruby>",
        "<rt>",
        "A<rt>x</rt>",
        "<ruby><rtc><rb>",
        "<ruby>A<rt>x</rt></ruby>",
        "<ruby><b>A</b><rt>x</rt>",
    ] {
        let html = format!("<p>{}</p>", part.repeat(20_000));
        let before = std::time::Instant::now();
        let read = pasted(&html);
        assert!(before.elapsed().as_secs() < 20, "{part}");
        for p in &read {
            assert!(p.guided_words().len() <= 20_000);
        }
    }
}

/// A copy of a word takes its small text along; a copy of a part of it is
/// text.
#[test]
fn a_copy_brings_the_guides_of_whole_words() {
    let guide = PhoneticGuide::over("small", 12.0);
    let doc = DocumentTree {
        blocks: [Block::Paragraph(guided("one word two", "word", &guide))]
            .into_iter()
            .collect(),
        ..DocumentTree::from_text("")
    };
    let at = |offset: u32| crate::LogicalPos::new(crate::BlockPath::top(0), offset);
    for (from, to, words) in [
        (0, 12, 1),
        (4, 8, 1),
        (2, 8, 1),
        (4, 7, 0),
        (5, 12, 0),
        (0, 4, 0),
    ] {
        let blocks = doc.slice_blocks(at(from), at(to));
        let Some(Block::Paragraph(p)) = blocks.first() else {
            panic!("a paragraph");
        };
        assert_eq!(p.text, "one word two"[from as usize..to as usize]);
        assert_eq!(p.guided_words().len(), words, "{from}..{to}");
        /* And it stands where it is pasted. */
        let into = DocumentTree::from_text("ab");
        let (after, _) = into.insert_rich_blocks(at(1), &blocks);
        let p = after
            .paragraph_at_path(&crate::BlockPath::top(0))
            .expect("it");
        let said = said(p);
        assert_eq!(said.len(), words, "{from}..{to}");
        assert!(
            said.iter()
                .all(|(word, small)| (*word, &small[..]) == ("word", "small"))
        );
    }
    /* Inside a word that has one there is no room for another. */
    let blocks = doc.slice_blocks(at(4), at(8));
    let (after, _) = doc.insert_rich_blocks(at(6), &blocks);
    let p = after
        .paragraph_at_path(&crate::BlockPath::top(0))
        .expect("it");
    assert_eq!(said(p), [("wowordrd", "small".to_string())]);
    let markers = &p.source_markup.as_deref().expect("markup").markers;
    assert_eq!(markers.len(), 2);
    /* Beside it there is. */
    let (after, _) = doc.insert_rich_blocks(at(8), &blocks);
    let p = after
        .paragraph_at_path(&crate::BlockPath::top(0))
        .expect("it");
    assert_eq!(p.guided_words().len(), 2);
}
