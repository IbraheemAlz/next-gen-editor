//! Issue #860 — the commands behind the Page Color and Watermark menus and
//! the Horizontal Line button, through the real dispatcher: one undo step
//! each, no step for a choice that is already there, the read-back the menus
//! show, and what the saved package holds. `fuzz-native`.

use super::*;
use bridge::{BridgePageMarks, BridgeWatermark, Color, HeaderFooterArea};

fn open(bytes: &[u8]) -> Engine {
    let mut e = Engine::new_headless(DocumentTree::from_text(""));
    let evt = e.apply_sync(Command::OpenDocument {
        bytes: bytes.to_vec(),
        format: bridge::DocFormat::Docx,
        name: None,
        limits: None,
        defaults: None,
        password: None,
    });
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    e
}

fn two_sections() -> Engine {
    open(&format_docx::test_fixtures::page_marks_docx())
}

fn run(e: &mut Engine, cmd: Command) -> Option<BridgePageMarks> {
    match e.apply_sync(cmd) {
        /* A headless engine has no canvas to answer the geometry with. */
        Event::Error { .. } | Event::SelectionChanged { .. } => {}
        other => panic!("{other:?}"),
    }
    e.page_marks_state()
}

const RED: Color = Color {
    r: 0xC0,
    g: 0,
    b: 0,
    a: 255,
};

fn watermark(text: &str) -> BridgeWatermark {
    BridgeWatermark {
        text: text.into(),
        font: Some("Calibri".into()),
        color: RED,
        semitransparent: true,
        diagonal: true,
    }
}

/// The header parts and the settings of the saved package.
fn saved(e: &Engine) -> DocumentTree {
    let bytes = format_docx::save_docx(e.undo.current()).expect("save");
    format_docx::read_docx(&bytes).expect("reopen").document
}

fn header_marks(doc: &DocumentTree) -> Vec<(String, String)> {
    let mut out: Vec<_> = doc
        .headers
        .iter()
        .map(|(rid, blocks)| {
            let text = blocks
                .iter()
                .filter_map(|b| match b {
                    engine::Block::Paragraph(p) => Some(p.text.replace('\u{FFFC}', "")),
                    _ => None,
                })
                .collect::<String>();
            let mark = engine::watermark::watermark_of(blocks).map(|w| w.text.clone());
            (rid.clone(), format!("{text}|{}", mark.unwrap_or_default()))
        })
        .collect();
    out.sort();
    out
}

#[test]
fn the_page_colour_is_one_undo_step_and_saved() {
    let mut e = two_sections();
    let depth = e.undo_depth();
    let marks = run(&mut e, Command::SetPageColor { color: Some(RED) }).expect("marks");
    let c = marks.color.expect("a colour");
    assert_eq!((c.r, c.g, c.b), (0xC0, 0, 0));
    assert_eq!(e.undo_depth(), depth + 1);
    /* The same colour again is no step. */
    run(&mut e, Command::SetPageColor { color: Some(RED) });
    assert_eq!(e.undo_depth(), depth + 1);
    assert_eq!(saved(&e).settings.shown_page_color(), Some([0xC0, 0, 0]));
    /* No Color: neither shown nor kept. */
    let marks = run(&mut e, Command::SetPageColor { color: None });
    assert!(marks.is_none_or(|m| m.color.is_none()));
    assert_eq!(saved(&e).settings.shown_page_color(), None);
    let _ = e.apply_sync(Command::Undo);
    assert_eq!(
        e.page_marks_state().and_then(|m| m.color).map(|c| c.r),
        Some(0xC0)
    );
}

