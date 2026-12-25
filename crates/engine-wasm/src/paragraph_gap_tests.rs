//! Issues #826 / #816 — the gap between two paragraphs, in every flow of a
//! document: the body, a table cell, a footnote, a text box, a header and a
//! footer. Word (measured in Word for the web) leaves the LARGER of the
//! space after the first and the space before the second; we added them, and
//! the header / footer bands stacked their paragraphs edge to edge.

use super::*;

/// `text` with `before` / `after` pt of spacing.
fn spaced(text: &str, before: i32, after: i32) -> engine::Paragraph {
    let mut p = engine::Paragraph {
        text: text.to_string(),
        ..Default::default()
    };
    p.props.set_space_before(before * 20);
    p.props.set_space_after(after * 20);
    p.direct_overrides.spacing = p.props.spacing;
    p.direct_overrides.spacing_zero = p.props.spacing_zero;
    p
}

fn blocks(ps: Vec<engine::Paragraph>) -> Vec<engine::Block> {
    ps.into_iter().map(engine::Block::Paragraph).collect()
}

/// A paragraph `head<object>`.
fn with_object(head: &str, kind: engine::InlineKind) -> engine::Paragraph {
    let mut p = spaced(&format!("{head}\u{FFFC}"), 0, 0);
    p.inline_objects = vec![engine::InlineObject {
        at: head.len() as u32,
        kind,
        source_xml: None,
        drawing: None,
        look: None,
        anchor: None,
    }];
    p
}

/// `pair` in every flow at once: the body's first two blocks, then a
/// one-cell table, a footnote, a text box, the default header and footer.
fn everywhere(pair: &dyn Fn() -> Vec<engine::Paragraph>) -> DocumentTree {
    let mut d = DocumentTree::new();
    let mut body = blocks(pair());
    body.push(engine::Block::Table(engine::Table {
        rows: vec![engine::TableRow {
            cells: vec![engine::TableCell {
                blocks: blocks(pair()),
                ..Default::default()
            }],
            ..Default::default()
        }]
        .into(),
        dirty: true,
        ..Default::default()
    }));
    body.push(engine::Block::Paragraph(with_object(
        "note",
        engine::InlineKind::FootnoteRef {
            id: 1,
            custom_mark_follows: false,
        },
    )));
    body.push(engine::Block::Paragraph(with_object(
        "box",
        engine::InlineKind::TextBox {
            width_emu: 3 * 914_400,
            height_emu: 2 * 914_400,
            story: Box::new(engine::TextBoxStory {
                body: blocks(pair()),
                ..Default::default()
            }),
        },
    )));
    d.blocks = body.into();
    d.footnote_stories.insert(
        1,
        engine::NoteStory {
            id: 1,
            kind: engine::NoteKind::Footnote,
            note_type: engine::NoteType::Normal,
            body: blocks(pair()),
            source_xml: None,
            dirty: false,
        },
    );
    d.headers.insert("rIdH".into(), blocks(pair()));
    d.footers.insert("rIdF".into(), blocks(pair()));
    d.body_section.header_refs.default = Some("rIdH".into());
    d.body_section.footer_refs.default = Some("rIdF".into());
    d
}

