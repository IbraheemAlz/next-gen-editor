//! Issue #1196 — text in a font whose file is not loaded: the shell is told
//! the family, wherever the text stands, and the page is set in it once the
//! file is there.

use crate::style_faces_tests::{drawn, editor, face, fonts, load, ok, open, run, type_text};
use crate::*;
use format_docx::test_fixtures::docx_with_body;

const CAIRO: &str = "cairo";

/// The families the shell is told of, without laying out a page. Not Calibri,
/// which the fixture's own defaults name.
fn named(e: &mut Engine) -> Vec<String> {
    match e.missing_glyphs_event() {
        Some(Event::MissingGlyphs { mut families, .. }) => {
            families.retain(|f| f != "calibri");
            families
        }
        Some(other) => panic!("{other:?}"),
        None => Vec::new(),
    }
}

fn cairo_run(text: &str) -> String {
    run(&fonts("Cairo"), text)
}

/// Told when the document opens, a page nobody has seen included: an export
/// right after waits for the file.
#[test]
fn an_opened_document_names_the_fonts_that_are_not_loaded() {
    let far = "<w:p><w:r><w:t>line</w:t></w:r></w:p>".repeat(400);
    let cell = format!(
        "<w:tbl><w:tblGrid><w:gridCol w:w=\"5000\"/></w:tblGrid><w:tr><w:tc><w:p>{}</w:p>\
         </w:tc></w:tr></w:tbl><w:p/>",
        cairo_run("cell")
    );
    let mut e = editor(DocumentTree::from_text(""));
    open(&mut e, docx_with_body(&format!("{far}{cell}")));
    assert_eq!(named(&mut e), [CAIRO]);
    e.build_pages(1.0, false, None).expect("layout");
    assert_eq!(named(&mut e), [""; 0], "once");
    load(&mut e, CAIRO, "Cairo-Regular");
    e.build_pages(1.0, false, None).expect("layout");
    assert_eq!(named(&mut e), [""; 0]);

    /* The next document asks anew. */
    e.fonts.remove(CAIRO);
    open(
        &mut e,
        docx_with_body(&format!("<w:p>{}</w:p>", cairo_run("text"))),
    );
    assert_eq!(named(&mut e), [CAIRO]);
    assert_eq!(drawn(&e), [face("liberation", false, false)]);
    load(&mut e, CAIRO, "Cairo-Regular");
    assert_eq!(drawn(&e), [face(CAIRO, false, false)]);
}

/// A family another one stands in for is named too: a host may have the file.
/// A font that is loaded is not, nor text that names none.
#[test]
fn only_a_family_that_is_not_drawn_itself_is_named() {
    let body = |family: &str| docx_with_body(&format!("<w:p>{}</w:p>", run(&fonts(family), "a")));
    let mut e = editor(DocumentTree::from_text(""));
    for (family, want) in [
        ("Liberation Serif", vec![]),
        ("LIBERATION  sans", vec![]),
        ("Georgia", vec!["georgia"]),
        ("Nobody Has It", vec!["nobody-has-it"]),
    ] {
        open(&mut e, body(family));
        assert_eq!(named(&mut e), want, "{family}");
    }
}

/// Text typed in it, and a watermark, whose letters are drawn as a path.
#[test]
fn typed_text_and_a_watermark_name_their_font() {
    let mut e = editor(DocumentTree::from_text(""));
    let attrs = TextAttrsPatch {
        font_family: Some("Cairo".into()),
        ..Default::default()
    };
    ok(&mut e, Command::ApplyFormatting { range: None, attrs });
    type_text(&mut e, "typed");
    e.build_pages(1.0, false, None).expect("layout");
    assert_eq!(named(&mut e), [CAIRO]);

    let mut e = editor(DocumentTree::from_text("body"));
    e.build_pages(1.0, false, None).expect("layout");
    let before = named(&mut e);
    let watermark = bridge::BridgeWatermark {
        text: "\u{645}\u{633}\u{648}\u{62f}\u{629}".into(),
        font: Some("Cairo".into()),
        color: bridge::Color {
            r: 192,
            g: 192,
            b: 192,
            a: 255,
        },
        semitransparent: true,
        diagonal: true,
    };
    let watermark = Some(watermark);
    ok(&mut e, Command::SetWatermark { watermark });
    e.build_pages(1.0, false, None).expect("layout");
    assert!(!before.contains(&"Cairo".to_string()), "{before:?}");
    assert_eq!(named(&mut e), ["Cairo"]);
}
