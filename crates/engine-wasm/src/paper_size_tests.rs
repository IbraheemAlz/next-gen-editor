//! Issue #863 — Layout > Size from the command to the page and the file
//! (`SetPageSetup.paper`).

use super::*;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

/// Send `cmd`; it must be accepted.
fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd.clone()));
    assert!(!matches!(evt, Event::Error { .. }), "{cmd:?}: {evt:?}");
    evt
}

/// Three paragraphs on Letter paper, at scale 1 (1 layout unit = 1 pt).
fn letter_engine() -> Engine {
    let mut e = assemble_engine(None, None);
    let latin = LoadedFont::parse(
        "test-latin".to_string(),
        include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec(),
    )
    .expect("parse LiberationSans");
    e.fonts.insert("test-latin".to_string(), Arc::new(latin));
    e.layout_cfg = Some(RenderConfig {
        font_id: "test-latin".to_string(),
        base_direction: ShapingDirection::Ltr,
        px_size: 16.0,
        line_height: 26.0,
        alignment: Alignment::Start,
        scale: 1.0,
        base_scale: 1.0,
        zoom: 1.0,
    });
    let mut doc = DocumentTree::from_text(&"a line that wraps on every paper ".repeat(20));
    doc.body_section.geometry = engine::PageGeometry::letter();
    e.undo = UndoStack::new(doc, 100);
    e.selection = Some(SelectionState {
        anchor: bpos_top(0, 0),
        caret: bpos_top(0, 0),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
    e
}

fn on(width_pt: f32, height_pt: f32) -> Command {
    Command::SetPageSetup {
        at: None,
        apply_to: Default::default(),
        orientation: None,
        direction: None,
        margins: None,
        mirror_margins: None,
        paper: Some(bridge::PaperSize {
            width_pt,
            height_pt,
        }),
        vertical_alignment: None,
    }
}

/// The page as it is laid out, as the section reads back, and how far its
/// lines reach.
fn page(e: &mut Engine) -> ((f32, f32), (f32, f32), f32) {
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    let read = match e.selection_changed() {
        Event::SelectionChanged {
            section_geometry: Some(g),
            ..
        } => (g.width_pt, g.height_pt),
        other => panic!("no section geometry in {other:?}"),
    };
    let LayoutBlock::Paragraph(p) = &pages[0].blocks[0] else {
        panic!("a paragraph");
    };
    let widest = p.lines.iter().map(|l| l.width).fold(0.0, f32::max);
    ((pages[0].size.width, pages[0].size.height), read, widest)
}

/// The pages are the new sheet at once, the lines fill it, and one Undo takes
/// it back; the sheet it has already takes no step.
#[test]
fn a_new_paper_is_one_step_and_the_pages_follow() {
    let mut e = letter_engine();
    let before = page(&mut e);
    let depth = e.undo.depth();
    apply(&mut e, on(612.0, 792.0));
    assert_eq!(e.undo.depth(), depth, "Letter on Letter is no step");

    apply(&mut e, on(841.9, 1190.55));
    assert_eq!(e.undo.depth(), depth + 1);
    let (laid, read, widest) = page(&mut e);
    assert_eq!(laid, (841.9, 1190.55));
    assert_eq!(read, (841.9, 1190.55));
    assert!(widest > before.2 + 100.0, "{widest} after {}", before.2);

    apply(&mut e, Command::Undo);
    assert_eq!(page(&mut e), before);
}

/// The section's `<w:pgSz>` as a save writes it.
fn saved_page_size(e: &mut Engine) -> String {
    use std::io::Read;
    let bytes = match apply(e, Command::SaveDocx) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("not saved: {other:?}"),
    };
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut xml = String::new();
    zip.by_name("word/document.xml")
        .expect("document.xml")
        .read_to_string(&mut xml)
        .expect("utf-8");
    let at = xml.find("<w:pgSz").expect("a page size");
    let len = xml[at..].find("/>").expect("closed") + 2;
    xml[at..at + len].to_string()
}

/// `<w:pgSz>` says the new sides and how they lie; the printer's code of the
/// old sheet (`w:code`) goes and comes back with it.
#[test]
fn the_file_says_the_new_paper() {
    const LETTER: &str = r#"<w:pgSz w:w="12240" w:h="15840" w:code="1"/>"#;
    let xml = format_docx::test_fixtures::document_xml_with_body("<w:p/>")
        .replace("<w:sectPr/>", &format!("<w:sectPr>{LETTER}</w:sectPr>"));
    let mut e = letter_engine();
    let bytes = format_docx::test_fixtures::package_with_document_xml(&xml, &[]);
    apply(&mut e, Command::LoadDocx { bytes });
    assert_eq!(saved_page_size(&mut e), LETTER);

    apply(&mut e, on(595.3, 841.9));
    assert_eq!(
        saved_page_size(&mut e),
        r#"<w:pgSz w:w="11906" w:h="16838"/>"#
    );
    apply(
        &mut e,
        Command::SetPageOrientation {
            at: None,
            orientation: BridgePageOrientation::Landscape,
        },
    );
    apply(&mut e, on(612.0, 792.0));
    assert_eq!(
        saved_page_size(&mut e),
        r#"<w:pgSz w:w="15840" w:h="12240" w:orient="landscape" w:code="1"/>"#
    );
}

/// A sheet past Word's 22 in, or too small to hold anything, names its side;
/// one the margins cover says so. Nothing changes.
#[test]
fn an_impossible_paper_is_refused() {
    let mut e = letter_engine();
    let (before, depth) = (page(&mut e), e.undo.depth());
    for (paper, says) in [
        (on(1585.0, 700.0), "SetPageSetup: paper.width_pt 1585 "),
        (on(700.0, 7.0), "SetPageSetup: paper.height_pt 7 "),
        (on(f32::NAN, 700.0), "SetPageSetup"),
        (on(150.0, 700.0), "SetPageSetup: left_pt + right_pt "),
    ] {
        match block_on(e.apply(paper.clone())) {
            Event::Error { message, .. } => {
                assert!(message.starts_with(says), "{message}");
            }
            other => panic!("{paper:?} was taken: {other:?}"),
        }
        assert_eq!((page(&mut e), e.undo.depth()), (before, depth));
    }
}

/// [`letter_engine`] with 2,000 lines more, of which it lays out the first
/// pages.
fn long_engine() -> Engine {
    let mut e = letter_engine();
    let mut doc = e.undo.current().clone();
    for i in 0..2_000 {
        let text = format!("line {i}");
        doc.blocks
            .push_back(engine::Block::Paragraph(engine::Paragraph {
                text,
                ..Default::default()
            }));
    }
    e.undo = UndoStack::new(doc, 100);
    e.lazy_layout.min_target_y = INITIAL_COLD_OPEN_BUDGET_PT;
    e
}

/// Issue #1332 — the same for the paper of the selected text alone: it begins
/// on a page of its own, and its last line is some small pages further down.
#[test]
fn the_end_of_the_text_that_gets_its_own_paper_is_found_again() {
    let mut e = long_engine();
    let (anchor, caret) = (bpos_top(200, 0), bpos_top(275, "line 272".len() as u32));
    e.selection = Some(SelectionState {
        anchor,
        caret: caret.clone(),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
    e.lazy_nav_reach_pos(&caret).expect("laid out to the caret");
    let mut own = on(300.0, 300.0);
    if let Command::SetPageSetup { apply_to, .. } = &mut own {
        *apply_to = bridge::PageSetupScope::SelectedText;
    }
    let Event::SelectionChanged { caret: told, .. } = apply(&mut e, own) else {
        panic!("a selection");
    };
    let caret = e.selection.as_ref().expect("a selection").caret.clone();
    let geom = e.document_geometry().expect("lines");
    let line = caret_line(&geom, &caret, LineHint::Following);
    let line = line.expect("the caret's page is laid out");
    assert!(
        (line.y_top..line.y_top + line.height).contains(&told.y),
        "{} is not on the line at {}",
        told.y,
        line.y_top
    );
    let laid = e.layout_snapshot.borrow();
    assert!(!laid.as_ref().expect("a layout").info.is_full_layout);
}

/// Issue #1332 — other paper takes the line one works at below the pages laid
/// out so far: they reach down to it again, and the answer says where it
/// stands. An end nobody has gone to (Select All) lays out nothing.
#[test]
fn the_line_one_works_at_is_found_again_on_other_paper() {
    let mut e = long_engine();
    let put = |e: &mut Engine, block: u32| {
        let caret = bpos_top(block, 3);
        e.selection = Some(SelectionState {
            anchor: caret.clone(),
            caret: caret.clone(),
            ideal_x: None,
            kind: SelectionKind::Linear,
        });
        caret
    };
    let turned = |orientation| Command::SetPageOrientation {
        at: None,
        orientation,
    };
    let caret = put(&mut e, 275);
    e.lazy_nav_reach_pos(&caret).expect("laid out to the caret");
    for cmd in [
        on(419.5, 595.3),
        turned(BridgePageOrientation::Landscape),
        turned(BridgePageOrientation::Portrait),
        on(300.0, 300.0),
    ] {
        let Event::SelectionChanged { caret: told, .. } = apply(&mut e, cmd.clone()) else {
            panic!("{cmd:?}");
        };
        let geom = e.document_geometry().expect("lines");
        let line = caret_line(&geom, &caret, LineHint::Following);
        let line = line.unwrap_or_else(|| panic!("{cmd:?}: the caret's page is not laid out"));
        assert!(
            (line.y_top..line.y_top + line.height).contains(&told.y),
            "{cmd:?}: {} is not on the line at {}",
            told.y,
            line.y_top
        );
    }
    apply(&mut e, Command::SelectAll);
    apply(&mut e, on(612.0, 792.0));
    let laid = e.layout_snapshot.borrow();
    assert!(!laid.as_ref().expect("a layout").info.is_full_layout);
}
