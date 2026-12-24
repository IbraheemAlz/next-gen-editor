//! Issue #575 — a legacy `.doc`'s style sheet and font table open through
//! the real dispatcher (`OpenDocument`) into the same structures the
//! `.docx` reader fills, so the ONE direction resolution
//! (`paragraph_base_direction` — layout, caret read-back, accessibility
//! mirror), the font-derived line pitch (#475), the font read-back
//! (`SelectionChanged.resolved_font_latin` through the substitution
//! table) and `ModifyStyle` work on it unchanged. The `.doc` is built in
//! memory (`format_doc::test_builder::styled_sample`): Normal is
//! right-to-left 12 pt Arial with 8 pt after, Heading 1 bold 16 pt, a
//! "Quote Char" character style, a paragraph made left-to-right directly.

use super::*;
use bridge::FontSource;
use format_doc::test_builder::{SAMPLE_TEXTS, build, styled_sample};

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// The test engine with the styled `.doc` opened through `OpenDocument`.
fn opened() -> Engine {
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text(""));
    let evt = apply(
        &mut e,
        Command::OpenDocument {
            bytes: build(&styled_sample()),
            format: bridge::DocFormat::Docx,
            name: Some("styled.doc".into()),
            defaults: None,
            limits: None,
            password: None,
        },
    );
    let Event::DocumentLoaded { warnings, .. } = evt else {
        panic!("expected DocumentLoaded, got {evt:?}");
    };
    assert!(
        warnings.is_empty(),
        "styles are imported, nothing to report: {warnings:?}"
    );
    e
}

fn top(idx: u32) -> BridgeBlockPath {
    BridgeBlockPath {
        steps: vec![BridgePathStep::Block { idx }],
    }
}

/// Normal is right-to-left: the three paragraphs that do not say
/// otherwise — a Latin one among them — are RTL everywhere the editor
/// asks; the fourth is LTR by its own direct formatting.
const EXPECTED: [ShapingDirection; 4] = [
    ShapingDirection::Rtl,
    ShapingDirection::Rtl,
    ShapingDirection::Rtl,
    ShapingDirection::Ltr,
];

