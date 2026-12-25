//! Issue #1329 — bold and italic text in a variable font takes the axes of the
//! font, whatever door the font came in by, on the page and in a PDF.

use crate::style_faces_tests::{drawn, editor, face, fonts, load, ok, open, run, type_text};
use crate::*;
use bridge::{FormattingToggle, PdfConformance};
use format_docx::test_fixtures::{docx_with_body, embedded_fonts_docx};
use text_pipeline::test_fonts::patched;

const CAIRO: &[u8] = include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf");

fn toggle(e: &mut Engine, attr: FormattingToggle) {
    let underline_style = None;
    ok(
        e,
        Command::ToggleFormatting {
            attr,
            underline_style,
        },
    );
}

fn ids(e: &Engine, start: &str) -> Vec<String> {
    let mut ids: Vec<String> = e.fonts.keys().cloned().collect();
    ids.retain(|id| id.starts_with(start));
    ids.sort_unstable();
    ids
}

/// The width of the first line on the page.
fn line(e: &Engine) -> f32 {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let LayoutBlock::Paragraph(p) = &pages[0].blocks[0] else {
        panic!("a paragraph");
    };
    let runs = p.lines[0].runs.iter();
    runs.flat_map(|run| &run.glyphs).map(|g| g.x_advance).sum()
}

fn in_cairo(text: &str) -> Engine {
    let mut e = editor(DocumentTree::from_text(""));
    load(&mut e, "cairo", "Cairo-Regular");
    let runs = run(&fonts("Cairo"), text);
    open(&mut e, docx_with_body(&format!("<w:p>{runs}</w:p>")));
    e
}

#[test]
fn bold_and_italic_come_from_the_axes_of_the_font() {
    for text in ["Hamburg", "السلام عليكم"] {
        let mut e = in_cairo(text);
        assert_eq!(drawn(&e), [face("cairo", false, false)], "{text}");
        let plain = line(&e);
        ok(&mut e, Command::SelectAll);
        toggle(&mut e, FormattingToggle::Bold);
        assert_eq!(drawn(&e), [face("cairo:bold", false, false)], "{text}");
        let bold = line(&e);
        /* HarfBuzz: 3928 and 4012 units, 5231 and 5764 of 1000 to the em. */
        assert!(bold > plain * 1.02, "{text}: {plain} {bold}");
        toggle(&mut e, FormattingToggle::Italic);
        let both = [face("cairo:bold-italic", false, false)];
        assert_eq!(drawn(&e), both, "{text}");
        toggle(&mut e, FormattingToggle::Bold);
        assert_eq!(drawn(&e), [face("cairo:italic", false, false)], "{text}");
        /* No file of a style is asked for (the paragraph mark's own font has
        one). */
        if let Some(Event::MissingGlyphs { styles, .. }) = e.missing_glyphs_event() {
            assert!(styles.iter().all(|s| s.font_id != "cairo"), "{styles:?}");
        }
        /* One step each. */
        for id in ["cairo:bold-italic", "cairo:bold", "cairo"] {
            ok(&mut e, Command::Undo);
            assert_eq!(drawn(&e), [face(id, false, false)], "{text}");
        }
        assert_eq!(line(&e), plain);
    }
}

