//! Issue #1479 — a document written in "Cairo SemiBold" is drawn with weight 600
//! of the one variable file of Cairo, whichever of the two came first, and keeps
//! the name.

use crate::style_faces_tests::{drawn, editor, face, fonts, load, ok, open, run, type_text};
use crate::*;
use bridge::FormattingToggle;
use format_docx::test_fixtures::{docx_with_body, embedded_fonts_docx};

const CAIRO: &[u8] = include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf");

fn paragraph(family: &str, text: &str) -> String {
    format!("<w:p>{}</w:p>", run(&fonts(family), text))
}

/// The families the shell is told of, and those the bar names. Not Calibri, which
/// the fixture's own defaults name.
fn told(e: &mut Engine) -> (Vec<String>, Vec<String>) {
    match e.missing_glyphs_event() {
        Some(Event::MissingGlyphs {
            mut families,
            mut replaced,
            ..
        }) => {
            families.retain(|f| f != "calibri");
            replaced.retain(|f| f != "calibri");
            (families, replaced)
        }
        Some(other) => panic!("{other:?}"),
        None => Default::default(),
    }
}

fn document_xml(bytes: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a package");
    let mut part = zip.by_name("word/document.xml").expect("the main part");
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut part, &mut xml).expect("text");
    xml
}

fn semi_bold(text: &str) -> Engine {
    let mut e = editor(DocumentTree::from_text(""));
    load(&mut e, "cairo", "Cairo-Regular");
    open(&mut e, docx_with_body(&paragraph("Cairo SemiBold", text)));
    e
}

#[test]
fn a_document_that_names_a_weight_is_drawn_in_it() {
    let mut e = editor(DocumentTree::from_text(""));
    let body = paragraph("Cairo SemiBold", "Hamburg") + &paragraph("Cairo Light", "السلام عليكم");
    open(&mut e, docx_with_body(&body));
    let names = ["cairo-light", "cairo-semibold"].map(String::from);
    /* The shell fetches the file of Cairo for them. */
    assert_eq!(told(&mut e), (names.to_vec(), names.to_vec()));
    load(&mut e, "cairo", "Cairo-Regular");
    let both = ["cairo:600", "cairo:300"].map(|id| face(id, false, false));
    assert_eq!(drawn(&e), both);
    assert_eq!(told(&mut e), Default::default(), "nothing is replaced");
    /* The next document finds the file there. */
    open(
        &mut e,
        docx_with_body(&paragraph("Cairo Medium", "Hamburg")),
    );
    assert_eq!(told(&mut e), Default::default());
    assert_eq!(drawn(&e), [face("cairo:500", false, false)]);
}