#[test]
fn a_watermark_replaces_the_old_one_in_every_header() {
    let mut e = two_sections();
    let before = header_marks(e.undo.current());
    assert_eq!(before.len(), 3, "{before:?}");
    let depth = e.undo_depth();
    let set = Command::SetWatermark {
        watermark: Some(watermark("سري")),
    };
    let marks = run(&mut e, set.clone()).expect("marks");
    let w = marks.watermark.expect("a watermark");
    assert_eq!(w.text, "سري");
    assert!(w.semitransparent && w.diagonal);
    assert_eq!((w.color.r, w.color.g, w.color.b), (0xC0, 0, 0));
    assert_eq!(e.undo_depth(), depth + 1);
    run(&mut e, set);
    assert_eq!(e.undo_depth(), depth + 1, "the same one is no step");

    /* Every header kept its text and has the new one, once. */
    for doc in [e.undo.current().clone(), saved(&e)] {
        let after = header_marks(&doc);
        assert_eq!(after.len(), 3, "{after:?}");
        for ((_, was), (_, is)) in before.iter().zip(&after) {
            let text = was.split('|').next().unwrap_or_default();
            assert_eq!(is, &format!("{text}|سري"));
        }
    }

    let marks = run(&mut e, Command::SetWatermark { watermark: None });
    assert!(marks.is_none_or(|m| m.watermark.is_none()));
    assert!(saved(&e).watermark().is_none());
    let _ = e.apply_sync(Command::Undo);
    let _ = e.apply_sync(Command::Undo);
    assert_eq!(header_marks(e.undo.current()), before);
}

/// A document without any header gets one for the watermark, and Remove
/// leaves an empty header.
#[test]
fn a_document_without_headers_gets_one() {
    let mut e = Engine::new_headless(DocumentTree::from_text("Body"));
    let mark = BridgeWatermark {
        diagonal: false,
        semitransparent: false,
        ..watermark("DRAFT")
    };
    let marks = run(
        &mut e,
        Command::SetWatermark {
            watermark: Some(mark),
        },
    )
    .expect("marks");
    let w = marks.watermark.expect("a watermark");
    assert!(!w.semitransparent && !w.diagonal);
    let doc = saved(&e);
    let marks: Vec<_> = header_marks(&doc).into_iter().map(|(_, m)| m).collect();
    assert_eq!(marks, ["|DRAFT"; 3], "default, first and even");
    let w = doc.watermark().expect("saved");
    assert_eq!((w.text.as_str(), w.rotation, w.color[3]), ("DRAFT", 0, 255));
    assert!(w.width_emu > 0 && w.height_emu > 0);
}

/// A watermark of nothing is refused, and nothing changes.
#[test]
fn an_empty_watermark_is_refused() {
    let mut e = two_sections();
    let depth = e.undo_depth();
    let evt = e.apply_sync(Command::SetWatermark {
        watermark: Some(watermark("  ")),
    });
    assert!(
        matches!(
            evt,
            Event::Error {
                kind: Some(bridge::ErrorKind::InvalidArgument),
                ..
            }
        ),
        "{evt:?}"
    );
    assert_eq!(e.undo_depth(), depth);
}

/// The line replaces the selection, stands where the caret was, and the
/// caret stands after it.
#[test]
fn a_line_goes_in_at_the_caret() {
    let mut e = Engine::new_headless(DocumentTree::from_text("Before after"));
    let select = |a: u32, b: u32| Command::SetSelection {
        range: BridgeLogicalRange {
            start: bpos_top(0, a),
            end: bpos_top(0, b),
        },
        caret: bpos_top(0, b),
    };
    let _ = e.apply_sync(select(6, 7));
    let depth = e.undo_depth();
    let _ = e.apply_sync(Command::InsertHorizontalLine);
    assert_eq!(e.undo_depth(), depth + 1);
    let text = |e: &Engine| match e.undo.current().blocks.front() {
        Some(engine::Block::Paragraph(p)) => p.text.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(text(&e), "Before\u{FFFC}after");
    let caret = e.selection.as_ref().expect("a caret").caret.offset;
    assert_eq!(caret, 9);
    let doc = saved(&e);
    let Some(engine::Block::Paragraph(p)) = doc.blocks.front() else {
        panic!("a paragraph");
    };
    assert_eq!(p.text, "Before\u{FFFC}after");
    let engine::InlineKind::HorizontalLine(l) = &p.inline_objects[0].kind else {
        panic!("a horizontal line: {:?}", p.inline_objects);
    };
    assert_eq!(*l, engine::horizontal_line::HorizontalLine::default());
    /* Backspace takes it. */
    let _ = e.apply_sync(Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    });
    assert_eq!(text(&e), "Beforeafter");
    let _ = e.apply_sync(Command::Undo);
    let _ = e.apply_sync(Command::Undo);
    assert_eq!(text(&e), "Before after");
}