/// What the font box says of bold text stays the font.
#[test]
fn the_shell_knows_the_font_and_not_its_styles() {
    let mut e = in_cairo("Hamburg");
    ok(&mut e, Command::SelectAll);
    toggle(&mut e, FormattingToggle::Bold);
    let caret = bpos_top(0, 3);
    let range = BridgeLogicalRange {
        start: caret.clone(),
        end: caret.clone(),
    };
    let evt = ok(&mut e, Command::SetSelection { range, caret });
    let Event::SelectionChanged {
        attrs_at_caret,
        resolved_font_latin,
        ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    assert_eq!(attrs_at_caret.font_family, "cairo");
    assert_eq!(resolved_font_latin, "Cairo");
    /* Typed text goes on in it. */
    type_text(&mut e, "x");
    assert_eq!(drawn(&e), [face("cairo:bold", false, false)]);
}

#[test]
fn the_styles_go_with_the_font_and_a_file_of_a_style_stays() {
    let mut e = in_cairo("Hamburg");
    let four = ["cairo", "cairo:bold", "cairo:bold-italic", "cairo:italic"];
    let mut styles = ids(&e, "cairo");
    /* Beside its weights with a name (issue #1479). */
    styles.retain(|id| !id.contains("00"));
    assert_eq!(styles, four);
    let resident = |e: &Engine| e.fonts.values().filter(|f| f.style_of().is_none()).count();
    let files = resident(&e);
    /* A bold file, whichever comes first. */
    load(&mut e, "cairo:bold", "LiberationSans-Bold");
    assert_eq!(e.fonts["cairo:bold"].style_of(), None);
    assert_eq!(resident(&e), files + 1);
    load(&mut e, "cairo", "Cairo-Regular");
    assert_eq!(e.fonts["cairo:bold"].style_of(), None);
    let gone = |e: &mut Engine, id: &str| {
        let (id, bytes) = (id.to_string(), Vec::new());
        ok(e, Command::LoadFont { id, bytes })
    };
    gone(&mut e, "cairo");
    assert_eq!(ids(&e, "cairo"), ["cairo:bold"]);
    gone(&mut e, "cairo:bold");
    assert_eq!(ids(&e, "cairo"), [""; 0]);
}

/// LibreOffice writes one variable file into the places of the regular and the
/// bold face.
#[test]
fn a_variable_font_inside_a_document_has_all_its_styles() {
    let mut e = editor(DocumentTree::from_text(""));
    let runs = run(&fonts("House"), "plain ") + &run(&(fonts("House") + "<w:b/>"), "bold ");
    let runs = runs + &run(&(fonts("House") + "<w:i/>"), "slanted");
    let file = embedded_fonts_docx(
        &[
            ("House", "embedRegular", CAIRO),
            ("House", "embedBold", CAIRO),
        ],
        &format!("<w:p>{runs}</w:p>"),
    );
    open(&mut e, file);
    let faces = ["doc:House", "doc:House:bold", "doc:House:italic"];
    let all = faces.map(|id| face(id, false, false));
    assert_eq!(drawn(&e), all);
    assert_eq!(e.fonts["doc:House:bold"].weight(), 700);
    assert_eq!(e.fonts["doc:House:bold"].style_of(), None, "its own file");
    let pdf = match e.export_pdf(format_pdf::PdfProfile::A1b, true) {
        Event::PdfExported { bytes, notes, .. } => {
            assert_eq!(notes, []);
            bytes
        }
        other => panic!("{other:?}"),
    };
    let names = format_pdf::test_support::embedded_font_names(&pdf);
    assert_eq!(names, ["House", "House-Bold", "House-Italic"]);
    /* They go with the document. */
    open(&mut e, docx_with_body("<w:p/>"));
    assert_eq!(ids(&e, "doc:"), [""; 0]);
}

/// Only the bold place is filled: plain text has the plain letters of the file.
#[test]
fn the_plain_style_of_a_font_listed_as_bold_alone() {
    let mut e = editor(DocumentTree::from_text(""));
    let runs = run(&fonts("House"), "plain ") + &run(&(fonts("House") + "<w:b/>"), "bold");
    let body = format!("<w:p>{runs}</w:p>");
    open(
        &mut e,
        embedded_fonts_docx(&[("House", "embedBold", CAIRO)], &body),
    );
    let both = ["doc:House", "doc:House:bold"].map(|id| face(id, false, false));
    assert_eq!(drawn(&e), both);
}

/// A font that may not travel does not, in any style.
#[test]
fn a_restricted_font_stays_out_of_the_file_in_every_style() {
    let restricted = patched(CAIRO, b"OS/2", 8, &[0, 2]);
    let mut e = editor(DocumentTree::from_text(""));
    let (id, bytes) = ("own:1".to_string(), restricted);
    ok(&mut e, Command::LoadFont { id, bytes });
    let runs = run(&(fonts("Cairo") + "<w:b/>"), "Hamburg");
    open(&mut e, docx_with_body(&format!("<w:p>{runs}</w:p>")));
    assert_eq!(drawn(&e), [face("own:1:bold", false, false)]);
    let evt = ok(
        &mut e,
        Command::ExportPdf {
            conformance: PdfConformance::Plain,
            page_background: None,
        },
    );
    let Event::PdfExported { bytes, notes, .. } = evt else {
        panic!("{evt:?}");
    };
    assert_eq!(notes[0].fonts, ["Cairo"]);
    let names = format_pdf::test_support::embedded_font_names(&bytes);
    assert_eq!(names, ["liberation"], "thickened, as without the font");
    assert_eq!(drawn(&e), [face("own:1:bold", false, false)], "on the page");
}
