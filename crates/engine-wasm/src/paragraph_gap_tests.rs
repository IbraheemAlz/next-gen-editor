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
