//! Issue #865 — drop caps on the model: which paragraphs can have one, what
//! making one writes, and that taking it away is the exact way back.

use crate::{
    Alignment, Block, BlockPath, CharAdvanced, DocumentTree, DropCap, DropCapKind, DropCapSettings,
    DropCapSite, DropCapSize, FontFamily, GrabBag, LineHeight, ListItem, LogicalPos, Paragraph,
    SectionProps, SpanStyle, StyleRun, TextDirection, page_decor::drop_cap_from_bag,
};

const SIZE: DropCapSize = DropCapSize {
    height_twips: 828,
    half_points: 107,
    lowered: 8,
};

fn para(text: &str) -> Paragraph {
    Paragraph {
        text: text.to_owned(),
        ..Default::default()
    }
}

fn doc(paragraphs: impl IntoIterator<Item = Paragraph>) -> DocumentTree {
    let mut doc = DocumentTree::from_text("");
    doc.blocks = paragraphs.into_iter().map(Block::Paragraph).collect();
    doc
}

fn site(doc: &DocumentTree, block: u32) -> Option<DropCapSite> {
    doc.drop_cap_site(&BlockPath::top(block))
}

fn dropped(lines: u8) -> DropCapSettings {
    DropCapSettings {
        cap: DropCap {
            kind: DropCapKind::Drop,
            lines,
            h_space_pt: 0.0,
        },
        font: SpanStyle::default(),
    }
}

fn set(doc: &DocumentTree, block: u32, want: Option<&DropCapSettings>) -> Option<DocumentTree> {
    doc.try_set_drop_cap(&site(doc, block).expect("a site"), want, |_, _| SIZE)
}

fn p(doc: &DocumentTree, block: usize) -> &Paragraph {
    doc.blocks[block].as_paragraph().expect("a paragraph")
}

fn texts(doc: &DocumentTree) -> Vec<&str> {
    (0..doc.blocks.len()).map(|i| &*p(doc, i).text).collect()
}

fn bag_of(p: &Paragraph) -> Vec<String> {
    GrabBag::fragments_of(&p.props.grab_bag)
        .iter()
        .map(|f| String::from_utf8(f.clone()).expect("UTF-8"))
        .collect()
}

#[test]
fn the_first_letter_moves_into_a_frame_of_its_own() {
    let mut original = para("Once upon a time.");
    original.props.alignment = Some(Alignment::Justify);
    original.direct_overrides.alignment = Some(Alignment::Justify);
    original.props.indent.first_line_twips = 720;
    original.direct_overrides.indent.first_line_twips = 720;
    original.props.set_space_after(200);
    original.direct_overrides.set_space_after(200);
    let before = doc([original, para("next")]);

    let capped = set(&before, 0, Some(&dropped(3))).expect("a change");
    assert_eq!(texts(&capped), ["O", "nce upon a time.", "next"]);

    let frame = p(&capped, 0);
    assert_eq!(
        bag_of(frame),
        [
            "<w:framePr w:dropCap=\"drop\" w:lines=\"3\" w:wrap=\"around\" \
             w:vAnchor=\"text\" w:hAnchor=\"text\"/>",
            "<w:textAlignment w:val=\"baseline\"/>",
        ]
    );
    for props in [&frame.props, &frame.direct_overrides] {
        assert_eq!(props.keep_next, Some(true));
        assert_eq!(props.line_height, Some(LineHeight::Exact { twips: 828 }));
        assert!(props.spacing_zero.after, "an explicit zero");
        assert_eq!(props.indent.first_line_twips, 0);
        assert_eq!(props.alignment, Some(Alignment::Justify));
    }
    let letter = frame.style_at(0);
    assert_eq!(letter.font_size, Some(53.5));
    assert_eq!(letter.font_size_cs, Some(53.5));
    assert_eq!(letter.advanced.position_half_pt, Some(-8), "lowered");

    assert_eq!(capped.drop_cap_size(&site(&capped, 1).unwrap()), Some(SIZE));
    assert_eq!(before.drop_cap_size(&site(&before, 0).unwrap()), None);

    let text = p(&capped, 1);
    assert_eq!(text.props, p(&before, 0).props, "the text keeps its own");
    assert_eq!(text.style_at(0), SpanStyle::default());
}

