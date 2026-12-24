//! Issue #866 — a table of figures: `TOC \h \z \c "Figure"`.

use super::*;
use crate::{Caption, PageNumFormat, TocCaptions, for_each_paragraph_nested};

fn caption(label: &str, text: &str) -> Caption {
    Caption {
        label: label.into(),
        text: text.into(),
        format: PageNumFormat::Decimal,
        above: false,
        without_label: false,
        chapter: None,
    }
}

fn figures(label: &str) -> TocSwitches {
    TocSwitches::figures(TocCaptions {
        label: label.into(),
        with_number: true,
    })
}

fn texts(doc: &DocumentTree) -> Vec<&str> {
    let mut out = Vec::new();
    for_each_paragraph_nested(doc.blocks.iter(), &mut |_, p| out.push(p.text.as_str()));
    out
}

/// `intro`, a figure, a table whose cell is captioned, and an Arabic one.
fn document() -> DocumentTree {
    let doc = DocumentTree::from_paragraphs(["intro", "", "a", "b"].map(String::from))
        .insert_table(BlockPath::top(3), 1, 1);
    let cell = BlockPath {
        steps: vec![
            PathStep::Block(3),
            PathStep::Cell { row: 0, col: 0 },
            PathStep::Block(0),
        ],
    };
    let mut doc = doc;
    for (beside, c, rtl) in [
        (BlockPath::top(4), caption("شكل", "خريطة"), true),
        (cell, caption("Figure", "In a cell"), false),
        (BlockPath::top(2), caption("Figure", "A chart"), false),
    ] {
        doc = doc.insert_caption(&beside, &c, rtl, None).expect("one").0;
    }
    assert_eq!(
        texts(&doc),
        [
            "intro",
            "",
            "a",
            "Figure 1 A chart",
            "Figure 2 In a cell",
            "b",
            "شكل 1 خريطة"
        ]
    );
    doc
}

fn inserted(doc: &DocumentTree, sw: &TocSwitches) -> DocumentTree {
    let at = LogicalPos::new(BlockPath::top(1), 0);
    let (doc, first) = doc.insert_toc_at(&at, sw).expect("a place for it");
    assert_eq!(first, BlockPath::top(2));
    let pages = |at: TocPlace| Some((at.paragraph + 1).to_string());
    let (doc, changed) = doc.regenerate_tocs(&pages);
    assert!(changed);
    assert!(!doc.regenerate_tocs(&pages).1, "nothing left to update");
    doc
}

#[test]
fn the_switches_are_words() {
    assert_eq!(
        figures("Figure").to_instruction(),
        r#"TOC \h \z \c "Figure""#
    );
    assert_eq!(
        figures("My Map").to_instruction(),
        r#"TOC \h \z \c "My_Map""#
    );
    for code in [
        r#"TOC \h \z \c "Figure""#,
        r#"TOC \h \z \a "Figure""#,
        r#"TOC \o "1-3" \h \z \u"#,
    ] {
        let read = TocSwitches::from_instruction(&crate::FieldInstruction::parse(code));
        assert_eq!(read.to_instruction(), code);
        assert_eq!(read.captions.is_some(), !code.contains(r"\o"), "{code}");
    }
}

#[test]
fn it_lists_the_captions_of_its_label_with_their_pages() {
    let doc = inserted(&document(), &figures("figure"));
    assert_eq!(
        texts(&doc)[..4],
        [
            "intro",
            "",
            "Figure 1 A chart\t4",
            "Figure 2 In a cell\t5" /* the first caption in a table */
        ]
    );
    for b in [2, 3] {
        let p = doc.paragraph_at_path(&BlockPath::top(b)).expect("an entry");
        assert_eq!(p.style_id.as_deref(), Some("TableofFigures"));
        assert_eq!(p.props.spacing.after_twips, 0);
        let tab = p.props.tab_stops[0];
        assert_eq!((tab.kind, tab.leader), (TabKind::Right, TabLeader::Dot));
        assert!(p.hyperlinks[0].target.starts_with("#_Toc"));
        let name = &p.hyperlinks[0].target[1..];
        let (_, marked) = doc.bookmark(name).expect("the caption is marked");
        let caption = doc.paragraph_at_path(&marked.start.path).expect("there");
        assert!(p.text.starts_with(&caption.text), "{} -> {}", p.text, name);
    }
    assert!(doc.styles.contains_key("TableofFigures"));
}

#[test]
fn an_arabic_one_reads_right_to_left_and_one_without_numbers_lists_the_text() {
    let doc = inserted(&document(), &figures("شكل"));
    let p = doc.paragraph_at_path(&BlockPath::top(2)).expect("an entry");
    assert_eq!(p.text, "شكل 1 خريطة\t7");
    assert_eq!(p.direct_overrides.direction, Some(TextDirection::Rtl));

    let bare = TocSwitches::figures(TocCaptions {
        label: "Figure".into(),
        with_number: false,
    });
    let doc = inserted(&document(), &bare);
    assert_eq!(texts(&doc)[2..4], ["A chart\t4", "In a cell\t5"]);

    let none = inserted(&document(), &figures("Table"));
    assert_eq!(texts(&none)[2], "No table of figures entries found.");
}

/// A contents table lists headings, a table of figures captions: neither
/// the other's.
#[test]
fn it_lists_no_headings_and_a_contents_table_no_captions() {
    let mut doc = document();
    doc.blocks.push_front(Block::Paragraph(Paragraph {
        text: "Chapter".into(),
        style_id: Some("Heading1".into()),
        ..Default::default()
    }));
    let of = |sw: &TocSwitches| -> Vec<String> {
        doc.toc_headings(sw).into_iter().map(|h| h.text).collect()
    };
    assert_eq!(of(&TocSwitches::default()), ["Chapter"]);
    assert_eq!(
        of(&figures("Figure")),
        ["Figure 1 A chart", "Figure 2 In a cell"]
    );
}

#[test]
fn recorded_it_can_be_rejected_wherever_it_was_put() {
    let review = ReviewStamp {
        author: "R",
        date: "2026-12-24T04:00:00Z",
    };
    let doc = document();
    let last = doc.blocks.len() as u32 - 1;
    for (block, offset) in [
        (0, 0),
        (0, 3),
        (0, 5),
        (1, 0),
        (2, 1),
        (last, 0),
        (last, 21),
    ] {
        let at = LogicalPos::new(BlockPath::top(block), offset);
        let len = doc.paragraph_at_path(&at.path).expect("text").text.len() as u32;
        let (stub, first) = doc.insert_toc_at(&at, &figures("Figure")).expect("a place");
        let page = |_: TocPlace| Some("1".to_string());
        let (plain, _) = stub.regenerate_tocs(&page);
        let split = 0 < offset && offset < len;
        let recorded = plain.toc_recorded(&first, split, review);
        assert!(recorded.has_revisions());

        /* Updated, it is still recorded. */
        let (again, changed) = recorded.regenerate_tocs(&|_| Some("2".to_string()));
        assert!(changed);
        for d in [&recorded, &again] {
            let back = d.resolve_all_revisions(false);
            assert_eq!(texts(&back), texts(&doc), "rejected at {block}:{offset}");
            assert!(!back.has_toc(), "no field is left at {block}:{offset}");
        }
        let kept = recorded.resolve_all_revisions(true);
        assert_eq!(texts(&kept), texts(&plain), "accepted at {block}:{offset}");
        assert!(kept.has_toc());
    }
}
