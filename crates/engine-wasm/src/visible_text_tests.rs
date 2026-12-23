//! Issues #861 / #790 / #763 — every character a user types or opens is
//! visible, driven through real `Command`s on a laid-out engine: what the
//! page paints, and that the stored text, the caret, Backspace, the
//! clipboard, the accessibility mirror and a saved file keep the character
//! itself. The composer's own rules are pinned in
//! `layout::glyph_fallback`'s tests.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use render::scene::DisplayCmd;

/// An emoji family: one grapheme cluster, 18 bytes.
const FAMILY: &str = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn type_text(e: &mut Engine, text: &str) {
    ok(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    );
}

fn engine_typed(text: &str) -> Engine {
    let mut e = engine_with(DocumentTree::from_text(""));
    type_text(&mut e, text);
    e
}

fn body_text(e: &Engine) -> String {
    e.undo.current().nth_paragraph(0).unwrap().text.clone()
}

fn caret(e: &Engine) -> u32 {
    let s = e.selection.clone().expect("a selection");
    assert_eq!(s.anchor, s.caret, "a collapsed caret");
    s.caret.offset
}

/// Every glyph the page's display list paints: `(font id, glyph id)`.
fn painted(e: &Engine) -> Vec<(String, u16)> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    render::scene::build_document_scene(&pages, 0.0)
        .cmds
        .iter()
        .filter_map(|c| match c {
            DisplayCmd::DrawGlyphRun(run) => Some(
                run.glyphs
                    .iter()
                    .map(|g| (run.font.clone(), g.glyph_id))
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .flatten()
        .collect()
}

fn glyph_of(e: &Engine, face: &str, ch: char) -> u16 {
    e.fonts
        .get(face)
        .and_then(|f| f.glyph_id(ch))
        .unwrap_or_else(|| panic!("{ch:?} has no glyph in {face}"))
}

/// Acceptance (#861 item 1): with the shipped Latin face alone, a check
/// mark, a Han and a Thai letter and an emoji family each paint ONE visible
/// box — and the document, the clipboard, the a11y mirror and a saved and
/// re-opened file hold what was typed.
#[test]
fn text_no_face_draws_paints_a_box_and_keeps_its_characters() {
    let text = format!("ok \u{2714} \u{4E2D} \u{0E01} {FAMILY} end");
    let mut e = engine_typed(&text);
    let boxed = (
        "test-latin".to_string(),
        glyph_of(&e, "test-latin", engine::run_content::UNKNOWN_SYMBOL),
    );
    let drawn = painted(&e);
    assert_eq!(drawn.iter().filter(|g| **g == boxed).count(), 4);
    assert!(drawn.iter().all(|(_, id)| *id != 0), "never `.notdef`");

    assert_eq!(body_text(&e), text);
    ok(&mut e, Command::SelectAll);
    let Event::ClipboardPayload { plain, html, .. } = ok(
        &mut e,
        Command::GetSelectionAsClipboard { include_docx: None },
    ) else {
        panic!("expected ClipboardPayload");
    };
    assert_eq!(plain, text);
    assert!(html.contains(FAMILY));
    let nodes = e.build_a11y_nodes();
    let A11yNode::Paragraph(p) = &nodes[0] else {
        panic!("{:?}", nodes[0]);
    };
    let read: String = p.runs.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(read, text);
    let saved = format_docx::save_docx(e.undo.current()).expect("save");
    let again = format_docx::read_docx(&saved).expect("re-read");
    assert_eq!(again.document.nth_paragraph(0).unwrap().text, text);
}

/// The caret passes a boxed sequence in one press each way, and one
/// Backspace removes it whole.
#[test]
fn a_boxed_sequence_is_one_caret_stop_and_one_backspace() {
    let mut e = engine_typed(&format!("a{FAMILY}b"));
    let end = 1 + FAMILY.len() as u32;
    let press = |e: &mut Engine, direction| {
        ok(
            e,
            Command::MoveCaret {
                direction,
                extend: false,
            },
        );
        caret(e)
    };
    assert_eq!(press(&mut e, MoveDirection::Left), end);
    assert_eq!(press(&mut e, MoveDirection::Left), 1);
    assert_eq!(press(&mut e, MoveDirection::Right), end);
    ok(
        &mut e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    );
    assert_eq!(body_text(&e), "ab");
}

/// A box never changes the line it stands in: the paragraph is as tall as
/// the same text without it.
#[test]
fn a_box_does_not_change_the_line_height() {
    let height = |text: &str| {
        let e = engine_typed(text);
        let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
        pages[0].blocks[0].size().height
    };
    assert_eq!(height("ok \u{2714} end"), height("ok end"));
    assert_eq!(height(FAMILY), height("x"));
}

/// The nominal path: a document whose text the loaded faces cover is laid
/// out exactly as before the stand-in existed (recorded with it switched
/// off). The 1000-paragraph Arabic / Latin fixture of the geometry pins in
/// `lib.rs`, here with the shell's Arabic face; those pins have no Arabic
/// face and so moved with #861.
#[test]
fn covered_text_does_not_move() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/long_single_section.docx"
    );
    let bytes = std::fs::read(path).expect("fixture");
    let mut e = engine_with(format_docx::read_docx(&bytes).expect("read").document);
    let amiri = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf").to_vec();
    let amiri = LoadedFont::parse("amiri".into(), amiri).expect("parse");
    e.fonts.insert("amiri".into(), Arc::new(amiri));
    let (pages, _, _, _) = e.build_pages(2.0, false, None).expect("layout");
    assert_eq!(pages.len(), 84);
    let fp = layout::geometry_fingerprint(&pages);
    assert_eq!(fp, 0xa06e_eb27_eff7_7559, "{fp:#x}");
}