#[test]
fn taking_it_away_is_the_exact_way_back() {
    let mut original = para("«Once» upon a time.");
    original.style_id = Some("Body".to_owned());
    original.props.direction = Some(TextDirection::Rtl);
    original.direct_overrides.direction = Some(TextDirection::Rtl);
    original.spans = vec![StyleRun {
        start: 0,
        end: 8,
        style: SpanStyle {
            bold: Some(true),
            font_size: Some(14.0),
            font_size_cs: Some(14.0),
            font_family: FontFamily::from_id("cairo"),
            /* The text's own: it is not the cap's to take away. */
            advanced: CharAdvanced {
                position_half_pt: Some(2),
                spacing_twips: Some(10),
                scale_pct: None,
            },
            ..Default::default()
        },
    }];
    original.section_end = Some(Box::new(SectionProps::default()));
    let before = doc([para("first"), original, para("last")]);
    let was = p(&before, 1).clone();

    let mut want = dropped(2);
    want.cap.h_space_pt = 3.6;
    want.font.font_family = FontFamily::from_id("amiri");
    let capped = set(&before, 1, Some(&want)).expect("a change");
    assert_eq!(texts(&capped), ["first", "«O", "nce» upon a time.", "last"]);
    assert!(p(&capped, 1).section_end.is_none());
    assert!(p(&capped, 2).section_end.is_some(), "the text ends it");
    let letter = p(&capped, 1).style_at(0);
    assert_eq!(letter.bold, Some(true));
    assert_eq!(letter.advanced.spacing_twips, Some(10));
    assert_eq!(letter.advanced.position_half_pt, Some(-8));

    /* The caret in the letter and in the text both mean this drop cap. */
    for block in [1, 2] {
        let site = site(&capped, block).expect("a site");
        assert_eq!((site.block, site.letter), (1, 3));
        assert_eq!(site.current.as_ref(), Some(&want));
        assert!(
            set(&capped, block, Some(&want)).is_none(),
            "nothing to change"
        );
        let back = set(&capped, block, None).expect("a change");
        assert_eq!(texts(&back), texts(&before));
        let now = p(&back, 1);
        assert_eq!(now.spans, was.spans);
        assert_eq!(now.props, was.props);
        assert_eq!(now.direct_overrides, was.direct_overrides);
        assert_eq!(now.style_id, was.style_id);
        assert!(now.section_end.is_some());
    }
}

#[test]
fn a_change_keeps_the_letter_and_its_own_formatting() {
    let capped = set(&doc([para("Once")]), 0, Some(&dropped(3))).unwrap();
    let mut want = dropped(5);
    want.cap.kind = DropCapKind::Margin;
    want.cap.h_space_pt = 7.2;
    let changed = set(&capped, 1, Some(&want)).expect("a change");
    assert_eq!(texts(&changed), ["O", "nce"]);
    assert_eq!(
        bag_of(p(&changed, 0))[0],
        "<w:framePr w:dropCap=\"margin\" w:lines=\"5\" w:hSpace=\"144\" w:wrap=\"around\" \
         w:vAnchor=\"text\" w:hAnchor=\"page\"/>"
    );
    assert_eq!(
        drop_cap_from_bag(&p(&changed, 0).props.grab_bag),
        Some(want.cap)
    );
}

#[test]
fn where_there_can_be_no_drop_cap() {
    let last_letter = para("O");
    let space = para(" Once");
    let mut item = para("Once");
    item.list_item = Some(ListItem { num_id: 1, ilvl: 0 });
    let empty = para("");
    let mut framed = para("Once");
    framed.props.grab_bag = Some(Box::new(GrabBag {
        fragments: vec![b"<w:framePr w:w=\"2000\"/>".to_vec()],
    }));
    let doc = doc([last_letter, space, item, empty, framed, para("\"")]);
    for block in 0..=6 {
        assert_eq!(site(&doc, block), None, "block {block}");
    }
}

#[test]
fn the_letter_is_a_whole_cluster_with_its_opening_mark() {
    for (text, letter) in [
        ("e\u{301}t\u{e9}", "e\u{301}"),
        ("\u{201c}Once\u{201d}", "\u{201c}O"),
        ("(1) one", "(1"),
        ("\u{628}\u{64e}\u{62f}\u{623}", "\u{628}\u{64e}"),
    ] {
        let doc = doc([para(text)]);
        let len = site(&doc, 0).expect(text).letter as usize;
        assert_eq!(&text[..len], letter);
    }
}

