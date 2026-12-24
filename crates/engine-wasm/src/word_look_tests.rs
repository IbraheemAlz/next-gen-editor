//! Issues #932 / #1016 — a document's look on the page and in the toolbar:
//! what a file says nothing about, and what a new document says.

use super::*;

#[path = "font_height_tests.rs"]
mod font_height;
#[path = "line_kinds_tests.rs"]
mod line_kinds;
#[path = "typography_tests.rs"]
mod typography;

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

/// The engine a document opens in: one point per pixel, and the config of
/// the test server (16 px) that must show nowhere.
fn engine_for(doc: DocumentTree) -> Engine {
    let mut e = crate::tests::test_engine_with_doc(doc);
    e.layout_cfg.as_mut().expect("a config").scale = 1.0;
    caret(&mut e, 0, 0);
    e
}

fn open(bytes: &[u8]) -> Engine {
    engine_for(format_docx::read_docx(bytes).expect("read").document)
}

fn range(from: (u32, u32), to: (u32, u32)) -> BridgeLogicalRange {
    BridgeLogicalRange {
        start: bpos_top(from.0, from.1),
        end: bpos_top(to.0, to.1),
    }
}

fn caret(e: &mut Engine, block: u32, offset: u32) -> Event {
    let set = Command::SetSelection {
        range: range((block, offset), (block, offset)),
        caret: bpos_top(block, offset),
    };
    apply(e, set)
}

/// Type the paragraphs `texts` at the caret, Enter between them.
fn type_paragraphs(e: &mut Engine, texts: &[&str]) {
    for (i, text) in texts.iter().enumerate() {
        if i > 0 {
            apply(e, Command::SplitParagraph { at: None });
        }
        let text = (*text).to_owned();
        apply(e, Command::InsertText { at: None, text });
    }
}

fn list(e: &mut Engine, from: (u32, u32), to: (u32, u32), kind: bridge::ListKind) {
    let range = range(from, to);
    apply(
        e,
        Command::ToggleList {
            range: Some(range),
            kind,
        },
    );
}

/// How far each line of the first page stands under the one before it, in
/// points (the first: under the top margin), and the size of its first glyph.
fn lines(e: &Engine) -> Vec<(f32, f32)> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    let mut at = 0.0;
    let mut out = Vec::new();
    for block in &pages[0].blocks {
        let LayoutBlock::Paragraph(p) = block else {
            continue;
        };
        for l in &p.lines {
            let baseline = p.origin.y + l.origin.y + l.baseline;
            let size = l.runs.first().map_or(0.0, |r| r.attrs.px_size);
            out.push((((baseline - at) * 100.0).round() / 100.0, size));
            at = baseline;
        }
    }
    out
}

fn saved(e: &Engine) -> Vec<u8> {
    match e.save_docx_bytes("SaveDocx") {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("saved, got {other:?}"),
    }
}

/// What the toolbar shows at the caret: the font's name and the size.
fn shown(evt: &Event) -> (String, f32) {
    let Event::SelectionChanged {
        attrs_at_caret,
        resolved_font_latin,
        ..
    } = evt
    else {
        panic!("a selection, got {evt:?}");
    };
    (resolved_font_latin.clone(), attrs_at_caret.font_size)
}

/// Liberation Sans' own line at 1 pt ([`LoadedFont::line_metrics`]).
const LINE: f32 = 1.149_414;

fn near(got: f32, want: f32) -> bool {
    (got - want).abs() < 0.02
}

