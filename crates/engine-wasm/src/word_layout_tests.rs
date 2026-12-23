//! Small layout facts measured in Word's own page rendering (24 December
//! 2026), end to end from a `.docx`: what justification stretches and what a
//! soft break does to its line (issue #603).

use super::*;
use format_docx::test_fixtures::settings_docx;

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

/// The document `bytes` opened in a native engine at scale 1 (one layout
/// unit is one point).
fn open(bytes: Vec<u8>) -> Engine {
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text(""));
    if let Some(cfg) = e.layout_cfg.as_mut() {
        cfg.scale = 1.0;
        cfg.base_scale = 1.0;
        cfg.zoom = 1.0;
    }
    apply(
        &mut e,
        Command::OpenDocument {
            bytes,
            format: DocFormat::Docx,
            name: Some("word.docx".into()),
            defaults: None,
            limits: None,
            password: None,
        },
    );
    e
}

/// Every part of a package, by name.
fn parts(package: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(package)).expect("zip");
    (0..zip.len())
        .map(|i| {
            let mut entry = zip.by_index(i).expect("entry");
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).expect("read");
            (entry.name().to_string(), bytes)
        })
        .collect()
}

/// Saving `e` without an edit gives every part of `source` back, byte for
/// byte.
fn assert_saves_unchanged(e: &mut Engine, source: &[u8]) {
    let evt = apply(
        e,
        Command::SaveDocument {
            format: DocFormat::Docx,
        },
    );
    let Event::DocumentSaved { bytes, .. } = evt else {
        panic!("save: {evt:?}");
    };
    assert!(parts(&bytes) == parts(source), "a save without an edit");
}

fn build(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

/// An A4 `<w:sectPr>` with 1-inch margins and `extra` children in front.
fn sect_pr(extra: &str) -> String {
    format!(
        "<w:sectPr>{extra}<w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>"
    )
}

const TEXT_WIDTH: f32 = (11906 - 2 * 1440) as f32 / 20.0;

fn near(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() < 0.05, "{what}: got {got}, want {want}");
}

/* ---------------- issue #603: justified lines ---------------- */

/// A justified paragraph whose first line Shift+Enter ends.
const SOFT_BROKEN: &str = "<w:p><w:pPr><w:jc w:val=\"both\"/></w:pPr>\
<w:r><w:t>one two three</w:t><w:br/><w:t>four five</w:t></w:r></w:p>";

fn first_line_width(e: &Engine) -> f32 {
    let pages = build(e);
    let p = pages[0].blocks[0].as_paragraph().expect("a paragraph");
    assert_eq!(p.lines.len(), 2);
    p.lines[0].width
}

/// Word fills the line; `<w:doNotExpandShiftReturn/>` keeps it as typed. The
/// switch is read, never written: a save without an edit gives the file back.
#[test]
fn a_soft_break_fills_a_justified_line_unless_the_document_says_no() {
    let word = settings_docx(SOFT_BROKEN, &sect_pr(""), "", "");
    let mut e = open(word.clone());
    near(first_line_width(&e), TEXT_WIDTH, "filled");
    assert_saves_unchanged(&mut e, &word);

    let compat = settings_docx(SOFT_BROKEN, &sect_pr(""), "", "<w:doNotExpandShiftReturn/>");
    let mut e = open(compat.clone());
    assert!(e.undo.current().settings.do_not_expand_shift_return);
    assert!(first_line_width(&e) < TEXT_WIDTH / 2.0, "as typed");
    assert_saves_unchanged(&mut e, &compat);
}

/// The switch is a layout input: the same paragraph under both settings
/// never shares a cached box.
#[test]
fn the_shift_return_switch_is_in_the_paragraph_key() {
    let e = open(settings_docx(SOFT_BROKEN, &sect_pr(""), "", ""));
    let cfg = e.layout_cfg.clone().expect("cfg");
    let doc = e.undo.current();
    let mut other = doc.clone();
    other.settings.do_not_expand_shift_return = true;
    let key = |doc: &DocumentTree| {
        let engine::Block::Paragraph(p) = &doc.blocks[0] else {
            panic!("a paragraph");
        };
        paragraph_cache_key::paragraph_layout_key(p, &cfg, 1.0, 300.0, StyleContext::of(doc))
    };
    assert_ne!(key(doc), key(&other));
}