fn header_text(e: &Engine) -> String {
    let doc = e.undo.current();
    let refs = engine::resolve_hf_inheritance(&doc.effective_sections());
    let rid = refs[0].0.default.as_deref().expect("a header");
    match &doc.headers[rid][0] {
        engine::Block::Paragraph(p) => p.text.replace('\u{FFFC}', ""),
        other => panic!("{other:?}"),
    }
}

/// A watermark set while the header is being edited: the header keeps its
/// text, stays the active story, and what is typed next goes into it.
#[test]
fn a_watermark_is_set_while_the_header_is_edited() {
    let mut e = crate::tests::test_engine_with_doc(DocumentTree::from_text("Body"));
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    };
    let _ = e.apply_sync(enter);
    let typed = |t: &str| Command::InsertText {
        at: None,
        text: t.into(),
    };
    let _ = e.apply_sync(typed("Head"));
    assert_eq!(header_text(&e), "Head");
    let marks = run(
        &mut e,
        Command::SetWatermark {
            watermark: Some(watermark("DRAFT")),
        },
    )
    .expect("marks");
    assert_eq!(marks.watermark.expect("a watermark").text, "DRAFT");
    assert!(e.story_active(), "still in the header");
    let _ = e.apply_sync(typed("X"));
    assert!(e.story_active());
    let text = header_text(&e);
    assert!(text.contains("Head") && text.contains('X'), "{text}");
    let _ = e.apply_sync(Command::ExitHeaderFooter);
    let doc = saved(&e);
    assert_eq!(doc.watermark().map(|w| w.text.as_str()), Some("DRAFT"));
    let engine::Block::Paragraph(body) = &doc.blocks[0] else {
        panic!("a paragraph");
    };
    assert_eq!(body.text, "Body");
}

/// Review mode records an inserted line as an insertion; the page colour and
/// the watermark are no tracked changes, as in Word.
#[test]
fn review_mode_records_the_line_only() {
    let mut e = Engine::new_headless(DocumentTree::from_text("Text"));
    let _ = e.apply_sync(Command::ToggleTrackChanges { enabled: true });
    let _ = e.apply_sync(Command::SetPageColor { color: Some(RED) });
    let _ = e.apply_sync(Command::SetWatermark {
        watermark: Some(watermark("DRAFT")),
    });
    let revisions = |e: &Engine| {
        let bytes = format_docx::save_docx(e.undo.current()).expect("save");
        let doc = format_docx::read_docx(&bytes).expect("reopen").document;
        let engine::Block::Paragraph(p) = &doc.blocks[0] else {
            panic!("a paragraph");
        };
        (p.text.clone(), p.revisions.len())
    };
    assert_eq!(revisions(&e), ("Text".to_string(), 0));
    let _ = e.apply_sync(Command::SetSelection {
        range: BridgeLogicalRange {
            start: bpos_top(0, 4),
            end: bpos_top(0, 4),
        },
        caret: bpos_top(0, 4),
    });
    let _ = e.apply_sync(Command::InsertHorizontalLine);
    assert_eq!(revisions(&e), ("Text\u{FFFC}".to_string(), 1));
    let _ = e.apply_sync(Command::RejectAllRevisions);
    assert_eq!(revisions(&e), ("Text".to_string(), 0));
}