#[test]
fn normal_makes_the_unformatted_paragraphs_right_to_left() {
    let e = opened();
    let doc = e.undo.current();
    let dirs: Vec<ShapingDirection> = (0..4)
        .map(|i| {
            paragraph_base_direction(
                doc.nth_paragraph(i).unwrap(),
                &doc.style_cascade(),
                ShapingDirection::Ltr,
            )
        })
        .collect();
    assert_eq!(dirs, EXPECTED, "against the editor's LTR boot base");
    assert_eq!(
        document_base_direction(doc, ShapingDirection::Ltr),
        ShapingDirection::Rtl,
        "the document default: Normal"
    );
    let read_back: Vec<ShapingDirection> =
        (0..4).map(|i| e.paragraph_direction_at(&top(i))).collect();
    assert_eq!(read_back, EXPECTED, "the caret's read-back");
    let mirrored: Vec<Direction> = e
        .build_a11y_nodes()
        .iter()
        .filter_map(|n| match n {
            A11yNode::Paragraph(p) => Some(p.resolved_direction),
            _ => None,
        })
        .collect();
    assert_eq!(
        mirrored,
        vec![
            Direction::Rtl,
            Direction::Rtl,
            Direction::Rtl,
            Direction::Ltr
        ],
        "the accessibility mirror"
    );
    /* The character style rides its run (the mirror's italic). */
    let runs: Vec<(String, bool)> = e
        .build_a11y_nodes()
        .iter()
        .filter_map(|n| match n {
            A11yNode::Paragraph(p) if p.runs.iter().any(|r| r.text == "quoted") => Some(
                p.runs
                    .iter()
                    .map(|r| (r.text.clone(), r.italic))
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(
        runs,
        vec![
            ("Before ".to_string(), false),
            ("quoted".to_string(), true),
            (" after".to_string(), false)
        ]
    );
}

/// The styles lay the document out: every paragraph box is right-to-left
/// as resolved, the bold 16 pt heading's line is taller than Normal's
/// 12 pt one (font-derived pitch, #475), and the geometry is pinned.
#[test]
fn the_styles_lay_the_document_out() {
    let e = opened();
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    let boxes: Vec<&layout::ParagraphBox> = pages[0]
        .blocks
        .iter()
        .filter_map(|b| match b {
            LayoutBlock::Paragraph(p) => Some(p),
            LayoutBlock::Table(_) => None,
        })
        .collect();
    assert_eq!(boxes.len(), 4);
    assert_eq!(
        boxes.iter().map(|b| b.direction).collect::<Vec<_>>(),
        EXPECTED.to_vec()
    );
    let line = |i: usize| boxes[i].lines[0].height;
    assert!(
        line(1) > line(0),
        "heading 1 (16 pt) {} > Normal (12 pt) {}",
        line(1),
        line(0)
    );
    let gap = |i: usize| boxes[i + 1].origin.y - (boxes[i].origin.y + boxes[i].size.height);
    assert!(
        (gap(0) - 12.0).abs() < 0.01,
        "the larger of 8 after and 12 before (#826): {}",
        gap(0)
    );
    assert!((gap(1) - 8.0).abs() < 0.01, "Normal's 8 after: {}", gap(1));
    assert_eq!(
        format!("{:#018x}", layout::geometry_fingerprint(&pages)),
        PINNED_FINGERPRINT,
    );
}

/// The styled sample under its styles (issue #575). Issue #623 — Heading 1
/// names only its space-before, so it keeps Normal's 8 pt after (each gap
/// cascades on its own): the paragraph under it moved down by 8 pt; was
/// `0xf5ed85d24d40ec56`. Issue #826 — the heading's 12 pt before swallows
/// the 8 pt after above it (they used to add up to 20); was
/// `0x1b02ba57a5e432a4`. Issue #852 — a paragraph mark that is not marked
/// right-to-left has the plain size (12 pt), not the complex-script one
/// (14 pt), in a right-to-left paragraph too; was `0xa92941c0869ba901`.
const PINNED_FINGERPRINT: &str = "0x1624039d21b1f601";

/// The caret in a Normal paragraph reads back Normal's Arial — served by
/// its metric clone (the test engine's Liberation Sans), exactly as a
/// `.docx` run naming Arial would.
#[test]
fn the_style_font_reads_back_through_the_substitution_table() {
    let mut e = opened();
    let at = bpos_top(0, 3);
    let evt = apply(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: at.clone(),
                end: at.clone(),
            },
            caret: at,
        },
    );
    let Event::SelectionChanged {
        resolved_font_latin,
        resolved_font_cs,
        font_source,
        ..
    } = evt
    else {
        panic!("expected SelectionChanged, got {evt:?}");
    };
    assert_eq!(
        (resolved_font_latin.as_str(), resolved_font_cs.as_str()),
        ("Arial", "Simplified Arabic")
    );
    assert_eq!(font_source.latin, FontSource::Substituted);
    assert_eq!(font_source.complex_script, FontSource::Style);
    assert!(
        e.font_substitutions()
            .iter()
            .any(|s| s.family == "Arial" && s.slot == bridge::FontSlot::Latin)
    );
}

/// The document's `.docx`, read back.
fn saved(e: &mut Engine) -> DocumentTree {
    let Event::DocumentSaved { bytes, .. } = apply(
        e,
        Command::SaveDocument {
            format: DocFormat::Docx,
        },
    ) else {
        panic!("the save answers DocumentSaved");
    };
    format_docx::read_docx(&bytes)
        .expect("the saved .docx reads")
        .document
}

/// Issues #627 / #801 — an import saved as it is: `styles.xml` defines the
/// character style its run names, so the reopened word looks the same, and
/// the headings keep the formatting only their style gives them.
#[test]
fn an_unedited_import_saves_the_styles_its_text_names() {
    let mut e = opened();
    let look = |doc: &DocumentTree, paragraph: u32, at: u32| {
        let p = doc.nth_paragraph(paragraph).unwrap();
        doc.resolve_text_style(p.style_id.as_deref(), Some(&p.style_at(at)))
    };
    let quoted = "Before ".len() as u32;
    let imported = e.undo.current().clone();
    let run = imported.nth_paragraph(2).unwrap().style_at(quoted);
    assert_eq!(
        (run.char_style.as_deref(), run.italic, run.color),
        (Some("QuoteChar"), None, None),
        "the run holds the name, the style the look"
    );
    let shown = look(&imported, 2, quoted);
    assert_eq!(
        (shown.italic, shown.color),
        (Some(true), Some([0x80, 0, 0, 0xFF]))
    );
    let saved = saved(&mut e);
    assert_eq!(saved.char_styles["QuoteChar"].name, "Quote Char");
    assert_eq!(look(&saved, 2, quoted), shown);
    assert_eq!(look(&saved, 1, 0).bold, Some(true), "the heading's bold");
    assert_eq!(look(&saved, 1, 0), look(&imported, 1, 0));
}

/// `ModifyStyle` on an imported style re-cascades its paragraphs, and a
/// save writes a `.docx` whose styles and paragraph styles read back.
#[test]
fn an_imported_style_is_modified_and_saved() {
    let mut e = opened();
    apply(
        &mut e,
        Command::ModifyStyle {
            style_id: "Heading1".into(),
            properties: bridge::BridgeStyleProperties {
                para_props: Some(bridge::BridgeParaPropertiesPatch {
                    alignment: Some(bridge::Alignment::Center),
                    ..Default::default()
                }),
                ..Default::default()
            },
        },
    );
    let doc = e.undo.current();
    assert_eq!(
        doc.nth_paragraph(1).unwrap().props.alignment,
        Some(engine::Alignment::Center)
    );
    assert_eq!(doc.nth_paragraph(0).unwrap().props.alignment, None);

    let saved = saved(&mut e);
    let texts: Vec<String> = (0..4)
        .map(|i| saved.nth_paragraph(i).unwrap().text.clone())
        .collect();
    assert_eq!(texts, SAMPLE_TEXTS.to_vec());
    assert!(saved.styles["Normal"].is_default);
    assert_eq!(saved.styles["Heading1"].based_on.as_deref(), Some("Normal"));
    let h = saved.nth_paragraph(1).unwrap();
    assert_eq!(h.style_id.as_deref(), Some("Heading1"));
    assert_eq!(h.props.alignment, Some(engine::Alignment::Center));
    assert_eq!(
        saved.nth_paragraph(0).unwrap().props.direction,
        Some(engine::TextDirection::Rtl),
        "Normal's bidi survives the save"
    );
}
