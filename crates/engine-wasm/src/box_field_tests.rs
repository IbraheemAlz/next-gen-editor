//! Issue #1006 — a page number inside a text box: on every page the box shows
//! the page's own.

use super::live_field_tests::painted_lines;
use super::*;

/// Text with a field at every `{CODE|stored}`.
fn with_fields(marked: &str) -> engine::Paragraph {
    let mut p = engine::Paragraph::default();
    let mut rest = marked;
    while let Some((before, field)) = rest.split_once('{') {
        let (field, after) = field.split_once('}').expect("closed");
        let (code, stored) = field.split_once('|').expect("a result");
        p.text += before;
        let start = p.text.len() as u32;
        p.text += stored;
        p.fields.push(engine::Field {
            start,
            end: p.text.len() as u32,
            instruction: code.into(),
            span: None,
            source: None,
        });
        rest = after;
    }
    p.text += rest;
    p
}

/// `p` with a box that holds `story` behind its text.
fn with_box(
    mut p: engine::Paragraph,
    story: Vec<engine::Paragraph>,
    inches: i64,
) -> engine::Paragraph {
    let at = p.text.len() as u32;
    p.text.push('\u{FFFC}');
    p.inline_objects.push(engine::InlineObject {
        at,
        kind: engine::InlineKind::TextBox {
            width_emu: inches * 914_400,
            height_emu: 914_400,
            story: Box::new(engine::TextBoxStory {
                body: story.into_iter().map(engine::Block::Paragraph).collect(),
                ..Default::default()
            }),
        },
        anchor: Some(Box::new(engine::FloatAnchor::default())),
        source_xml: None,
        drawing: None,
    });
    p
}

/// Eleven pages, `Page 10 of 11` in a box of their footer, a box in that box,
/// and one in the body of the last page.
fn eleven_pages() -> DocumentTree {
    let inner = vec![with_fields("[{PAGE|9}]")];
    let said = with_fields("Page {PAGE|9} of {NUMPAGES|9}!");
    let footer = with_box(
        with_fields("foot"),
        vec![said, with_box(with_fields("p. {PAGE|9} "), inner, 1)],
        4,
    );
    let mut doc = DocumentTree::from_text(&"\u{000C}".repeat(10));
    let in_body = with_box(with_fields("body"), vec![with_fields("({PAGE|9})")], 2);
    doc.blocks.push_back(engine::Block::Paragraph(in_body));
    doc.with_updated_footer_part("ngeFtr1006", vec![engine::Block::Paragraph(footer)])
        .set_section_hf_ref_at(
            engine::LogicalPos::new(engine::BlockPath::top(0), 0),
            false,
            engine::HeaderFooterRole::Default,
            Some("ngeFtr1006"),
        )
}

/// What the boxes of `floats` paint, a box in a box behind its own.
fn boxes(floats: &[layout::FloatBox]) -> Vec<String> {
    let mut out = Vec::new();
    for frame in floats.iter().filter_map(|f| f.text_box.as_deref()) {
        let story = &frame.source.story.body;
        for (block, source) in frame.blocks.iter().zip(story) {
            let source = source.as_paragraph().expect("text");
            let lines = painted_lines(block.as_paragraph().expect("text"), source);
            out.push(lines.concat().replace('\u{FFFC}', ""));
        }
        out.extend(boxes(&frame.floats));
    }
    out
}

fn screen(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

#[test]
fn a_box_says_the_number_of_its_page() {
    let e = tests::test_engine_with_doc(eleven_pages());
    let pages = screen(&e);
    assert_eq!(pages.len(), 11);
    for (n, page) in (1..).zip(&pages) {
        let mut said = boxes(&page.floats);
        if n == 11 {
            let body = said.iter().position(|text| text == "(11)");
            said.remove(body.expect("the box in the body"));
        }
        let number = format!("Page {n} of 11!");
        assert_eq!(said, [number, format!("p. {n} "), format!("[{n}]")]);
    }

    /* What stands behind a value is where the stored text has it: the caret
    in the box, a click and the box inside find their places. */
    let foot = pages[9].floats[0].text_box.as_deref().expect("a box");
    let lines = &foot.blocks[0].as_paragraph().expect("text").lines;
    let end = lines[0].runs.iter().map(|r| r.source_range.end).max();
    assert_eq!(end, Some("Page 9 of 9!".len() as u32));
    let nested = foot.floats.first().expect("the box in the box");
    assert_eq!(nested.at, "p. 9 ".len() as u32);
}

#[test]
fn a_pdf_says_it_too() {
    let e = tests::test_engine_with_doc(eleven_pages());
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::A1b) else {
        panic!("exported");
    };
    let pages = format_pdf::test_support::extracted_text(&bytes);
    assert_eq!(pages.len(), 11);
    for (n, text) in (1..).zip(&pages) {
        let text = text.replace('\n', "");
        assert!(text.contains(&format!("Page {n} of 11!")), "{n}: {text}");
        assert!(text.contains(&format!("[{n}]")), "{n}: {text}");
    }
    assert!(pages[10].contains("(11)"), "{}", pages[10]);
}