/// Word's page for a file whose styles part names no size (Times New Roman,
/// 10 pt, single, no gap), for one that names a font only, and for one
/// without a styles part (12 pt, 278/240, 8 pt after); the toolbar says so.
#[test]
fn a_file_that_says_no_size_looks_and_reads_as_in_word() {
    use format_docx::test_fixtures::{docx_with_body, docx_with_styles};
    let body = "<w:p><w:r><w:t>one</w:t></w:r></w:p><w:p><w:r><w:t>two</w:t></w:r></w:p>";
    let font = r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Verdana" w:hAnsi="Verdana"/></w:rPr></w:rPrDefault></w:docDefaults>"#;
    for (bytes, name, size, step) in [
        (
            docx_with_styles(body, ""),
            "Times New Roman",
            10.0,
            10.0 * LINE,
        ),
        /* Verdana's own line, whoever draws it (#1288). */
        (
            docx_with_styles(body, font),
            "Verdana",
            10.0,
            10.0 * 2489.0 / 2048.0,
        ),
        (
            docx_with_body(body),
            "Calibri",
            12.0,
            12.0 * LINE * 278.0 / 240.0 + 8.0,
        ),
    ] {
        let mut e = open(&bytes);
        let at = lines(&e);
        assert!(near(at[1].0, step), "{name}: {at:?}, want {step}");
        assert_eq!(at[1].1, size, "{name}");
        assert_eq!(
            shown(&caret(&mut e, 1, 1)),
            (name.to_owned(), size),
            "the toolbar"
        );
        /* Opened, not edited: the look is not written into the file. */
        let read = |docx: &[u8]| format_docx::read_docx(docx).expect("read");
        assert!(
            read(&saved(&e)).other_entries == read(&bytes).other_entries,
            "{name}"
        );
    }
}

/// A new document, typed into: Word's distances on the page, its size and
/// font in the toolbar, and the saved file read back looks the same.
#[test]
fn a_new_document_looks_the_same_after_a_save() {
    let mut e = engine_for(DocumentTree::new_document());
    type_paragraphs(&mut e, &["one", "two"]);
    let pitch = 12.0 * LINE * 278.0 / 240.0;
    let at = lines(&e);
    assert!(near(at[1].0, pitch + 8.0), "{at:?}");
    assert_eq!(shown(&caret(&mut e, 0, 1)), ("Arial".to_owned(), 12.0));

    let saved = saved(&e);
    let mut again = open(&saved);
    assert_eq!(lines(&again), at);
    assert_eq!(shown(&caret(&mut again, 0, 1)), ("Arial".to_owned(), 12.0));
}

/// The items of a list stand close, and the list keeps the document's gap
/// around it (Word's "List Paragraph").
#[test]
fn items_of_a_new_documents_list_stand_close() {
    let mut e = engine_for(DocumentTree::new_document());
    type_paragraphs(&mut e, &["before", "one", "two", "after"]);
    list(&mut e, (1, 0), (2, 3), bridge::ListKind::Bullet);
    let pitch = 12.0 * LINE * 278.0 / 240.0;
    let at = lines(&e);
    for (line, gap) in [(1, 8.0), (2, 0.0), (3, 8.0)] {
        assert!(near(at[line].0, pitch + gap), "line {line}: {at:?}");
    }
    list(&mut e, (1, 0), (2, 3), bridge::ListKind::Off);
    assert!(lines(&e)[1..].iter().all(|l| near(l.0, pitch + 8.0)));
}

/// The list button on an EMPTY paragraph, then text and Enter: the same list.
#[test]
fn a_list_begun_on_an_empty_line_stands_close_too() {
    let mut e = engine_for(DocumentTree::new_document());
    type_paragraphs(&mut e, &["before", ""]);
    list(&mut e, (1, 0), (1, 0), bridge::ListKind::Bullet);
    type_paragraphs(&mut e, &["one", "two", ""]);
    let doc = e.undo.current();
    for i in 1..4 {
        let p = doc.nth_paragraph(i).unwrap();
        assert_eq!(p.style_id.as_deref(), Some("ListParagraph"), "{i}");
        assert_eq!(p.props.contextual_spacing, Some(true), "{i}");
    }
    let pitch = 12.0 * LINE * 278.0 / 240.0;
    let at = lines(&e);
    assert!(near(at[2].0, pitch), "{at:?}");
    /* Enter in the empty item ends the list and the style. */
    apply(&mut e, Command::SplitParagraph { at: None });
    let last = e.undo.current().nth_paragraph(3).unwrap().clone();
    assert!(last.list_item.is_none());
    assert_eq!(last.style_id, None);
}
