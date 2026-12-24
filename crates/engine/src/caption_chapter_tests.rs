//! Issue #1035 — captions that count in their chapter: "Figure 2-1".

use std::sync::Arc;

use crate::numbering::ListSynthesisKind;
use crate::{
    BlockPath, Caption, CaptionChapter, CaptionLabel, ChapterSeparator, DocumentTree, LogicalPos,
    PageNumFormat, Paragraph, ReferenceContent, ReferenceEnv, StoryRef,
};

fn at(block: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), 0)
}

/// Paragraphs; one that begins with `#` is a Heading 1, with `##` a Heading 2.
fn doc_of(texts: &[&str]) -> DocumentTree {
    let plain = texts.iter().map(|t| t.trim_start_matches('#').to_owned());
    let mut doc = DocumentTree::from_paragraphs(plain);
    for (b, text) in (0..).zip(texts) {
        let level = text.chars().take_while(|c| *c == '#').count();
        if level > 0 {
            doc = doc.set_paragraph_style(at(b), at(b), Some(format!("Heading{level}")));
        }
    }
    doc
}

/// Every paragraph in a heading style numbered: "Chapter 1:", "1.1".
fn numbered(mut doc: DocumentTree) -> DocumentTree {
    for b in 0..doc.blocks.len() as u32 {
        let style = para(&doc, b).style_id.clone().unwrap_or_default();
        if style.starts_with("Heading") {
            let first = (0..b)
                .map(|i| para(&doc, i))
                .find(|p| p.list_item.is_some());
            doc = match first.cloned() {
                None => doc.toggle_list_on_range(at(b), at(b), ListSynthesisKind::Number),
                Some(first) => listed_like(&doc, b, &first),
            };
            if style == "Heading2" {
                doc = doc.change_list_level_on_range(at(b), at(b), 1);
            }
        }
    }
    let numbering = Arc::make_mut(&mut doc.numbering);
    for def in numbering.abstract_nums.values_mut() {
        def.levels[0].lvl_text = "Chapter %1:".into();
        def.levels[1].lvl_text = "%1.%2".into();
        def.levels[1].num_fmt = crate::numbering::NumFmt::Decimal;
    }
    doc.with_list_markers_refreshed()
}

/// Block `b` is in the list `other` is in, or in none.
fn listed_like(doc: &DocumentTree, b: u32, other: &Paragraph) -> DocumentTree {
    doc.with_paragraph(&BlockPath::top(b), |p| {
        p.list_item = other.list_item;
        p.props.list_item = other.props.list_item;
        p.direct_overrides.list_item = other.direct_overrides.list_item;
    })
    .expect("a paragraph")
}

fn para(doc: &DocumentTree, b: u32) -> &Paragraph {
    doc.paragraph_at_path(&BlockPath::top(b)).expect("one")
}

fn texts(doc: &DocumentTree) -> Vec<String> {
    let blocks = 0..doc.blocks.len() as u32;
    blocks.map(|b| para(doc, b).text.clone()).collect()
}

fn caption(level: u8, separator: ChapterSeparator) -> Caption {
    Caption {
        label: "Figure".into(),
        text: String::new(),
        format: PageNumFormat::Decimal,
        above: false,
        without_label: false,
        chapter: Some(CaptionChapter { level, separator }),
    }
}

fn below(doc: &DocumentTree, b: u32, caption: &Caption) -> DocumentTree {
    let made = doc.insert_caption(&BlockPath::top(b), caption, false, None);
    made.expect("a caption").0
}

/// F9.
fn updated(doc: &DocumentTree) -> DocumentTree {
    let doc = doc.renumber_sequences(None).unwrap_or_else(|| doc.clone());
    let env = ReferenceEnv::default();
    let doc = doc.updated_references(&env, None).unwrap_or(doc);
    assert!(doc.renumber_sequences(None).is_none(), "settled");
    assert!(doc.updated_references(&env, None).is_none(), "settled");
    doc
}

fn book() -> DocumentTree {
    numbered(doc_of(&["#One", "a", "#Two", "b", "c"]))
}

#[test]
fn a_caption_counts_in_its_chapter() {
    let hyphen = caption(1, ChapterSeparator::Hyphen);
    let doc = below(&book(), 4, &hyphen);
    assert_eq!(texts(&doc)[5], "Figure 2-1");
    let p = para(&doc, 5);
    let codes: Vec<&str> = p.fields.iter().map(|f| f.instruction.as_str()).collect();
    assert_eq!(codes, ["STYLEREF 1 \\s", "SEQ Figure \\* ARABIC \\s 1"]);
    /* One in front of it in the same chapter, one in the chapter before. */
    let doc = below(&doc, 3, &hyphen);
    let doc = below(&doc, 1, &hyphen);
    assert_eq!(
        texts(&doc),
        [
            "One",
            "a",
            "Figure 1-1",
            "Two",
            "b",
            "Figure 2-1",
            "c",
            "Figure 2-2"
        ]
    );
    assert_eq!(texts(&updated(&doc)), texts(&doc));

    /* The chapters become one: F9 counts through. */
    let one = listed_like(&doc, 3, para(&doc, 1)).set_paragraph_style(at(3), at(3), None);
    let one = texts(&updated(&one.with_list_markers_refreshed()));
    assert_eq!(
        [&one[2], &one[5], &one[7]],
        ["Figure 1-1", "Figure 1-2", "Figure 1-3"]
    );
}

