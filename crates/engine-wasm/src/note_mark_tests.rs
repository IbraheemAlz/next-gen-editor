//! Issue #1115 — the number of a note is a superscript once: as large and as
//! high as any other, whether its run says so (what we save), its character
//! style does (what Word saves) or neither (a note just inserted).

use crate::*;

/// `Word`, a superscript 1, ` next` and the number of a note whose run has
/// `look`; the note opens with that number in the same look.
fn document(look: &engine::SpanStyle) -> DocumentTree {
    let raised = engine::SpanStyle {
        vert_align: Some(engine::VertAlign::Superscript),
        ..Default::default()
    };
    let paragraph = |text: &str, at: u32, kind: engine::InlineKind, others: &[(u32, u32)]| {
        let mut spans: Vec<_> = others
            .iter()
            .map(|&(start, end)| (start, end, raised.clone()))
            .collect();
        spans.push((at, at + 3, look.clone()));
        engine::Paragraph {
            text: text.into(),
            spans: spans
                .into_iter()
                .map(|(start, end, style)| engine::StyleRun { start, end, style })
                .collect(),
            inline_objects: vec![engine::InlineObject {
                at,
                kind,
                anchor: None,
                source_xml: None,
                drawing: None,
            }],
            ..Default::default()
        }
    };
    let kind = engine::NoteKind::Footnote;
    let reference = engine::InlineKind::FootnoteRef {
        id: 1,
        custom_mark_follows: false,
    };
    let mut doc = DocumentTree::new();
    let id = "FootnoteReference";
    let style = engine::char_styles::builtin_character_style(
        id,
        engine::char_styles::DEFAULT_CHARACTER_STYLE,
    );
    let mut styles = engine::CharacterStyles::default();
    styles.insert(id.into(), style.expect("Word has it"));
    doc.char_styles = styles.into();
    let text = paragraph("Word1 next\u{FFFC}.", 10, reference, &[(4, 5)]);
    doc.blocks = vec![engine::Block::Paragraph(text)].into();
    let own = engine::InlineKind::NoteSelfRef { kind };
    let note = paragraph("\u{FFFC} the note", 0, own, &[]);
    doc.footnote_stories.insert(
        1,
        engine::NoteStory {
            id: 1,
            kind,
            note_type: engine::NoteType::Normal,
            body: vec![engine::Block::Paragraph(note)],
            source_xml: None,
            dirty: false,
        },
    );
    doc
}

/// `(size, height above the baseline)` in points of the ordinary
/// superscript, the number in the text and the one in front of the note.
fn marks(look: &engine::SpanStyle) -> [(f32, f32); 3] {
    let engine = tests::test_engine_with_doc(document(look));
    let pages = engine.build_pages(1.0, false, None).expect("lays out").0;
    let runs = |blocks: &[LayoutBlock]| -> Vec<layout::VisualRun> {
        let paragraph = blocks[0].as_paragraph().expect("text");
        paragraph.lines[0].runs.to_vec()
    };
    let of = |run: &layout::VisualRun| (run.attrs.px_size, run.attrs.baseline_shift_px);
    let number = |runs: &[layout::VisualRun]| {
        let marked = |r: &&layout::VisualRun| r.glyphs[0].inline_footnote_marker.is_some();
        of(runs.iter().find(marked).expect("the number"))
    };
    let body = runs(&pages[0].blocks);
    let plain = body.iter().find(|r| r.source_range == (4..5));
    let note = runs(&pages[0].footnotes.entries[0].blocks);
    [of(plain.expect("the 1")), number(&body), number(&note)]
}

#[test]
fn the_number_of_a_note_is_a_superscript_once() {
    let says = engine::SpanStyle {
        vert_align: Some(engine::VertAlign::Superscript),
        ..Default::default()
    };
    let styled = engine::SpanStyle {
        char_style: Some("FootnoteReference".into()),
        ..Default::default()
    };
    for look in [says, styled, engine::SpanStyle::default()] {
        let [plain, text, note] = marks(&look);
        assert_eq!(text, plain, "in the text: {look:?}");
        assert_eq!(note, plain, "in front of the note: {look:?}");
    }
}
