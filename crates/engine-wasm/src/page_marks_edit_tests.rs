//! Issues #860 / #1007 — the page marks through the real dispatcher, where a
//! layout or a real package decides: a picture watermark, the caret of an
//! open header, the handles of a line in a header, an object behind a field.

use super::*;
use bridge::{BridgePageMarks, BridgeWatermark, Color, HeaderFooterArea};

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
    block_on(e.apply(cmd))
}

fn open(bytes: &[u8]) -> Engine {
    let doc = format_docx::read_docx(bytes).expect("read").document;
    crate::tests::test_engine_with_doc(doc)
}

/// The document of the saved package.
fn saved(e: &Engine) -> DocumentTree {
    let bytes = format_docx::save_docx(e.undo.current()).expect("save");
    format_docx::read_docx(&bytes).expect("reopen").document
}

fn set_watermark(e: &mut Engine, text: Option<&str>) -> Option<BridgePageMarks> {
    let watermark = text.map(|text| BridgeWatermark {
        text: text.into(),
        font: None,
        color: Color {
            r: 0xC0,
            g: 0,
            b: 0,
            a: 255,
        },
        semitransparent: true,
        diagonal: true,
    });
    let _ = apply(e, Command::SetWatermark { watermark });
    e.page_marks_state()
}

/// The letters of the default header.
fn header_text(e: &Engine) -> String {
    let doc = e.undo.current();
    let refs = engine::resolve_hf_inheritance(&doc.effective_sections());
    let rid = refs[0].0.default.as_deref().expect("a header");
    let p = doc.headers[rid][0].as_paragraph().expect("a paragraph");
    p.text.replace('\u{FFFC}', "")
}

fn enter_header(e: &mut Engine) {
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    };
    let _ = apply(e, enter);
}

/// Word's picture watermark is one to remove, and a text one takes its place
/// instead of standing on it.
#[test]
fn a_picture_watermark_is_removed_and_replaced() {
    let docx = format_docx::test_fixtures::picture_watermark_docx(b"not decoded here");
    let pictures = |doc: &DocumentTree| {
        let blocks = doc.headers.values().flatten();
        let paragraphs = blocks.filter_map(|b| b.as_paragraph());
        let objects = paragraphs.flat_map(|p| &p.inline_objects);
        objects
            .filter(|o| matches!(o.kind, engine::InlineKind::Image { .. }))
            .count()
    };
    let mut e = open(&docx);
    let marks = e.page_marks_state().expect("marks");
    assert!(marks.picture_watermark && marks.watermark.is_none());
    assert_eq!(pictures(&saved(&e)), 1);

    let marks = set_watermark(&mut e, None);
    assert!(marks.is_none_or(|m| !m.picture_watermark));
    assert_eq!(pictures(&saved(&e)), 0);
    assert_eq!(header_text(&e), "Header text");
    let _ = apply(&mut e, Command::Undo);
    assert!(e.page_marks_state().is_some_and(|m| m.picture_watermark));

    let marks = set_watermark(&mut e, Some("DRAFT")).expect("marks");
    assert!(!marks.picture_watermark);
    assert_eq!(marks.watermark.expect("a text").text, "DRAFT");
    let doc = saved(&e);
    assert_eq!(pictures(&doc), 0);
    assert_eq!(doc.watermark().map(|w| w.text.as_str()), Some("DRAFT"));
}

/// The caret of the open header stays between the same letters when a
/// watermark comes, changes and goes: a crash recovery, which has no layout,
/// types the next letter in the same place.
#[test]
fn a_watermark_moves_no_caret_of_the_open_header() {
    let session = |layout: bool| {
        let mut e = crate::tests::test_engine_with_doc(DocumentTree::from_text("Body"));
        let typed = |t: &str| Command::InsertText {
            at: None,
            text: t.into(),
        };
        enter_header(&mut e);
        let _ = apply(&mut e, typed("Head"));
        let left = Command::MoveCaret {
            direction: bridge::MoveDirection::Left,
            extend: false,
        };
        let _ = apply(&mut e, left);
        let cfg = e.layout_cfg.clone();
        for mark in [Some("ONE"), Some("TWO TWO"), None] {
            if !layout {
                e.layout_cfg = None;
            }
            set_watermark(&mut e, mark);
            let _ = apply(&mut e, typed("x"));
            e.layout_cfg = cfg.clone();
        }
        assert!(e.story_active(), "still in the header");
        header_text(&e)
    };
    assert_eq!(session(true), "Heaxxxd");
    assert_eq!(session(false), "Heaxxxd");
}