#[test]
fn the_font_box_shows_the_name_and_typing_goes_on_in_it() {
    let mut e = semi_bold("Hamburg");
    let caret = bpos_top(0, 7);
    let range = BridgeLogicalRange {
        start: caret.clone(),
        end: caret.clone(),
    };
    let evt = ok(&mut e, Command::SetSelection { range, caret });
    let Event::SelectionChanged {
        attrs_at_caret,
        resolved_font_latin,
        font_source,
        ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    assert_eq!(attrs_at_caret.font_family, "cairo-semibold");
    assert_eq!(resolved_font_latin, "Cairo SemiBold");
    assert_eq!(font_source.latin_stand_in, None);
    type_text(&mut e, " سلام");
    assert_eq!(drawn(&e), [face("cairo:600", false, false)]);
    ok(&mut e, Command::Undo);
    assert_eq!(drawn(&e), [face("cairo:600", false, false)]);
}

/// Bold on top: what is bold already stays, the rest is thickened. Italic comes
/// from the axis of slant.
#[test]
fn bold_and_italic_on_top_of_a_weight() {
    let toggled = |family: &str, attr| {
        let mut e = editor(DocumentTree::from_text(""));
        load(&mut e, "cairo", "Cairo-Regular");
        open(&mut e, docx_with_body(&paragraph(family, "Hamburg")));
        ok(&mut e, Command::SelectAll);
        let underline_style = None;
        ok(
            &mut e,
            Command::ToggleFormatting {
                attr,
                underline_style,
            },
        );
        drawn(&e)
    };
    let (bold, italic) = (FormattingToggle::Bold, FormattingToggle::Italic);
    assert_eq!(
        toggled("Cairo SemiBold", bold),
        [face("cairo:600", false, false)]
    );
    assert_eq!(
        toggled("Cairo Medium", bold),
        [face("cairo:500", true, false)]
    );
    let slanted = [face("cairo:500:italic", false, false)];
    assert_eq!(toggled("Cairo Medium", italic), slanted);
}

#[test]
fn a_saved_document_keeps_the_name_it_had() {
    let mut e = semi_bold("Hamburg");
    let caret = bpos_top(0, 7);
    let range = BridgeLogicalRange {
        start: caret.clone(),
        end: caret.clone(),
    };
    ok(&mut e, Command::SetSelection { range, caret });
    type_text(&mut e, "er");
    let Event::DocumentSaved { bytes, .. } = ok(&mut e, Command::SaveDocx) else {
        panic!("saved");
    };
    let xml = document_xml(&bytes);
    let named =
        r#"<w:rFonts w:ascii="Cairo SemiBold" w:hAnsi="Cairo SemiBold" w:cs="Cairo SemiBold"/>"#;
    assert_eq!(xml.matches(named).count(), 1, "{xml}");
    assert!(xml.contains(">Hamburger<"), "{xml}");
    open(&mut e, bytes);
    assert_eq!(drawn(&e), [face("cairo:600", false, false)]);
}

/// The weights are no files: they come and go with the one of the font, and the
/// shell counts one.
#[test]
fn the_weights_go_with_the_font() {
    let mut e = semi_bold("Hamburg");
    let made = |e: &Engine| e.fonts.keys().filter(|id| id.starts_with("cairo:")).count();
    assert_eq!(made(&e), 3 + 16);
    let files = |e: &Engine| e.fonts.values().filter(|f| f.style_of().is_none()).count();
    let before = files(&e);
    let (id, bytes) = ("cairo".to_string(), Vec::new());
    ok(&mut e, Command::LoadFont { id, bytes });
    assert_eq!((made(&e), files(&e)), (0, before - 1));
    assert_eq!(drawn(&e), [face("liberation", false, false)]);
    /* A font file of the user's has them too. */
    let (id, bytes) = ("own:1".to_string(), CAIRO.to_vec());
    ok(&mut e, Command::LoadFont { id, bytes });
    assert_eq!(drawn(&e), [face("own:1:600", false, false)]);
}

/// A document that brings the variable file along under the name of a weight.
#[test]
fn a_font_inside_a_document_listed_by_a_weight() {
    let mut e = editor(DocumentTree::from_text(""));
    let file = embedded_fonts_docx(
        &[("Cairo SemiBold", "embedRegular", CAIRO)],
        &(paragraph("Cairo SemiBold", "Hamburg") + &paragraph("Cairo Black", "Hamburg")),
    );
    open(&mut e, file);
    /* No other name comes with it. */
    let drawn_with = ["doc:Cairo SemiBold", "liberation"].map(|id| face(id, false, false));
    assert_eq!(drawn(&e), drawn_with);
    assert_eq!(e.fonts["doc:Cairo SemiBold"].weight(), 600);
}

#[test]
fn the_pdf_has_the_letters_of_the_weight() {
    let mut e = semi_bold("Hamburg");
    let Event::PdfExported { bytes, notes, .. } = e.export_pdf(format_pdf::PdfProfile::A1b, true)
    else {
        panic!("a PDF");
    };
    assert_eq!(notes, []);
    let names = format_pdf::test_support::embedded_font_names(&bytes);
    assert_eq!(names, ["cairo:600"]);
}
