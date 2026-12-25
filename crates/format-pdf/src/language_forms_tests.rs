//! Issue #1454 — the letters of a language in a PDF: those the page shows, found
//! as the characters the document has. Cairo draws the Urdu 6 with the glyph of
//! another character, U+0666.

use super::test_support::extracted_text;
use super::text_map_tests::{Para, export, page_with, span};
use super::*;
use layout::{SpanFx, StyleSpan};
use std::sync::Arc;
use text_pipeline::LanguageForms;

const CAIRO: &[u8] = include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf");

#[test]
fn urdu_digits_are_found_as_they_were_typed() {
    let cairo = LoadedFont::parse("cairo".into(), CAIRO.to_vec()).expect("a font");
    let faces = HashMap::from([("cairo".to_string(), Arc::new(cairo))]);
    let stack = FontStack::from_faces(faces, "cairo");
    let paras = [Para {
        face: "cairo",
        ..Para::arabic("سال ۴۵۶۷ اور ٦٧")
    }];
    let laid = |language: &str| {
        page_with(&stack, &paras, |p| {
            let fx = SpanFx {
                language_cs: LanguageForms::of(language),
                ..SpanFx::default()
            };
            vec![StyleSpan {
                fx,
                ..span(p.text, p.face)
            }]
        })
    };
    let (urdu, persian) = (laid("ur-PK"), laid("fa-IR"));
    assert_ne!(
        layout::geometry_fingerprint(std::slice::from_ref(&urdu)),
        layout::geometry_fingerprint(std::slice::from_ref(&persian)),
        "other letters"
    );
    for profile in [PdfProfile::Plain, PdfProfile::A1b, PdfProfile::A2u] {
        let [found, wanted] = [&urdu, &persian]
            .map(|page| extracted_text(&export(page, &stack, &paras, profile)).concat());
        assert_eq!(found, wanted, "{profile:?}");
        assert!(found.contains('۶') && found.contains('٦'), "{found}");
    }
}