#[test]
fn each_sign_and_each_level() {
    let doc = numbered(doc_of(&["#One", "##Part", "a"]));
    for (separator, sign) in [
        (ChapterSeparator::Hyphen, '-'),
        (ChapterSeparator::Period, '.'),
        (ChapterSeparator::Colon, ':'),
        (ChapterSeparator::EmDash, '—'),
        (ChapterSeparator::EnDash, '–'),
    ] {
        let one = below(&doc, 2, &caption(1, separator));
        assert_eq!(texts(&one)[3], format!("Figure 1{sign}1"));
        let two = below(&doc, 2, &caption(2, separator));
        assert_eq!(texts(&two)[3], format!("Figure 1.1{sign}1"));
    }
}

/// What the dialog says is what the caption gets.
#[test]
fn the_next_number_is_known_before() {
    let hyphen = caption(1, ChapterSeparator::Hyphen);
    let doc = below(&below(&book(), 1, &hyphen), 1, &hyphen);
    /* One, a, 1-1, 1-2, Two, b, c */
    let next = |b: u32, chapter: Option<u8>| {
        let labels = doc.caption_labels(&BlockPath::top(b), chapter);
        let [
            CaptionLabel {
                label,
                above,
                below,
            },
        ] = labels.as_slice()
        else {
            panic!("{labels:?}");
        };
        assert_eq!(label, "Figure");
        (*above, *below)
    };
    assert_eq!(next(3, Some(1)), (2, 3));
    assert_eq!(next(4, Some(1)), (3, 1), "above and below the heading");
    assert_eq!(next(6, Some(1)), (1, 1));
    assert_eq!(next(6, None), (3, 3), "counted through");
    let chapter = |b, above| doc.caption_chapter(&BlockPath::top(b), above, 1);
    assert_eq!(chapter(4, true).as_deref(), Some("1"));
    assert_eq!(chapter(4, false).as_deref(), Some("2"));
    for b in 1..7 {
        for above in [true, false] {
            let caption = Caption {
                above,
                ..hyphen.clone()
            };
            let (made, end) = doc
                .insert_caption(&BlockPath::top(b), &caption, false, None)
                .expect("a caption");
            let (up, down) = next(b, Some(1));
            let number = if above { up } else { down };
            let said = format!("Figure {}-{number}", chapter(b, above).expect("a chapter"));
            let made = made.paragraph_at_path(&end.path).expect("it").text.clone();
            assert_eq!(made, said, "beside {b}, above: {above}");
        }
    }
}

/// A number without a chapter goes on counting past the headings.
#[test]
fn both_kinds_share_one_sequence() {
    let plain = Caption {
        chapter: None,
        ..caption(1, ChapterSeparator::Hyphen)
    };
    let hyphen = caption(1, ChapterSeparator::Hyphen);
    let doc = below(&book(), 1, &hyphen);
    let doc = below(&doc, 1, &hyphen);
    let doc = below(&doc, 5, &plain);
    let doc = below(&doc, 7, &hyphen);
    let all = texts(&doc);
    assert_eq!(
        [&all[2], &all[3], &all[6], &all[8]],
        ["Figure 1-1", "Figure 1-2", "Figure 3", "Figure 2-4"]
    );
}

#[test]
fn without_a_heading_there_is_no_chapter() {
    let hyphen = caption(1, ChapterSeparator::Hyphen);
    let doc = doc_of(&["a", "b"]);
    assert_eq!(doc.caption_chapter(&BlockPath::top(1), false, 1), None);
    let made = doc.insert_caption(&BlockPath::top(1), &hyphen, false, None);
    assert!(made.is_none());
    /* Word's number of a heading that has none. */
    let doc = below(&doc_of(&["#One", "a"]), 1, &hyphen);
    assert_eq!(texts(&doc)[2], "Figure 0-1");
}

/// One F9 is enough: the chapter first, then what repeats the caption.
#[test]
fn a_reference_follows_the_chapter() {
    let doc = below(&book(), 4, &caption(1, ChapterSeparator::Hyphen));
    let env = ReferenceEnv::default();
    let body = StoryRef::body();
    let whole = ReferenceContent::LabelAndNumber;
    let (doc, name) = doc
        .with_reference_mark(&at(5), whole)
        .expect("a mark over the caption");
    let (doc, _) = doc
        .with_reference_field((&body, &at(1)), &name, (whole, true), &env, None)
        .expect("a reference");
    assert_eq!(texts(&doc)[1], "Figure 2-1a");
    /* Another chapter in front. */
    let doc = doc.split_paragraph(at(0)).insert_text(at(0), "Zero");
    let now = texts(&updated(&doc.with_list_markers_refreshed()));
    let caption = now.iter().find(|t| t.starts_with("Figure")).cloned();
    assert_eq!(caption.as_deref(), Some("Figure 3-1a"), "{now:?}");
    assert_eq!(now.last().map(String::as_str), Some("Figure 3-1"));
}
