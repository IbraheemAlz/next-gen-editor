//! Issue #1271 — the five ways to fill a line from margin to margin: `both`,
//! `distribute` and the three that draw Arabic letters out.

use super::*;
use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};

/// Each way, what Word's HTML says of it, and what a card of the review pane.
const WAYS: [(Alignment, &str, &str); 5] = [
    (Alignment::Justify, "text-align:justify", "justified"),
    (
        Alignment::Distribute,
        "text-align:justify;text-justify:distribute-all-lines",
        "distributed",
    ),
    (
        Alignment::LowKashida,
        "text-align:justify;text-justify:kashida;text-kashida:0%",
        "justified-low",
    ),
    (
        Alignment::MediumKashida,
        "text-align:justify;text-justify:kashida;text-kashida:10%",
        "justified-medium",
    ),
    (
        Alignment::HighKashida,
        "text-align:justify;text-justify:kashida;text-kashida:20%",
        "justified-high",
    ),
];

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn aligned(a: Alignment) -> DocumentTree {
    DocumentTree::from_text("نص النظام").set_alignment(pos(0, 0), pos(0, 0), a)
}

/// What `html` pasted into a new document is aligned to.
fn pasted(html: &str) -> Option<Alignment> {
    let doc = DocumentTree::new_document();
    let blocks = from_html_blocks_into(html, &mut HtmlTarget::new(&doc));
    let p = blocks.iter().find_map(Block::as_paragraph);
    p.expect("a paragraph").direct_overrides.alignment
}

fn copied(doc: &DocumentTree) -> String {
    let blocks: Vec<Block> = doc.blocks.iter().cloned().collect();
    to_clipboard_html(&blocks, doc).html
}

#[test]
fn a_copy_keeps_the_way() {
    for (way, css, _) in WAYS {
        let html = copied(&aligned(way));
        assert!(html.contains(css), "{way:?}: {html}");
        assert_eq!(pasted(&html), Some(way), "{html}");
    }
    /* A browser fills the last line only when it is told to. */
    let html = copied(&aligned(Alignment::Distribute));
    assert!(html.contains("text-align-last:justify"), "{html}");
}

/// In Word's own words, without ours beside them; other ways to space
/// letters and ideographs are plain justified text here.
#[test]
fn words_own_html_says_the_way() {
    let read = |css: &str| pasted(&format!("<p style='{css}'>نص</p>"));
    for (way, css, _) in WAYS {
        assert_eq!(read(css), Some(way), "{css}");
        assert_eq!(read(&css.to_uppercase()), Some(way), "{css}, shouted");
    }
    for (css, way) in [
        (
            "text-align:justify;text-align-last:justify",
            Alignment::Distribute,
        ),
        (
            "text-align:justify;text-justify:kashida",
            Alignment::LowKashida,
        ),
        (
            "text-align:justify;text-justify:kashida;text-kashida:5%",
            Alignment::MediumKashida,
        ),
        (
            "text-align:justify;text-justify:kashida;text-kashida:much",
            Alignment::LowKashida,
        ),
        (
            "text-align:justify;text-justify:inter-ideograph",
            Alignment::Justify,
        ),
        ("text-align:center;text-justify:kashida", Alignment::Center),
    ] {
        assert_eq!(read(css), Some(way), "{css}");
    }
    assert_eq!(
        pasted("<p align=justify style='text-justify:kashida;text-kashida:20%'>نص</p>"),
        Some(Alignment::HighKashida)
    );
}

#[test]
fn a_card_of_the_review_pane_says_the_way() {
    let review = Some(ReviewStamp {
        author: "Reviewer",
        date: "2026-12-25T00:00:00Z",
    });
    for (way, _, word) in WAYS {
        let doc = DocumentTree::from_text("text");
        let changed = doc
            .paragraph_command(pos(0, 0), pos(0, 0), review, |d, a, b| {
                d.try_set_alignment(a, b, way)
            })
            .expect("changed");
        let words = changed.change_words(&changed.revision_entries(), &|| changed.note_markers());
        assert_eq!(words.len(), 1);
        assert_eq!(words[0].look, [word]);
        assert!(LOOKS.contains(&word));
    }
}

/// The Justify key means `both`: it changes a paragraph that is filled in
/// another way, and only its own alignment it takes back.
#[test]
fn the_justify_key_makes_it_both() {
    for (way, ..) in WAYS {
        let doc = aligned(way);
        let targets = doc.range_targets(&pos(0, 0), &pos(0, 0));
        let back = doc.align_key_back(&targets, AlignTo::Justify);
        let own = way == Alignment::Justify;
        assert_eq!(back, own.then_some(Alignment::Start), "{way:?}");
        let made = doc.try_align_to(pos(0, 0), pos(0, 0), AlignTo::Justify);
        assert_eq!(made.is_none(), own, "{way:?}");
        assert_eq!(AlignTo::of(way, true), AlignTo::logical(way));
    }
}