/// A page more: the total in the boxes of the pages nothing else changed on.
#[test]
fn a_new_page_counts_in_every_box() {
    let mut e = tests::test_engine_with_doc(eleven_pages());
    e.ensure_layout_snapshot(1.0, true, None).expect("layout");
    let end = bridge::LogicalPos {
        path: bridge::BlockPath::top(9),
        offset: 0,
    };
    shared_page_tests::apply(
        &mut e,
        Command::InsertText {
            at: Some(end),
            text: "\u{000C}".into(),
        },
    );
    e.ensure_layout_snapshot(1.0, true, None).expect("layout");
    let snapshot = e.layout_snapshot.borrow();
    let pages = &snapshot.as_ref().expect("a snapshot").pages;
    assert_eq!(pages.len(), 12);
    for (n, page) in (1..).zip(pages) {
        let said = boxes(&page.floats);
        assert!(said.contains(&format!("Page {n} of 12!")), "{n}: {said:?}");
    }
}

/// What the texts inside the drawings of `page` paint: in line in a band or
/// the body, and floating.
fn drawn(page: &PageBox) -> Vec<String> {
    let mut found: Vec<std::sync::Arc<layout::DrawingBox>> = Vec::new();
    let mut inline = |p: &ParagraphBox| {
        for glyph in p.lines.iter().flat_map(|l| &l.runs).flat_map(|r| &r.glyphs) {
            if let Some(layout::InlinePicture::Drawing(d)) = &glyph.inline_picture {
                found.push(d.clone());
            }
        }
    };
    layout::boxes::for_each_paragraph_in_blocks(&page.blocks, &mut inline);
    for band in [&page.header, &page.footer].into_iter().flatten() {
        band.for_each_paragraph(&mut inline);
    }
    found.extend(page.floats.iter().filter_map(|f| f.drawing.clone()));
    let mut out = Vec::new();
    for item in found.iter().flat_map(|d| &d.items) {
        let layout::DrawingItem::Text(text) = item else {
            continue;
        };
        for block in &text.blocks {
            let p = block.as_paragraph().expect("text");
            let source = engine::Paragraph {
                text: text.texts[p.source_paragraph_id as usize].clone(),
                ..Default::default()
            };
            out.push(painted_lines(p, &source).concat());
        }
    }
    out
}

/// The texts of a group of shapes, in line in the header and floating over
/// the body: every page its own, and none of the pages shares a drawing.
#[test]
fn a_group_of_shapes_says_the_number_of_its_page() {
    let shape = |text: &str| engine::drawing::Shape {
        frame: engine::drawing::ShapeFrame {
            width_emu: 3 * 914_400,
            height_emu: 914_400,
            ..Default::default()
        },
        text: Some(Box::new(engine::drawing::ShapeText {
            story: engine::TextBoxStory {
                body: vec![engine::Block::Paragraph(with_fields(text))],
                ..Default::default()
            },
            frame: Default::default(),
            turn: 0,
        })),
        ..Default::default()
    };
    let group = |text: &str, anchor: Option<engine::FloatAnchor>| {
        let mut p = with_fields("group");
        let at = p.text.len() as u32;
        p.text.push('\u{FFFC}');
        p.inline_objects.push(engine::InlineObject {
            at,
            kind: engine::InlineKind::Image {
                rel_id: String::new(),
                width_emu: 3 * 914_400,
                height_emu: 914_400,
                media_key: None,
                framing: Default::default(),
            },
            anchor: anchor.map(Box::new),
            source_xml: None,
            drawing: Some(std::sync::Arc::new(engine::drawing::Drawing {
                width_emu: 3 * 914_400,
                height_emu: 914_400,
                shapes: vec![shape(text)],
                ..Default::default()
            })),
        });
        engine::Block::Paragraph(p)
    };
    let mut doc = DocumentTree::from_text(&"\u{000C}".repeat(10));
    let floating = engine::FloatAnchor::default();
    doc.blocks
        .push_back(group("p. {PAGE|9}", Some(floating.clone())));
    let header = group("{PAGE|9} / {NUMPAGES|9}.", None);
    let doc = doc
        .with_updated_header_part("ngeHdr1006", vec![header])
        .set_section_hf_ref_at(
            engine::LogicalPos::new(engine::BlockPath::top(0), 0),
            true,
            engine::HeaderFooterRole::Default,
            Some("ngeHdr1006"),
        );
    let pages = screen(&tests::test_engine_with_doc(doc));
    for (n, page) in (1..).zip(&pages) {
        let mut expected = vec![format!("{n} / 11.")];
        expected.extend((n == 11).then(|| "p. 11".to_string()));
        assert_eq!(drawn(page), expected);
    }
}