/// Issue #857 — the letter is the first one a reader sees. Hidden text in
/// front of it goes with it and comes back with it.
#[test]
fn hidden_text_is_no_letter() {
    let hiding = |text: &str, start, end| {
        let mut p = para(text);
        let vanish = SpanStyle {
            vanish: Some(true),
            ..Default::default()
        };
        p.spans = vec![StyleRun {
            start,
            end,
            style: vanish,
        }];
        p
    };
    let before = doc([
        hiding("[note]Once", 0, 6),
        hiding("O[nce]", 1, 6),
        hiding("Once", 0, 4),
    ]);
    assert_eq!(site(&before, 0).map(|s| s.letter), Some(7));
    assert_eq!(site(&before, 1), None, "nothing a reader sees follows");
    assert_eq!(site(&before, 2), None, "nothing to see");

    let capped = set(&before, 0, Some(&dropped(3))).expect("a change");
    assert_eq!(texts(&capped)[..2], ["[note]O", "nce"]);
    let back = set(&capped, 1, None).expect("a change");
    assert_eq!(texts(&back), texts(&before));
    assert_eq!(p(&back, 0).spans, p(&before, 0).spans);
}

#[test]
fn positions_follow_their_characters() {
    let plain = doc([para("a"), para("Once"), para("b")]);
    let capped = set(&plain, 1, Some(&dropped(3))).unwrap();
    let pos = |block, at| LogicalPos::new(BlockPath::top(block), at);

    let site_of_plain = site(&plain, 1).unwrap();
    for (from, to) in [
        (pos(0, 1), pos(0, 1)),
        (pos(1, 0), pos(2, 0)),
        (pos(1, 3), pos(2, 2)),
        (pos(2, 1), pos(3, 1)),
    ] {
        assert_eq!(site_of_plain.moved(&from, true), to, "{from:?}");
    }
    let site_of_capped = site(&capped, 1).unwrap();
    for (from, to) in [
        (pos(0, 1), pos(0, 1)),
        (pos(1, 1), pos(1, 1)),
        (pos(2, 2), pos(1, 3)),
        (pos(3, 1), pos(2, 1)),
    ] {
        assert_eq!(site_of_capped.moved(&from, false), to, "{from:?}");
    }
}

/// Issue #1268 — what is selected of the first word is dropped together: the
/// letters of an Arabic word are joined.
#[test]
fn the_selected_letters_of_the_first_word_go_together() {
    let taken = |text: &str, selected: std::ops::Range<usize>| -> String {
        let doc = doc([para(text), para("next")]);
        let selected = selected.start as u32..selected.end as u32;
        let site = doc
            .drop_cap_site_of(&BlockPath::top(0), Some(selected))
            .expect("a site");
        let capped = doc
            .try_set_drop_cap(&site, Some(&dropped(3)), |_, _| SIZE)
            .expect("a change");
        let back = set(&capped, 0, None).expect("the way back");
        assert_eq!(texts(&back), texts(&doc), "and back");
        let [cap, rest, _] = texts(&capped)[..] else {
            panic!("a frame of its own");
        };
        assert_eq!(format!("{cap}{rest}"), text);
        cap.to_owned()
    };
    let text = "هذه فقرة طويلة";
    let word = "هذه".len();
    assert_eq!(taken(text, 0..word), "هذه");
    assert_eq!(taken(text, 0..word + 1), "هذه", "not the space behind it");
    assert_eq!(taken(text, 0..4), "هذ", "a part of it");
    assert_eq!(taken(text, 0..word + 5), "هذه", "no second word");
    assert_eq!(taken("«هذه» فقرة", 0.."«هذه»".len()), "«هذه»");
    assert_eq!(taken("كَتَبَ درسا", 0..2), "كَ", "a letter with its haraka");
    /* The whole paragraph, or a place in it that is not its start: as without
    a selection. */
    for all in [0..text.len(), 0..0, 2..word, word..text.len()] {
        assert_eq!(taken(text, all.clone()), "ه", "{all:?}");
    }
    assert_eq!(taken("هذه ", 0..word), "ه", "a paragraph of one word");
    /* Wider than any column in that size. */
    let long = format!("{} و", "ab".repeat(40));
    assert_eq!(taken(&long, 0..80), "a");
}
