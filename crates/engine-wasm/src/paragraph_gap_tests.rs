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
        }],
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
            page.header.as_ref().expect("header").blocks.clone(),
        ),
        (
            "footer",
            page.footer.as_ref().expect("footer").blocks.clone(),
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
/// neighbours, nothing at a cell's top and bottom; 5 + 10 pt under the
/// compatibility setting.
#[test]
fn automatic_spacing_is_fourteen_points_and_none_at_a_cell_edge() {
    let pair = || vec![automatic("one"), automatic("two")];
    assert_gaps(gaps_of(&[], &pair), 14.0, "automatic");
    let mut doc = everywhere(&pair);
    let content = |doc: &DocumentTree| flows(&pages(doc.clone())[0])[1].1.clone();
    let cell = content(&doc);
    assert_eq!(cell[0].flow_spacing(), (0.0, 14.0));
    assert_eq!(cell[1].flow_spacing(), (14.0, 0.0));
    doc.settings.no_html_auto_spacing = true;
    assert!((gap(&content(&doc)) - 15.0).abs() < 0.01);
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
