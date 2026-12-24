//! Issue #1190 — the data parts behind the content controls, on whole files:
//! what one typed is what Word shows when it opens the saved file.

use super::*;
use bridge::SaveNote;
use format_docx::test_fixtures::bound::{BOUND_TEXTS, bound_controls_docx};
use std::collections::HashMap;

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

/// An editor with a font and a page, `bytes` open in it.
fn open(bytes: Vec<u8>) -> Engine {
    let mut e = assemble_engine(None, None);
    let face = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
    let font = LoadedFont::parse("test-latin".to_string(), face).expect("parse test font");
    e.fonts.insert("test-latin".to_string(), Arc::new(font));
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
    let opened = apply(
        &mut e,
        Command::OpenDocument {
            bytes,
            format: DocFormat::Docx,
            name: Some("bound.docx".into()),
            defaults: None,
            limits: None,
            password: None,
        },
    );
    assert!(matches!(opened, Event::DocumentLoaded { .. }), "{opened:?}");
    e
}

/// The parts of `bytes` by name.
fn parts(bytes: &[u8]) -> HashMap<String, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a package");
    let mut out = HashMap::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).expect("an entry");
        let mut text = String::new();
        std::io::Read::read_to_string(&mut entry, &mut text).expect("utf-8");
        out.insert(entry.name().to_owned(), text);
    }
    out
}

fn save(e: &mut Engine) -> (HashMap<String, String>, Vec<SaveNote>) {
    match apply(e, Command::SaveDocx) {
        Event::DocumentSaved { bytes, notes, .. } => {
            format_docx::check_part_xml_well_formed(&bytes, "word/document.xml")
                .expect("well formed");
            (parts(&bytes), notes)
        }
        other => panic!("{other:?}"),
    }
}

fn undo_all(e: &mut Engine) {
    while e.undo.can_undo() {
        apply(e, Command::Undo);
    }
}

/// The save is `source`, part for part and byte for byte, with nothing to
/// tell about it.
fn assert_saves_as_it_was(e: &mut Engine, source: &[u8]) {
    let (saved, notes) = save(e);
    let source = parts(source);
    for (name, was) in &source {
        assert_eq!(saved.get(name), Some(was), "{name}");
    }
    assert_eq!((saved.len(), notes), (source.len(), vec![]));
}

/// The `<w:sdt>` with `id`, from its start to its first end tag.
fn control(xml: &str, id: u32) -> &str {
    let at = xml.find(&format!("<w:id w:val=\"{id}\"/>"));
    let at = at.expect("the control");
    let from = xml[..at].rfind("<w:sdt>").expect("its start");
    let to = at + xml[at..].find("</w:sdt>").expect("its end");
    &xml[from..to]
}

fn lines(e: &Engine) -> Vec<String> {
    let doc = e.undo.current();
    let mut lines = doc.blocks.iter().filter_map(engine::Block::as_paragraph);
    lines.by_ref().map(|p| p.text.to_string()).collect()
}

/// Type `text` into line `line` in front of byte `at`.
fn type_at(e: &mut Engine, line: u32, at: u32, text: &str) -> Event {
    let caret = bpos_top(line, at);
    let range = BridgeLogicalRange {
        start: caret.clone(),
        end: caret.clone(),
    };
    apply(e, Command::SetSelection { range, caret });
    apply(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    )
}

/// Put `text` in the place of bytes `from..to` of line `line`.
fn replace(e: &mut Engine, line: u32, from: u32, to: u32, text: &str) -> Event {
    let (start, end) = (bpos_top(line, from), bpos_top(line, to));
    let range = BridgeLogicalRange {
        start,
        end: end.clone(),
    };
    apply(e, Command::SetSelection { range, caret: end });
    apply(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    )
}

#[test]
fn a_file_with_bound_controls_reads_and_saves_as_it_is() {
    let source = bound_controls_docx();
    let mut e = open(source.clone());
    assert_eq!(lines(&e), BOUND_TEXTS);
    assert_saves_as_it_was(&mut e, &source);
}

#[test]
fn an_edited_control_whose_data_cannot_follow_loses_its_binding() {
    let mut e = open(bound_controls_docx());
    /* "Rich: Own words." and "Found: Second." */
    type_at(&mut e, 11, 9, "er");
    type_at(&mut e, 11, 11, "!");
    let (saved, notes) = save(&mut e);
    let rich = control(&saved["word/document.xml"], 112);
    assert!(rich.contains("Owner!"), "{rich}");
    assert!(!rich.contains("dataBinding"), "{rich}");
    assert_eq!(notes, [SaveNote::BindingsRemoved { count: 1 }]);
    type_at(&mut e, 12, 13, "!");
    let (saved, notes) = save(&mut e);
    assert!(!control(&saved["word/document.xml"], 113).contains("dataBinding"));
    assert_eq!(notes, [SaveNote::BindingsRemoved { count: 2 }]);
    /* Undo brings both back, and the note goes. */
    undo_all(&mut e);
    assert_saves_as_it_was(&mut e, &bound_controls_docx());
}

#[test]
fn typing_beside_a_bound_control_keeps_the_binding() {
    let mut e = open(bound_controls_docx());
    let line = BOUND_TEXTS[1].len() as u32;
    type_at(&mut e, 1, 0, "Our ");
    type_at(&mut e, 1, line + 4, " And more.");
    let (saved, notes) = save(&mut e);
    let company = control(&saved["word/document.xml"], 102);
    assert!(company.contains("<w:dataBinding"), "{company}");
    assert_eq!(notes, []);
}

/// The look of a control's words is no value.
#[test]
fn formatting_a_bound_control_keeps_the_binding() {
    let mut e = open(bound_controls_docx());
    let (start, end) = (bpos_top(1, 9), bpos_top(1, 13));
    let range = BridgeLogicalRange {
        start,
        end: end.clone(),
    };
    apply(&mut e, Command::SetSelection { range, caret: end });
    let bold = Command::ToggleFormatting {
        attr: bridge::FormattingToggle::Bold,
        underline_style: None,
    };
    apply(&mut e, bold);
    let (saved, notes) = save(&mut e);
    let company = control(&saved["word/document.xml"], 102);
    assert!(company.contains("<w:b/>") && company.contains("<w:dataBinding"));
    assert_eq!(notes, []);
}
