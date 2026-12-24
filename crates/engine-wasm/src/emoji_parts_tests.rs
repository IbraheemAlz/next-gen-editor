//! Issue #908 — the emoji face comes in parts (`tools/emoji-font`): the engine
//! names whole emoji to the shell, ONE part draws an emoji as one picture, and
//! until that part is there the emoji's own pictures stand side by side.

use crate::visible_text_tests::{caret, engine_typed, ok, pictures};
use crate::*;
use std::sync::OnceLock;
use text_pipeline::LoadedFont;
use text_pipeline::test_fonts::emoji_faces;

const ASTRONAUT: &str = "\u{1F469}\u{200D}\u{1F680}";

/// `(id, bytes, face)` of every part, in the order the shell asks for them.
fn parts() -> &'static [(String, Vec<u8>, LoadedFont)] {
    static PARTS: OnceLock<Vec<(String, Vec<u8>, LoadedFont)>> = OnceLock::new();
    PARTS.get_or_init(|| {
        let parsed = emoji_faces().into_iter().map(|(id, bytes)| {
            let face = LoadedFont::parse(id.clone(), bytes.clone()).expect("parse");
            (id, bytes, face)
        });
        parsed.collect()
    })
}

/// Load the first part that `suits`.
fn load(e: &mut Engine, suits: impl Fn(&LoadedFont) -> bool) {
    let part = parts().iter().find(|(_, _, face)| suits(face));
    let (id, bytes, _) = part.expect("a part has it");
    let (id, bytes) = (id.clone(), bytes.clone());
    ok(e, Command::LoadFont { id, bytes });
}

/// The emoji the shell is asked for, whole and as characters.
fn asked(e: &mut Engine) -> (Vec<String>, String) {
    match e.missing_glyphs_event() {
        Some(Event::MissingGlyphs {
            emoji,
            emoji_clusters,
            text,
            ..
        }) => {
            assert_eq!(text, "");
            (emoji_clusters, emoji)
        }
        None => Default::default(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_emoji_is_named_whole_and_once() {
    let mut e = engine_typed(&format!(
        "{ASTRONAUT} \u{1F469} {ASTRONAUT} 1\u{FE0F}\u{20E3} \u{1F44D}\u{1F3FD} \
         \u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}"
    ));
    let whole = [
        "\u{20E3}",
        "\u{1F3F4}",
        "\u{1F44D}\u{1F3FD}",
        "\u{1F469}",
        "\u{1F469}\u{1F680}",
    ];
    let characters = "\u{20E3}\u{1F3F4}\u{1F3FD}\u{1F44D}\u{1F469}\u{1F680}";
    assert_eq!(
        asked(&mut e),
        (whole.map(String::from).to_vec(), characters.to_string())
    );
    assert_eq!(asked(&mut e), Default::default(), "once");
}

/// The shell loads the first part with every character the engine named, and
/// asks for nothing more.
#[test]
fn one_part_draws_an_emoji_as_one_picture() {
    for emoji in [
        "\u{1F600}",
        "\u{2764}\u{FE0F}",
        "\u{1F44D}\u{1F3FD}",
        "1\u{FE0F}\u{20E3}",
        ASTRONAUT,
        "\u{1F9D1}\u{1F3FF}\u{200D}\u{1F9B0}",
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
        "\u{1F469}\u{1F3FB}\u{200D}\u{2764}\u{FE0F}\u{200D}\u{1F48B}\u{200D}\u{1F468}\u{1F3FF}",
        "\u{1F9D1}\u{200D}\u{1F91D}\u{200D}\u{1F9D1}",
        "\u{1F3C3}\u{1F3FE}\u{200D}\u{2640}\u{FE0F}\u{200D}\u{27A1}\u{FE0F}",
        "\u{1F575}\u{FE0F}\u{200D}\u{2642}\u{FE0F}",
        "\u{1F1F8}\u{1F1E6}",
        "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}",
        "\u{1F3F4}\u{200D}\u{2620}\u{FE0F}",
        "\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}",
        "\u{1F43B}\u{200D}\u{2744}\u{FE0F}",
        "\u{1F636}\u{200D}\u{1F32B}\u{FE0F}",
        "\u{1F433}",
        "\u{1F697}",
    ] {
        let mut e = engine_typed(&format!("a{emoji}b"));
        let (named, _) = asked(&mut e);
        assert_eq!(named.len(), 1, "{emoji}: {named:?}");
        load(&mut e, |face| named[0].chars().all(|c| face.covers(c)));
        assert_eq!(pictures(&e), 1, "{emoji}");
        assert_eq!(asked(&mut e), Default::default(), "{emoji}");
    }
}

/// The parts for its people are loaded, the one for the sequence is not: a
/// woman and a rocket, still one stop of the caret on a line as high as ever.
#[test]
fn a_sequence_shows_its_people_until_its_own_part_is_there() {
    let height = |e: &Engine| {
        let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
        pages[0].blocks[0].size().height
    };
    let line = height(&engine_typed("ab"));
    let (woman, rocket) = ('\u{1F469}', '\u{1F680}');
    let mut e = engine_typed(&format!("a{ASTRONAUT}b"));
    asked(&mut e);
    load(&mut e, |f| f.covers(woman) && !f.covers(rocket));
    assert_eq!(pictures(&e), 1, "a woman and a box");
    load(&mut e, |f| f.covers(rocket) && !f.covers(woman));
    assert_eq!(pictures(&e), 2);
    let end = 1 + ASTRONAUT.len() as u32;
    let left = Command::MoveCaret {
        direction: MoveDirection::Left,
        extend: false,
    };
    for stop in [end, 1] {
        ok(&mut e, left.clone());
        assert_eq!(caret(&e), stop);
    }
    assert_eq!(height(&e), line);
    let (named, _) = asked(&mut e);
    assert_eq!(named, ["\u{1F469}\u{1F680}"], "still asked for");
    load(&mut e, |f| f.covers(rocket) && f.covers(woman));
    assert_eq!(pictures(&e), 1);
    assert_eq!(height(&e), line);
    assert_eq!(asked(&mut e), Default::default());
}

/// A sequence nobody draws as one: its pictures, and a PDF misses nothing.
#[test]
fn an_unknown_sequence_is_its_pictures() {
    let mut e = engine_typed("a\u{1F469}\u{200D}\u{1F418}b");
    for (id, bytes, _) in parts() {
        let (id, bytes) = (id.clone(), bytes.clone());
        ok(&mut e, Command::LoadFont { id, bytes });
    }
    assert_eq!(pictures(&e), 2);
    let Event::PdfExported { notes, .. } = e.do_export_pdf(format_pdf::PdfProfile::A2u) else {
        panic!("exported");
    };
    assert!(notes.is_empty(), "{notes:?}");
}
