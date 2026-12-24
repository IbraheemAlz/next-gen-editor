//! Issue #1307 — a font file of the user's: what the shell learns of it, how it
//! goes again, and a PDF of a text in one that may not go along.

use crate::story_tab_tests::apply;
use crate::style_faces_tests::{drawn, editor, face, fonts, ok, open, run};
use crate::*;
use bridge::{ExportNoteKind, LoadedFace, PdfConformance};
use format_docx::test_fixtures::docx_with_body;
use text_pipeline::test_fonts::{patched, renamed, restyled, widened};

const SANS: &[u8] = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");

/// A font of the family "House": the letters of a shipped one, wider.
fn house() -> Vec<u8> {
    renamed(&widened(SANS, 1300), &[(0x409, "House")])
}

/// `house` with this `fsType`.
fn with_rights(fs_type: u16) -> Vec<u8> {
    patched(&house(), b"OS/2", 8, &fs_type.to_be_bytes())
}

fn load(e: &mut Engine, id: &str, bytes: Vec<u8>) -> Option<LoadedFace> {
    let id = id.to_string();
    match ok(e, Command::LoadFont { id, bytes }) {
        Event::FontLoaded { face, .. } => face,
        other => panic!("{other:?}"),
    }
}

/// An editor with a text in House and one in a font everybody has.
fn with_house_text() -> Engine {
    let text = run(&fonts("House"), "Hamburg ") + &run(&fonts("Liberation Sans"), "plain");
    let mut e = editor(DocumentTree::from_text(""));
    open(&mut e, docx_with_body(&format!("<w:p>{text}</w:p>")));
    e
}

#[test]
fn a_font_file_says_what_it_is_draws_its_text_and_goes_again() {
    let mut e = with_house_text();
    let plain = vec![face("liberation", false, false)];
    assert_eq!(drawn(&e), plain);
    let regular = load(&mut e, "own:1", house());
    let said = |bold, italic| {
        let family = "House".to_string();
        Some(LoadedFace {
            family,
            bold,
            italic,
        })
    };
    assert_eq!(regular, said(false, false));
    let bold_italic = restyled(&house(), 700, true);
    assert_eq!(load(&mut e, "own:2", bold_italic), said(true, true));
    let own = vec![face("own:1", false, false), plain[0].clone()];
    assert_eq!(drawn(&e), own);
    assert_eq!(load(&mut e, "own:1", Vec::new()), None);
    assert_eq!(load(&mut e, "own:2", Vec::new()), None);
    assert_eq!(drawn(&e), plain);

    let broken = Command::LoadFont {
        id: "own:3".into(),
        bytes: SANS[..4000].to_vec(),
    };
    let evt = apply(&mut e, broken);
    assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
    assert!(!e.fonts.contains_key("own:3"));
}

fn exported(e: &mut Engine) -> (Vec<u8>, Vec<bridge::ExportNote>) {
    let conformance = PdfConformance::A2u;
    let page_background = None;
    let export = Command::ExportPdf {
        conformance,
        page_background,
    };
    match ok(e, export) {
        Event::PdfExported { bytes, notes, .. } => (bytes, notes),
        other => panic!("{other:?}"),
    }
}

fn holds(pdf: &[u8], text: &str) -> bool {
    pdf.windows(text.len()).any(|w| w == text.as_bytes())
}

/// The page shows it, the file is written in the substitute and says so.
#[test]
fn a_font_that_may_not_travel_stays_out_of_the_pdf() {
    let mut e = with_house_text();
    load(&mut e, "own:1", with_rights(2));
    let shown = drawn(&e);
    assert_eq!(shown[0], face("own:1", false, false));
    let _ = e.missing_glyphs_event();
    let (pdf, notes) = exported(&mut e);
    assert!(!holds(&pdf, "House") && holds(&pdf, "liberation"));
    let [note] = &notes[..] else {
        panic!("{notes:?}");
    };
    assert_eq!(note.kind, ExportNoteKind::FontNotEmbeddable);
    assert_eq!(
        (note.count, &note.fonts[..]),
        (1, &["House".to_string()][..])
    );
    assert_eq!(drawn(&e), shown, "the page keeps it");
    assert!(e.missing_glyphs_event().is_none(), "and lacks nothing new");
}

/// "No subsetting": the whole font or none. An ordinary one goes in part.
#[test]
fn a_font_that_may_not_be_cut_goes_whole() {
    let subset = |pdf: &[u8]| holds(pdf, "+House");
    for (fs_type, cut) in [(0, true), (0x100, false)] {
        let mut e = with_house_text();
        load(&mut e, "own:1", with_rights(fs_type));
        let (pdf, notes) = exported(&mut e);
        assert!(notes.is_empty(), "{notes:?}");
        assert!(holds(&pdf, "House") && !holds(&pdf, "own:1"));
        assert_eq!(subset(&pdf), cut, "fsType {fs_type:#x}");
    }
}