fn pages(doc: DocumentTree) -> Vec<PageBox> {
    let e = tests::test_engine_with_doc(doc);
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

/// Every flow of [`everywhere`]'s page, by name.
fn flows(page: &PageBox) -> Vec<(&'static str, Vec<LayoutBlock>)> {
    let table = page.blocks.iter().find_map(LayoutBlock::as_table);
    let text_box = page
        .floats
        .iter()
        .find_map(|f| f.text_box.as_deref())
        .expect("a text box");
    vec![
        ("body", page.blocks[..2].to_vec()),
        (
            "cell",
            table.expect("a table").rows[0].cells[0].content.clone(),
        ),
        ("footnote", page.footnotes.entries[0].blocks.clone()),
        ("text box", text_box.blocks.clone()),
        (
            "header",
            page.header.as_ref().expect("header").blocks.to_vec(),
        ),
        (
            "footer",
            page.footer.as_ref().expect("footer").blocks.to_vec(),
        ),
    ]
}

/// The gap between the first two blocks of a flow.
fn gap(blocks: &[LayoutBlock]) -> f32 {
    blocks[1].origin().y - (blocks[0].origin().y + blocks[0].size().height)
}

/// The pairs measured in Word for the web (after / before, in pt).
const MEASURED: [(i32, i32, f32); 5] = [
    (8, 0, 8.0),
    (8, 48, 48.0),
    (48, 48, 48.0),
    (72, 48, 72.0),
    (0, 0, 0.0),
];

#[test]
fn every_flow_takes_the_larger_of_after_and_before() {
    for (after, before, want) in MEASURED {
        let pages = pages(everywhere(&|| {
            vec![spaced("one", 0, after), spaced("two", before, 0)]
        }));
        for (name, blocks) in flows(&pages[0]) {
            let got = gap(&blocks);
            assert!(
                (got - want).abs() < 0.01,
                "{name}: {after} after + {before} before leave {got}, not {want}"
            );
        }
    }
}

/// Word's "Don't use HTML paragraph auto spacing"
/// (`<w:doNotUseHTMLParagraphAutoSpacing/>`): the two add up, everywhere.
#[test]
fn the_compatibility_setting_adds_them_in_every_flow() {
    let mut doc = everywhere(&|| vec![spaced("one", 0, 8), spaced("two", 12, 0)]);
    doc.settings.no_html_auto_spacing = true;
    for (name, blocks) in flows(&pages(doc)[0]) {
        assert!((gap(&blocks) - 20.0).abs() < 0.01, "{name}");
    }
}

/// `p` in a box of `sz`/8 pt lines, 4 pt from the text.
fn boxed(mut p: engine::Paragraph, sz: u16) -> engine::Paragraph {
    let edge = Some(engine::BorderStroke {
        style: engine::BorderStyle::Single,
        size_eighth_pt: sz,
        space_pt: Some(4),
        ..Default::default()
    });
    p.props.borders = Some(engine::CellBorders {
        top: edge.clone(),
        left: edge.clone(),
        bottom: edge.clone(),
        right: edge,
        ..Default::default()
    });
    p
}

/// Issue #648 meets #826: two paragraphs with the same borders are one box
/// with the rule's gap inside it, two with different ones stand that gap
/// apart — in every flow, and added up under the compatibility setting.
#[test]
fn a_border_box_holds_the_same_gap_in_every_flow() {
    for (same_borders, adds, want) in [
        (true, false, 12.0),
        (true, true, 20.0),
        (false, false, 12.0),
        (false, true, 20.0),
    ] {
        let mut doc = everywhere(&|| {
            vec![
                boxed(spaced("one", 0, 8), 8),
                boxed(spaced("two", 12, 0), if same_borders { 8 } else { 16 }),
            ]
        });
        doc.settings.no_html_auto_spacing = adds;
        for (name, blocks) in flows(&pages(doc)[0]) {
            let what = format!("{name}, same {same_borders}, adds {adds}");
            assert!((gap(&blocks) - want).abs() < 0.01, "{what}");
            let room = |i: usize| {
                let p = blocks[i].as_paragraph().expect("a paragraph");
                let above = p.text_top();
                (above, p.size.height - above - p.text_height())
            };
            let (first, second) = (room(0), room(1));
            let between = if same_borders { (0.0, 0.0) } else { (5.0, 6.0) };
            assert_eq!((first.0, second.0), (5.0, between.1), "{what}");
            assert!((first.1 - between.0).abs() < 0.01, "{what}: {first:?}");
            assert!(second.1 > 4.9, "{what}: closed below, {second:?}");
        }
    }
}

/// The setting is a table-cache input: the cache outlives a document, so
/// the same table under the other rule must not be served from it.
#[test]
fn the_table_cache_sees_the_gap_rule() {
    let _strict = StrictLayoutNotes::on();
    let doc = everywhere(&|| vec![spaced("one", 0, 8), spaced("two", 12, 0)]);
    let mut e = tests::test_engine_with_doc(doc.clone());
    let cell_gap = |e: &Engine| {
        let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
        gap(&flows(&pages[0])[1].1)
    };
    assert!((cell_gap(&e) - 12.0).abs() < 0.01);
    let mut sum = doc;
    sum.settings.no_html_auto_spacing = true;
    e.undo.push(sum);
    assert!((cell_gap(&e) - 20.0).abs() < 0.01);
}

/// Issue #816 — a header's outer spacing: the first paragraph's
/// space-before under the header offset, the last one's space-after in the
/// band's height — so a band that no longer fits its margin pushes the body
/// down by it, and a footer's text ends that much above its offset.
#[test]
fn a_band_counts_its_outer_spacing() {
    let doc = |before, after| {
        let mut d = DocumentTree::from_text("body");
        let story = || blocks(vec![spaced("one", before, 0), spaced("two", 0, after)]);
        d.headers.insert("rIdH".into(), story());
        d.footers.insert("rIdF".into(), story());
        d.body_section.header_refs.default = Some("rIdH".into());
        d.body_section.footer_refs.default = Some("rIdF".into());
        d
    };
    let flat = &pages(doc(0, 0))[0];
    let tall = &pages(doc(30, 50))[0];
    let height = |p: &PageBox| p.header.as_ref().expect("header").content_height();
    assert!((height(tall) - height(flat) - 80.0).abs() < 0.01);
    assert!((flat.footer_band_top() - tall.footer_band_top() - 80.0).abs() < 0.01);
    let (first, _) = (&tall.header.as_ref().expect("header").blocks[0], ());
    assert!((first.origin().y - 30.0).abs() < 0.01);
    /* The header starts 35.4 pt down the page and the margin is 72 pt: the
    band's overrun is the body's shift. */
    let overrun = (tall.header_offset + height(tall) - tall.margins.top).max(0.0);
    assert!(overrun > 0.0, "the spaced band spills past the margin");
    let shift = tall.blocks[0].origin().y - flat.blocks[0].origin().y;
    let flat_overrun = (flat.header_offset + height(flat) - flat.margins.top).max(0.0);
    assert!((shift - (overrun - flat_overrun)).abs() < 0.01, "{shift}");
}

/* ------------------------------------------------------------------ */
/* Issue #818 — contextual and automatic spacing. */

/// The gap of `pair` in every flow, with `settings` applied to the
/// document.
fn gaps_of(styles: &[&str], pair: &dyn Fn() -> Vec<engine::Paragraph>) -> Vec<(&'static str, f32)> {
    let mut doc = everywhere(pair);
    for id in styles {
        doc.styles.insert(
            id.to_string(),
            engine::ParagraphStyle {
                id: id.to_string(),
                name: id.to_string(),
                is_default: *id == "Normal",
                ..Default::default()
            },
        );
    }
    flows(&pages(doc)[0])
        .iter()
        .map(|(name, blocks)| (*name, gap(blocks)))
        .collect()
}

fn assert_gaps(got: Vec<(&'static str, f32)>, want: f32, what: &str) {
    for (name, g) in got {
        assert!((g - want).abs() < 0.01, "{what}, {name}: {g}, not {want}");
    }
}

fn contextual(mut p: engine::Paragraph, style: Option<&str>) -> engine::Paragraph {
    p.props.contextual_spacing = Some(true);
    p.style_id = style.map(str::to_string);
    p
}

/// "List Paragraph" items (8 pt after, contextual) sit together; the same
/// paragraphs of two styles keep the gap; each side drops only its OWN.
#[test]
fn contextual_spacing_drops_the_gap_between_paragraphs_of_one_style() {
    const STYLES: &[&str] = &["Normal", "ListParagraph"];
    let item = |t, before, after, style| contextual(spaced(t, before, after), style);
    let list = Some("ListParagraph");
    assert_gaps(
        gaps_of(STYLES, &|| {
            vec![item("one", 6, 8, list), item("two", 6, 8, list)]
        }),
        0.0,
        "one style",
    );
    assert_gaps(
        gaps_of(STYLES, &|| {
            vec![item("one", 6, 8, list), item("two", 6, 8, Some("Normal"))]
        }),
        8.0,
        "two styles",
    );
    /* No style, a style the document does not define and the default style
    are one style. */
    for unnamed in [None, Some("Missing")] {
        assert_gaps(
            gaps_of(STYLES, &|| {
                vec![
                    item("one", 6, 8, unnamed),
                    item("two", 6, 8, Some("Normal")),
                ]
            }),
            0.0,
            "the default style",
        );
    }
    /* Only the first one asks: the second's space-before stays. */
    assert_gaps(
        gaps_of(STYLES, &|| {
            let mut two = spaced("two", 6, 8);
            two.style_id = Some("ListParagraph".into());
            vec![item("one", 0, 24, list), two]
        }),
        6.0,
        "one-sided",
    );
}

/// The gap towards what is NOT a paragraph of the same style stays: a
/// table, a cell's edge, the container's end.
#[test]
fn contextual_spacing_keeps_the_outer_gaps() {
    let mut doc = everywhere(&|| {
        vec![
            contextual(spaced("one", 10, 8), None),
            contextual(spaced("two", 6, 12), None),
        ]
    });
    doc.styles.insert(
        "Normal".into(),
        engine::ParagraphStyle {
            id: "Normal".into(),
            is_default: true,
            ..Default::default()
        },
    );
    let page = &pages(doc)[0];
    let cell = &page
        .blocks
        .iter()
        .find_map(LayoutBlock::as_table)
        .expect("table")
        .rows[0];
    let content = &cell.cells[0].content;
    assert_eq!(content[0].flow_spacing(), (10.0, 0.0));
    assert_eq!(content[1].flow_spacing(), (0.0, 12.0));
    let two = &page.blocks[1];
    let table_top = page.blocks[2].origin().y;
    assert!((table_top - (two.origin().y + two.size().height) - 12.0).abs() < 0.01);
}

fn automatic(text: &str) -> engine::Paragraph {
    let mut p = spaced(text, 5, 5);
    p.props.auto_spacing = engine::AutoSpacing {
        before: Some(true),
        after: Some(true),
    };
    p
}

/// `w:beforeAutospacing` / `w:afterAutospacing`: 14 pt, one gap between two
/// neighbours, nothing on top of any flow, and under its last paragraph the
/// 14 pt count but for a cell's (issues #842 / #879: Word's own page).
#[test]
fn automatic_spacing_is_fourteen_points_and_none_on_top_of_a_flow() {
    let pair = || vec![automatic("one"), automatic("two")];
    assert_gaps(gaps_of(&[], &pair), 14.0, "automatic");
    let page = &pages(everywhere(&pair))[0];
    for (name, blocks) in flows(page) {
        assert_eq!(blocks[0].flow_spacing(), (0.0, 14.0), "{name}: the first");
        let below = if name == "cell" { 0.0 } else { 14.0 };
        assert_eq!(blocks[1].flow_spacing(), (14.0, below), "{name}: the last");
    }
    assert_eq!(page.blocks[1].flow_spacing(), (14.0, 14.0), "over a table");
}

/// `<w:doNotUseHTMLParagraphAutoSpacing/>` switches them off: the numbers
/// written beside the switches count, add up, and stand at an edge and
/// between list items like any other.
#[test]
fn under_the_setting_an_automatic_gap_is_the_number_beside_it() {
    let mut doc = everywhere(&|| vec![item("one", 7, 0), item("two", 7, 0)]);
    doc.settings.no_html_auto_spacing = true;
    for (name, blocks) in flows(&pages(doc)[0]) {
        assert!((gap(&blocks) - 10.0).abs() < 0.01, "{name}");
        for b in &blocks {
            assert_eq!(b.flow_spacing(), (5.0, 5.0), "{name}");
        }
    }
    let mut doc = DocumentTree::new();
    doc.settings.no_html_auto_spacing = true;
    doc.blocks = blocks(vec![automatic("one")]).into();
    let top = pages(doc)[0].blocks[0].origin().y;
    assert_eq!(top, 5.0, "the top of a page");
}

/// An automatic item of list `num_id`.
fn item(text: &str, num_id: u32, ilvl: u8) -> engine::Paragraph {
    let mut p = automatic(text);
    p.list_item = Some(engine::ListItem { num_id, ilvl });
    p
}

/// Issue #842 — Word's own page: automatic gaps vanish between two items of
/// ONE list (an HTML `<li>` has no margin), whatever their levels, and stand
/// above the first and below the last. Two lists keep one between them, and a
/// neighbour's own plain gap is not touched.
#[test]
fn automatic_spacing_vanishes_between_items_of_one_list() {
    for (pair, want, what) in [
        (vec![item("a", 7, 0), item("b", 7, 0)], 0.0, "one list"),
        (
            vec![item("a", 7, 0), item("b", 7, 1)],
            0.0,
            "a nested level",
        ),
        (vec![item("a", 7, 0), item("b", 8, 0)], 14.0, "two lists"),
        (
            vec![automatic("a"), item("b", 7, 0)],
            14.0,
            "above the list",
        ),
        (
            vec![item("a", 7, 0), automatic("b")],
            14.0,
            "below the list",
        ),
        (
            vec![item("a", 7, 0), {
                let mut b = spaced("b", 6, 0);
                b.list_item = item("b", 7, 0).list_item;
                b
            }],
            6.0,
            "the next item asks for 6 pt itself",
        ),
    ] {
        let (first, second) = (pair[0].clone(), pair[1].clone());
        assert_gaps(
            gaps_of(&[], &move || vec![first.clone(), second.clone()]),
            want,
            what,
        );
    }
}

/// The table cache: a neighbour that leaves the list moves the gap without
/// touching the paragraph itself.
#[test]
fn a_neighbour_leaving_the_list_relays_the_cached_table() {
    let _strict = StrictLayoutNotes::on();
    let doc =
        |second: engine::Paragraph| everywhere(&move || vec![item("one", 7, 0), second.clone()]);
    let mut e = tests::test_engine_with_doc(doc(item("two", 7, 0)));
    let cell_gap = |e: &Engine| {
        let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
        gap(&flows(&pages[0])[1].1)
    };
    assert!(cell_gap(&e).abs() < 0.01);
    e.undo.push(doc(automatic("two")));
    assert!((cell_gap(&e) - 14.0).abs() < 0.01);
    assert!((cell_gap(&e) - 14.0).abs() < 0.01, "warm");
}

/// Issue #842 — nothing stands above the first paragraph of a page, so an
/// automatic gap is none there however the page was opened; a plain
/// space-before stays.
#[test]
fn an_automatic_gap_never_opens_a_page() {
    let opened = |first: engine::Paragraph, second: engine::Paragraph| {
        let mut d = DocumentTree::new();
        d.blocks = blocks(vec![first, second]).into();
        let pages = pages(d);
        assert_eq!(pages.len(), 2);
        pages[1].blocks.last().expect("a block").origin().y
    };
    let plain = || spaced("next", 9, 0);
    /* The style's own "page break before". */
    let fresh = |mut p: engine::Paragraph| {
        p.props.page_break_before = Some(true);
        p
    };
    assert_eq!(opened(automatic("one"), fresh(automatic("next"))), 0.0);
    assert_eq!(opened(automatic("one"), fresh(plain())), 9.0);
    /* A section that starts on the next page. */
    let ends_section = || {
        let mut p = automatic("one");
        p.section_end = Some(Box::new(engine::SectionProps::default()));
        p
    };
    assert_eq!(opened(ends_section(), automatic("next")), 0.0);
    assert_eq!(opened(ends_section(), plain()), 9.0);
}

/// Issue #1001 - a document made here is one of Word 2013 and later, as a new
/// one in Word is: it lays out by that version's rules, says so in the file it
/// is saved to, and lays out the same when that file is opened. The saved file
/// used to name no version, which makes it a Word 2007 document in Word.
#[test]
fn a_new_document_is_one_of_word_2013() {
    let mut e = tests::test_engine_with_doc(DocumentTree::new());
    e.do_close_document(None);
    let new = e.undo.current().clone();
    e.open_synthesized_document(DocumentTree::from_text("text"), None, Vec::new());
    let text_file = e.undo.current().clone();
    for (what, mut doc) in [
        ("the start page", seeded_document("")),
        ("File > New", new),
        ("a .txt or .html file", text_file),
    ] {
        assert_eq!(doc.settings.compatibility_mode, Some(15), "{what}");
        let mut fresh = spaced("two", 30, 0);
        fresh.props.page_break_before = Some(true);
        doc.blocks = blocks(vec![spaced("one", 0, 0), fresh]).into();
        let bytes = format_docx::build_minimal_docx(&doc).expect("saved");
        let again = format_docx::read_docx(&bytes).expect("read").document;
        assert_eq!(again.settings.compatibility_mode, Some(15), "{what}");
        for doc in [doc, again] {
            assert_eq!(pages(doc)[1].blocks[0].origin().y, 0.0, "{what}");
        }
    }
}

/// Issue #879 (Word's page, compatibility modes 15, 14 and 12): the 30 pt
/// before a paragraph go behind a page break character; behind `pageBreakBefore`
/// only since mode 15; the first paragraph of a section has them, and one that
/// starts in the middle of a page adds them to the 10 pt after the section
/// above.
#[test]
fn what_opens_the_page_decides_the_first_space_before() {
    let layout = |mode: Option<u32>, first: engine::Paragraph, second: engine::Paragraph| {
        let mut d = DocumentTree::new();
        d.settings.compatibility_mode = mode;
        d.blocks = blocks(vec![first, second]).into();
        pages(d)
    };
    let next = || spaced("next", 30, 0);
    let ends_section = |start: engine::SectionType| {
        let mut p = spaced("one", 0, 10);
        p.section_end = Some(Box::new(engine::SectionProps::default()));
        let mut d = DocumentTree::new();
        d.blocks = blocks(vec![p, next()]).into();
        d.body_section.section_type = start;
        pages(d)
    };
    for (mode, behind_break_before) in [
        (None, 30.0),
        (Some(12), 30.0),
        (Some(14), 30.0),
        (Some(15), 0.0),
    ] {
        let page = layout(mode, spaced("one\u{000C}", 0, 10), next());
        assert_eq!(page[1].blocks[0].origin().y, 0.0, "a character, {mode:?}");
        let mut fresh = next();
        fresh.props.page_break_before = Some(true);
        let page = layout(mode, spaced("one", 0, 10), fresh);
        let top = page[1].blocks[0].origin().y;
        assert_eq!(top, behind_break_before, "pageBreakBefore, {mode:?}");
    }
    let page = ends_section(engine::SectionType::NextPage);
    assert_eq!(page[1].blocks[0].origin().y, 30.0, "a section");
    let page = ends_section(engine::SectionType::Continuous);
    assert_eq!(page.len(), 1);
    assert!((gap(&page[0].blocks) - 40.0).abs() < 0.01, "10 + 30");
}

/// A drop cap stands beside its paragraph and takes the space above it: none
/// at the top of a page when it is automatic.
#[test]
fn an_automatic_gap_never_opens_a_page_over_a_drop_cap() {
    let mut d = DocumentTree::new();
    let mut cap = spaced("D", 0, 0);
    cap.props.grab_bag = Some(Box::new(engine::GrabBag {
        fragments: vec![
            br#"<w:framePr w:dropCap="drop" w:lines="3" w:wrap="around" w:vAnchor="text" w:hAnchor="text"/>"#
                .to_vec(),
        ],
    }));
    d.blocks = blocks(vec![cap, automatic("ropped, and the text goes on")]).into();
    let page = &pages(d)[0];
    assert_eq!(page.blocks[1].origin().y, 0.0);
}

/// Word's own rendering of a page (its reading view, the layout it prints)
/// of these paragraphs, all with 12 pt lines and a 0 beside every automatic
/// switch: the gap above each in pt, without and with the setting.
#[test]
fn a_page_of_automatic_gaps_measures_like_words() {
    let zero_beside = |mut p: engine::Paragraph| {
        p.props.spacing = engine::Spacing::default();
        p
    };
    let grey = || spaced("grey", 0, 0);
    let auto = |text| zero_beside(automatic(text));
    let li = |text| zero_beside(item(text, 1, 0));
    let contextual_one = || contextual(spaced("contextual", 10, 10), None);
    let measured: Vec<(engine::Paragraph, [f32; 2])> = vec![
        (auto("first of the page"), [0.0, 0.0]),
        (grey(), [14.0, 0.0]),
        (auto("auto"), [14.0, 0.0]),
        (grey(), [14.0, 0.0]),
        (auto("auto 1"), [14.0, 0.0]),
        (auto("auto 2"), [14.0, 0.0]),
        (grey(), [14.0, 0.0]),
        (li("item 1"), [14.0, 0.0]),
        (li("item 2"), [0.0, 0.0]),
        (li("item 3"), [0.0, 0.0]),
        (grey(), [14.0, 0.0]),
        (spaced("30 pt after", 0, 30), [0.0, 0.0]),
        (auto("auto after 30"), [30.0, 30.0]),
        (grey(), [14.0, 0.0]),
        (spaced("10 after", 0, 10), [0.0, 0.0]),
        (spaced("16 before", 16, 0), [16.0, 26.0]),
        (grey(), [0.0, 0.0]),
        (contextual_one(), [0.0, 0.0]),
        (contextual_one(), [0.0, 0.0]),
        (grey(), [0.0, 0.0]),
    ];
    for (setting, no_html_auto) in [false, true].into_iter().enumerate() {
        let mut d = DocumentTree::new();
        d.settings.no_html_auto_spacing = no_html_auto;
        d.blocks = measured
            .iter()
            .map(|(p, _)| {
                let mut p = p.clone();
                p.props.line_height = Some(engine::LineHeight::Exact { twips: 240 });
                engine::Block::Paragraph(p)
            })
            .collect();
        let page = &pages(d)[0];
        assert_eq!(page.blocks.len(), measured.len());
        let mut bottom = 0.0;
        for (b, (p, want)) in page.blocks.iter().zip(&measured) {
            let (got, want) = (b.origin().y - bottom, want[setting]);
            let what = format!("{}, setting {no_html_auto}", p.text);
            assert!((got - want).abs() < 0.01, "{what}: {got}, not {want}");
            assert!((b.size().height - 12.0).abs() < 0.01, "{what}");
            bottom = b.origin().y + b.size().height;
        }
    }
}

/// The table cache: a neighbour's STYLE is a layout input of a contextual
/// paragraph (it moves the gap without touching the paragraph itself).
#[test]
fn a_neighbours_style_relays_the_cached_table() {
    let _strict = StrictLayoutNotes::on();
    let doc = |second: Option<&str>| {
        let mut d = everywhere(&|| {
            let mut two = spaced("two", 0, 0);
            two.style_id = second.map(str::to_string);
            vec![contextual(spaced("one", 0, 8), None), two]
        });
        for (id, is_default) in [("Normal", true), ("Other", false)] {
            d.styles.insert(
                id.into(),
                engine::ParagraphStyle {
                    id: id.into(),
                    is_default,
                    ..Default::default()
                },
            );
        }
        d
    };
    let mut e = tests::test_engine_with_doc(doc(None));
    let cell_gap = |e: &Engine| {
        let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
        gap(&flows(&pages[0])[1].1)
    };
    assert!(cell_gap(&e).abs() < 0.01);
    e.undo.push(doc(Some("Other")));
    assert!((cell_gap(&e) - 8.0).abs() < 0.01);
    assert!((cell_gap(&e) - 8.0).abs() < 0.01, "warm");
}

/// A drop-cap frame between two paragraphs is no neighbour.
#[test]
fn a_drop_cap_is_stepped_over() {
    let item = |t| contextual(spaced(t, 6, 8), None);
    let mut cap = engine::Paragraph::default();
    cap.props.grab_bag = Some(Box::new(engine::GrabBag {
        fragments: vec![
            br#"<w:framePr w:dropCap="drop" w:lines="3" w:wrap="around" w:vAnchor="text" w:hAnchor="text"/>"#
                .to_vec(),
        ],
    }));
    let blocks = vec![
        engine::Block::Paragraph(item("one")),
        engine::Block::Paragraph(cap),
        engine::Block::Paragraph(item("two")),
    ];
    let doc = DocumentTree::new();
    let sctx = StyleContext::of(&doc);
    let gaps = |i| paragraph_gap::story_gaps_px(&blocks, i, 1.0, sctx);
    assert_eq!(gaps(0), (6.0, 0.0));
    assert_eq!(gaps(2), (0.0, 8.0));
}

/* ------------------------------------------------------------------ */
/* Issue #821 — a row the page cuts between two paragraphs. */

/// A one-cell row of `cell`, in 20 pt lines, on a page with `room` pt left for
/// it: its part on each page as `(height, where its first text starts)`.
fn cut_row(room: f32, sum: bool, cell: Vec<engine::Paragraph>) -> Vec<Option<(f32, f32)>> {
    row_parts(&pages(row_doc(room, sum, cell)))
}

fn row_doc(room: f32, sum: bool, cell: Vec<engine::Paragraph>) -> DocumentTree {
    let exact = |mut p: engine::Paragraph, pt: f32| {
        let twips = (pt * 20.0).round() as i32;
        p.props.line_height = Some(engine::LineHeight::Exact { twips });
        p
    };
    let blank = &pages(DocumentTree::new())[0];
    let content = blank.size.height - blank.margins.top - blank.margins.bottom;
    let mut d = DocumentTree::new();
    d.settings.no_html_auto_spacing = sum;
    d.blocks = vec![
        engine::Block::Paragraph(exact(spaced("above", 0, 0), content - room)),
        engine::Block::Table(engine::Table {
            rows: vec![engine::TableRow {
                cells: vec![engine::TableCell {
                    blocks: blocks(cell.into_iter().map(|p| exact(p, 20.0)).collect()),
                    ..Default::default()
                }],
                ..Default::default()
            }]
            .into(),
            dirty: true,
            ..Default::default()
        }),
    ]
    .into();
    d
}

fn row_parts(pages: &[PageBox]) -> Vec<Option<(f32, f32)>> {
    pages
        .iter()
        .map(|page| {
            let row = &page.blocks.iter().find_map(LayoutBlock::as_table)?.rows[0];
            let first = row.cells[0].content.first().expect("content");
            Some((row.size.height, first.origin().y))
        })
        .collect()
}

/// Word's own page: 40 pt of text with 10 after, then a paragraph with 20 before,
/// and 60 pt of the page left. The 10 stay above the break, the other 10 open the
/// continued cell. Issue #879 — a paragraph whose lines have room and whose
/// space-after has not keeps none of the two lines above the break under widow
/// control, else the first.
#[test]
fn a_row_cut_between_paragraphs_shares_the_gap() {
    let near = |got: Vec<Option<(f32, f32)>>, want: Vec<Option<(f32, f32)>>, what: &str| {
        assert_eq!(got.len(), want.len(), "{what}: {got:?}");
        for (g, w) in got.iter().zip(&want) {
            let same = match (g, w) {
                (Some(g), Some(w)) => (g.0 - w.0).abs() < 0.05 && (g.1 - w.1).abs() < 0.05,
                (g, w) => g == w,
            };
            assert!(same, "{what}: {got:?}, not {want:?}");
        }
    };
    let two = |after, before| {
        vec![
            spaced("a 1\u{2028}a 2", 0, after),
            spaced("b 1\u{2028}b 2\u{2028}b 3", before, 0),
        ]
    };
    let measured = vec![Some((50.0, 0.0)), Some((70.0, 10.0))];
    near(cut_row(60.0, false, two(10, 20)), measured, "Word's page");
    let whole = vec![None, Some((40.0, 0.0))];
    let one = vec![spaced("A", 0, 20)];
    near(
        cut_row(39.5, false, one),
        whole,
        "only the last after overruns",
    );

    for (room, sum, gap, want) in [
        (60.0, false, (20, 10), [(60.0, 0.0), (60.0, 0.0)]),
        (60.0, false, (0, 20), [(40.0, 0.0), (80.0, 20.0)]),
        (60.0, true, (10, 20), [(50.0, 0.0), (80.0, 20.0)]),
        /* Issue #172 — room for one line of the lower one's three: it goes on
        whole, with its part of the gap. */
        (85.0, false, (10, 20), [(50.0, 0.0), (70.0, 10.0)]),
    ] {
        let got = cut_row(room, sum, two(gap.0, gap.1));
        let what = format!("{room} pt left, {gap:?}, added {sum}");
        near(got, want.map(Some).to_vec(), &what);
    }
    near(
        cut_row(45.0, false, two(10, 20)),
        vec![None, Some((120.0, 0.0))],
        "no room for the space-after",
    );
    let apart = |i: usize, mut cell: Vec<engine::Paragraph>| {
        cell[i].props.widow_control = Some(false);
        cell
    };
    near(
        cut_row(85.0, false, apart(1, two(10, 20))),
        vec![Some((80.0, 0.0)), Some((40.0, 0.0))],
        "a cut inside a paragraph has no gap to share",
    );
    let parts = vec![Some((20.0, 0.0)), Some((100.0, 0.0))];
    near(
        cut_row(45.0, false, apart(0, two(10, 20))),
        parts.clone(),
        "no widow control",
    );

    /* The table cache sees the switch. */
    let _strict = StrictLayoutNotes::on();
    let mut e = tests::test_engine_with_doc(row_doc(45.0, false, two(10, 20)));
    let laid = |e: &Engine| {
        let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
        row_parts(&pages)
    };
    near(laid(&e), vec![None, Some((120.0, 0.0))], "cold");
    e.undo.push(row_doc(45.0, false, apart(0, two(10, 20))));
    near(laid(&e), parts.clone(), "switched off");
    near(laid(&e), parts, "warm");
}

/// A space-before no page can hold gives way: the text opens a page of its own
/// instead of ending up past the bottom of one.
#[test]
fn a_gap_taller_than_the_page_never_takes_a_cells_text_with_it() {
    for (cell, want) in [
        (vec![spaced("b", 800, 0)], vec![None, Some(0.0)]),
        (
            vec![spaced("a", 0, 0), spaced("b", 800, 0)],
            vec![Some(0.0), Some(0.0)],
        ),
    ] {
        let parts = cut_row(60.0, false, cell);
        let tops: Vec<Option<f32>> = parts.iter().map(|p| p.map(|(_, top)| top)).collect();
        assert_eq!(tops, want);
    }
}

/* ------------------------------------------------------------------ */
/* Issue #980 - the space under a note's last paragraph. */

/// A page whose two paragraphs refer to two notes of `kind` made of `body`.
fn two_notes(kind: engine::NoteKind, body: &dyn Fn(&str) -> engine::Paragraph) -> PageBox {
    let mut d = DocumentTree::new();
    let refer = |id: u32| {
        let reference = match kind {
            engine::NoteKind::Footnote => engine::InlineKind::FootnoteRef {
                id,
                custom_mark_follows: false,
            },
            engine::NoteKind::Endnote => engine::InlineKind::EndnoteRef {
                id,
                custom_mark_follows: false,
            },
        };
        with_object("text", reference)
    };
    d.blocks = blocks(vec![refer(1), refer(2)]).into();
    for (id, text) in [(1, "first"), (2, "second")] {
        let story = engine::NoteStory {
            id,
            kind,
            note_type: engine::NoteType::Normal,
            body: blocks(vec![body(text)]),
            source_xml: None,
            dirty: false,
        };
        match kind {
            engine::NoteKind::Footnote => d.footnote_stories.insert(id, story),
            engine::NoteKind::Endnote => d.endnote_stories.insert(id, story),
        };
    }
    pages(d).swap_remove(0)
}

/// Every Pandoc document: 10 pt after each note's paragraph. They stand
/// between two notes and, at the foot of the page, above the bottom margin
/// (Word's page: #879), so the body has that much less room. Automatic
/// spacing is 14 pt there.
#[test]
fn a_notes_last_space_after_takes_its_room() {
    let ten = |text: &str| spaced(text, 0, 10);
    for kind in [engine::NoteKind::Footnote, engine::NoteKind::Endnote] {
        let flat = two_notes(kind, &|text| spaced(text, 0, 0));
        for (body, want) in [
            (&ten as &dyn Fn(&str) -> engine::Paragraph, 10.0),
            (&automatic, 14.0),
        ] {
            let page = two_notes(kind, body);
            let band = |page: &PageBox| match kind {
                engine::NoteKind::Footnote => page.footnotes.clone(),
                engine::NoteKind::Endnote => page.endnotes.clone(),
            };
            let (flat, band) = (band(&flat), band(&page));
            let text_bottom = |i: usize| {
                let e = &band.entries[i];
                let last = e.blocks.last().expect("a paragraph");
                e.origin.y + last.origin().y + last.size().height
            };
            let between = band.entries[1].origin.y - text_bottom(0);
            assert!((between - want).abs() < 0.01, "{kind:?}: {between}");
            assert!((band.content_height() - text_bottom(1) - want).abs() < 0.01);
            if kind == engine::NoteKind::Footnote {
                let foot = page.size.height - page.margins.bottom;
                let below = foot - band.y - text_bottom(1);
                assert!((below - want).abs() < 0.01, "under the last: {below}");
                assert!((flat.y - band.y - 2.0 * want).abs() < 0.01);
            }
        }
    }
}

/* ------------------------------------------------------------------ */
/* The committed fixture, read from its `.docx` and laid out. */

/// `paragraph_spacing.docx`: Word's default template with a heading, "List
/// Paragraph" bullets on two levels, web paragraphs, an indented style and
/// a spaced header (issues #826 / #816 / #818 / #819).
#[test]
fn the_fixture_lays_out_by_words_rules() {
    let doc = format_docx::read_docx(&format_docx::test_fixtures::paragraph_spacing_docx())
        .expect("read")
        .document;
    let page = &pages(doc)[0];
    let gaps: Vec<f32> = page.blocks.windows(2).map(gap).collect();
    let want = [
        18.0, // the heading's 18 pt before swallows the template's 8 after
        4.0,  // the heading's own after
        0.0,  // "List Paragraph" items sit together
        0.0,  // the nested one too
        0.0,  // the item above drops its after; "Item apart" asks for none
        14.0, // its 8 pt after stays, under an automatic 14
        14.0, 14.0, // one automatic gap between two web paragraphs
        6.0,  // the automatic gap below switched off
        8.0, 8.0, 8.0,
        0.0, // the empty line behind the table the file ends with (issue #1452)
    ];
    assert_eq!(gaps.len(), want.len());
    for (i, (got, want)) in gaps.iter().zip(want).enumerate() {
        assert!((got - want).abs() < 0.01, "gap {i}: {got}, not {want}");
    }
    let cell = &page.blocks[12].as_table().expect("the table").rows[0].cells[0];
    assert_eq!(cell.content[0].flow_spacing(), (0.0, 0.0), "a cell's edges");
    let header = page.header.as_ref().expect("header");
    assert!((gap(&header.blocks) - 12.0).abs() < 0.01);

    /* Where each paragraph's first line starts, in pt from the margin. */
    let x = |i: usize| match &page.blocks[i] {
        LayoutBlock::Paragraph(p) => p.lines[0].origin.x,
        LayoutBlock::Table(_) => panic!("block {i} is the table"),
    };
    for (i, want, what) in [
        (0, 0.0, "body text"),
        (2, 36.0, "a first-level item"),
        (
            4,
            72.0,
            "a nested item: its level's indent, not List Paragraph's",
        ),
        (5, 36.0, "List Paragraph without a list"),
        (9, 54.0, "the style's indent + first line"),
        (10, 18.0, "left taken to 0, the style's first line kept"),
        (11, 36.0, "first line taken to 0, the style's left kept"),
    ] {
        assert!((x(i) - want).abs() < 0.01, "{what}: {}, not {want}", x(i));
    }
}