/// A read-only document refuses all three.
#[test]
fn a_protected_document_refuses_page_marks() {
    let mut doc = DocumentTree::from_text("Text");
    doc.settings.protection = Some(engine::DocumentProtection {
        edit: Some(engine::ProtectionEdit::ReadOnly),
        enforcement: true,
        ..Default::default()
    });
    let mut e = Engine::new_headless(doc);
    let depth = e.undo_depth();
    for cmd in [
        Command::SetPageColor { color: Some(RED) },
        Command::SetWatermark {
            watermark: Some(watermark("DRAFT")),
        },
        Command::InsertHorizontalLine,
    ] {
        let evt = e.apply_sync(cmd);
        assert!(
            matches!(
                evt,
                Event::Error {
                    kind: Some(bridge::ErrorKind::Protected),
                    ..
                }
            ),
            "{evt:?}"
        );
    }
    assert_eq!(e.undo_depth(), depth);
    assert!(e.page_marks_state().is_none());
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

    let marks = run(&mut e, Command::SetWatermark { watermark: None });
    assert!(marks.is_none_or(|m| !m.picture_watermark));
    assert_eq!(pictures(&saved(&e)), 0);
    assert_eq!(header_text(&e), "Header text");
    let _ = e.apply_sync(Command::Undo);
    assert!(e.page_marks_state().is_some_and(|m| m.picture_watermark));

    let set = Command::SetWatermark {
        watermark: Some(watermark("DRAFT")),
    };
    let marks = run(&mut e, set).expect("marks");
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
        let _ = e.apply_sync(Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        });
        let _ = e.apply_sync(typed("Head"));
        let left = Command::MoveCaret {
            direction: bridge::MoveDirection::Left,
            extend: false,
        };
        let _ = e.apply_sync(left);
        let cfg = e.layout_cfg.clone();
        for mark in [Some("ONE"), Some("TWO TWO"), None] {
            if !layout {
                e.layout_cfg = None;
            }
            let _ = e.apply_sync(Command::SetWatermark {
                watermark: mark.map(watermark),
            });
            let _ = e.apply_sync(typed("x"));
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
    let _ = e.apply_sync(Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    });
    let _ = e.apply_sync(Command::InsertHorizontalLine);
    let _ = e.apply_sync(Command::SetWatermark {
        watermark: Some(watermark("DRAFT")),
    });
    let rects = e.image_geometry().expect("geometry");
    let [line] = rects.as_slice() else {
        panic!("the line alone: {rects:?}");
    };
    let evt = e.apply_sync(Command::ResizeImage {
        path: line.path.clone(),
        at: line.at,
        width_emu: 100 * engine::EMU_PER_PT,
        height_emu: 3 * engine::EMU_PER_PT,
        story: line.story.clone(),
    });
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

/// Issue #1007 — what is inserted right behind a field stays behind it: a
/// field's result is replaced as a whole when it is updated or saved, and the
/// line or the note reference would go with it.
#[test]
fn an_object_behind_a_field_is_not_part_of_it() {
    let body = "<w:p><w:r><w:t xml:space=\"preserve\">Of </w:t></w:r>\
<w:fldSimple w:instr=\" DATE \\@ &quot;yyyy&quot; \"><w:r><w:t>1999</w:t></w:r></w:fldSimple></w:p>";
    let docx = format_docx::test_fixtures::docx_with_body(body);
    let end = bpos_top(0, "Of 1999".len() as u32);
    let note = Command::InsertFootnote { at: end.clone() };
    for insert in [Command::InsertHorizontalLine, note] {
        let mut e = open(&docx);
        let _ = e.apply_sync(Command::SetSelection {
            range: BridgeLogicalRange {
                start: end.clone(),
                end: end.clone(),
            },
            caret: end.clone(),
        });
        let _ = e.apply_sync(insert.clone());
        let _ = e.apply_sync(Command::ExitHeaderFooter);
        let _ = e.apply_sync(Command::UpdateFields);
        for doc in [e.undo.current().clone(), saved(&e)] {
            let engine::Block::Paragraph(p) = &doc.blocks[0] else {
                panic!("a paragraph");
            };
            assert_eq!(p.inline_objects.len(), 1, "{insert:?}: {p:?}");
            assert_eq!(p.fields.len(), 1);
            let (field, object) = (&p.fields[0], &p.inline_objects[0]);
            assert_eq!(field.end, object.at, "{insert:?}");
            assert_eq!(p.text.chars().last(), Some('\u{FFFC}'));
        }
    }
}