/// The handles of a line in a header do what they show, and the watermark of
/// the open header shows none.
#[test]
fn a_line_of_the_header_is_resized() {
    let mut e = crate::tests::test_engine_with_doc(DocumentTree::from_text("Body"));
    enter_header(&mut e);
    let _ = apply(&mut e, Command::InsertHorizontalLine);
    set_watermark(&mut e, Some("DRAFT"));
    let rects = e.image_geometry().expect("geometry");
    let [line] = rects.as_slice() else {
        panic!("the line alone: {rects:?}");
    };
    let resize = Command::ResizeImage {
        path: line.path.clone(),
        at: line.at,
        width_emu: 100 * engine::EMU_PER_PT,
        height_emu: 3 * engine::EMU_PER_PT,
        story: line.story.clone(),
    };
    let evt = apply(&mut e, resize);
    let target = Some(bridge::ErrorKind::NoSuchTarget);
    assert!(
        !matches!(&evt, Event::Error { kind, .. } if *kind == target),
        "{evt:?}"
    );
    let sized = &e.image_geometry().expect("geometry")[0];
    assert_eq!(sized.height_emu, 3 * engine::EMU_PER_PT);
    let width = engine::emu_to_pt(sized.width_emu);
    assert!((width - 100.0).abs() < 0.5, "{width}");
}

/// The same for a line in a text box.
#[test]
fn a_line_of_a_text_box_is_resized() {
    let mut e = crate::tests::test_engine_with_doc(DocumentTree::from_text("Body"));
    let text_box = Command::InsertTextBox {
        at: Some(bpos_top(0, 0)),
        width_emu: 200 * engine::EMU_PER_PT,
        height_emu: 100 * engine::EMU_PER_PT,
    };
    let _ = apply(&mut e, text_box);
    assert!(e.story_active(), "in the text box");
    let _ = apply(&mut e, Command::InsertHorizontalLine);
    let line = |e: &Engine| {
        let mut rects = e.image_geometry().expect("geometry");
        rects.retain(|r| !r.story.is_empty());
        assert_eq!(rects.len(), 1, "{rects:?}");
        rects.remove(0)
    };
    let before = line(&e);
    let resize = Command::ResizeImage {
        path: before.path.clone(),
        at: before.at,
        width_emu: 40 * engine::EMU_PER_PT,
        height_emu: 3 * engine::EMU_PER_PT,
        story: before.story.clone(),
    };
    let evt = apply(&mut e, resize);
    let sized = line(&e);
    assert_eq!(sized.height_emu, 3 * engine::EMU_PER_PT, "{evt:?}");
    let width = engine::emu_to_pt(sized.width_emu);
    assert!((width - 40.0).abs() < 0.5, "{width}");
}

/// Issue #1007 — what is inserted right behind a field stays behind it: a
/// field's result is replaced as a whole when it is updated or saved, and the
/// line or the note reference would go with it.
#[test]
fn an_object_behind_a_field_is_not_part_of_it() {
    let body = "<w:p><w:r><w:t xml:space=\"preserve\">Of </w:t></w:r>\
<w:fldSimple w:instr=\" DATE \\@ &quot;yyyy&quot; \"><w:r><w:t>1999</w:t></w:r></w:fldSimple></w:p>";
    let docx = format_docx::test_fixtures::docx_with_body(body);
    let end = bpos_top(0, "Of 1999".len() as u32);
    let note = Command::InsertFootnote {
        at: Some(end.clone()),
    };
    for insert in [Command::InsertHorizontalLine, note] {
        let mut e = open(&docx);
        let clock = Command::SetRenderDate {
            year: 2026,
            month: 12,
            day: 24,
            hour: None,
            minute: None,
            second: None,
            utc_offset: None,
        };
        let _ = apply(&mut e, clock);
        let select = Command::SetSelection {
            range: BridgeLogicalRange {
                start: end.clone(),
                end: end.clone(),
            },
            caret: end.clone(),
        };
        let _ = apply(&mut e, select);
        let _ = apply(&mut e, insert.clone());
        let _ = apply(&mut e, Command::ExitHeaderFooter);
        let _ = apply(&mut e, Command::UpdateFields);
        for doc in [e.undo.current().clone(), saved(&e)] {
            let engine::Block::Paragraph(p) = &doc.blocks[0] else {
                panic!("a paragraph");
            };
            assert_eq!(p.inline_objects.len(), 1, "{insert:?}: {p:?}");
            assert_eq!(p.fields.len(), 1);
            let (field, object) = (&p.fields[0], &p.inline_objects[0]);
            assert_eq!(field.end, object.at, "{insert:?}");
            assert_eq!(p.text, "Of 2026\u{FFFC}", "updated, and the object kept");
        }
    }
}
