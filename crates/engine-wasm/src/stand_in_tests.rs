//! Issue #474 — what stands in for a font is said as soon as a text has it: to
//! the font box with the caret, for either script, and to whoever lists the
//! stand-ins of the document, not only when it opens.

use crate::style_faces_tests::{editor, ok, type_text};
use crate::*;
use bridge::FontSlot;

/// The stand-ins the shell is told of after a command.
fn told(e: &mut Engine) -> Vec<(String, FontSlot, String)> {
    e.build_pages(1.0, false, None).expect("layout");
    match e.missing_glyphs_event() {
        Some(Event::MissingGlyphs { substituted, .. }) => substituted
            .into_iter()
            .map(|s| (s.family, s.slot, s.substitute))
            .collect(),
        Some(other) => panic!("{other:?}"),
        None => Vec::new(),
    }
}

/// The answer to the font box.
fn give(e: &mut Engine, family: &str) -> bridge::BridgeFontSources {
    let attrs = TextAttrsPatch {
        font_family: Some(family.into()),
        ..Default::default()
    };
    match ok(e, Command::ApplyFormatting { range: None, attrs }) {
        Event::SelectionChanged { font_source, .. } => font_source,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_caret_says_what_draws_its_font() {
    let mut e = editor(DocumentTree::from_text(""));
    let arial = give(&mut e, "Arial");
    assert_eq!(arial.latin, bridge::FontSource::Substituted);
    assert_eq!(arial.latin_stand_in.as_deref(), Some("Liberation Sans"));
    /* Its Arabic letters are those of another one. */
    assert_eq!(
        arial.complex_script_stand_in.as_deref(),
        Some("Noto Naskh Arabic")
    );
    let own = give(&mut e, "Liberation Sans");
    assert_eq!(
        (own.latin_stand_in, own.complex_script_stand_in),
        (None, None)
    );
    let nobody = give(&mut e, "Nobody Has It");
    assert_eq!(nobody.latin, bridge::FontSource::Explicit);
    assert_eq!(nobody.latin_stand_in, None);
}

#[test]
fn the_stand_in_of_a_font_an_edit_brings_is_told_once() {
    let latin = |family: &str| {
        (
            family.to_string(),
            FontSlot::Latin,
            "Liberation Sans".to_string(),
        )
    };
    let mut e = editor(DocumentTree::from_text(""));
    told(&mut e);
    give(&mut e, "Arial");
    type_text(&mut e, "typed");
    assert_eq!(told(&mut e), [latin("Arial")]);
    type_text(&mut e, "on");
    assert_eq!(told(&mut e), [], "nothing new");
    /* All there are, not the new one alone. */
    give(&mut e, "Helvetica");
    type_text(&mut e, " and on");
    assert_eq!(told(&mut e), [latin("Arial"), latin("Helvetica")]);
    /* Drawn itself. */
    give(&mut e, "Liberation Sans");
    type_text(&mut e, " to the end");
    assert_eq!(told(&mut e), []);
}
