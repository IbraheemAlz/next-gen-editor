//! Issue #1479 — "Cairo SemiBold" and its sisters are in the one file of Cairo.

use super::*;
use crate::script::Script;
use crate::test_fonts::{patched, sfnt_table, with_table};
use crate::{FamilyMatch, FontStack, Synthesis, first_strong_direction, shape_text};
use std::collections::HashMap;
use std::sync::Arc;

const CAIRO: &[u8] = include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf");
const LIBERATION: &[u8] = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");

fn face(id: &str, bytes: &[u8]) -> LoadedFont {
    LoadedFont::parse(id.to_string(), bytes.to_vec()).expect("a font")
}

/// The faces of a font as the engine takes them.
fn stack(fonts: &[LoadedFont]) -> FontStack {
    let mut all = HashMap::new();
    for font in fonts {
        let made = font.other_styles().into_iter().chain(font.named_weights());
        for face in made {
            all.insert(face.id().to_string(), Arc::new(face));
        }
        let own = LoadedFont::parse(font.id().to_string(), font.data().to_vec());
        all.insert(font.id().to_string(), Arc::new(own.expect("a font")));
    }
    FontStack::from_faces(all, "liberation")
}

/// The advances of the glyphs of `text` in font units.
fn widths(face: &LoadedFont, text: &str) -> Vec<i32> {
    let direction = first_strong_direction(text).expect("letters");
    let run = shape_text(face, text, direction, f32::from(face.units_per_em()));
    let glyphs = run.glyphs.iter();
    glyphs.map(|g| g.x_advance.round() as i32).collect()
}

/// What HarfBuzz 14.5 gives for the file at these places (`hb-shape
/// --variations`).
#[test]
fn a_named_weight_has_the_widths_of_its_place() {
    let cairo = face("cairo", CAIRO);
    let weights = cairo.named_weights();
    let of = |id: &str| weights.iter().find(|f| f.id() == id).expect(id);
    assert_eq!(
        widths(of("cairo:300"), "Hamburg"),
        [674, 497, 835, 518, 521, 325, 505]
    );
    assert_eq!(
        widths(of("cairo:500"), "Hamburg"),
        [674, 505, 837, 529, 534, 342, 517]
    );
    assert_eq!(
        widths(of("cairo:600"), "Hamburg"),
        [673, 508, 839, 531, 537, 344, 520]
    );
    assert_eq!(
        widths(of("cairo:600:italic"), "Hamburg"),
        [674, 507, 840, 532, 538, 348, 519]
    );
    assert_eq!(
        widths(of("cairo:900"), "Hamburg"),
        [662, 537, 852, 554, 561, 359, 545]
    );
    let mut salam = widths(of("cairo:600"), "السلام عليكم");
    salam.sort_unstable();
    let mut wanted = [670, 669, 328, 320, 588, 219, 637, 685, 883, 287, 281];
    wanted.sort_unstable();
    assert_eq!(salam, wanted);
}

#[test]
fn each_weight_is_a_family_of_its_own_name() {
    let cairo = face("cairo", CAIRO);
    let weights = cairo.named_weights();
    let names: Vec<(&str, &str)> = weights
        .iter()
        .filter(|f| !f.is_italic())
        .map(|f| (f.id(), f.family_name().expect("a name")))
        .collect();
    let all = [
        ("cairo:200", "Cairo ExtraLight"),
        ("cairo:300", "Cairo Light"),
        ("cairo:400", "Cairo Regular"),
        ("cairo:500", "Cairo Medium"),
        ("cairo:600", "Cairo SemiBold"),
        ("cairo:700", "Cairo Bold"),
        ("cairo:800", "Cairo ExtraBold"),
        ("cairo:900", "Cairo Black"),
    ];
    assert_eq!(names, all);
    assert_eq!(weights.len(), 16, "and as many italics");
    for weight in &weights {
        assert_eq!(weight.style_of(), Some("cairo"), "{weight:?}");
        assert!(Arc::ptr_eq(&weight.shared_data(), &cairo.shared_data()));
        assert!(weight.named_weights().is_empty() || weight.is_named_weight());
    }
    assert!(face("liberation", LIBERATION).named_weights().is_empty());
}

#[test]
fn text_that_names_a_weight_is_drawn_in_it() {
    let fonts = stack(&[face("liberation", LIBERATION), face("cairo", CAIRO)]);
    let of = |family, bold, italic| {
        [Script::Latin, Script::Arabic, Script::Common].map(|script| {
            let found = fonts.resolve_detailed(script, Some(family), bold, italic);
            let found = found.expect("a face");
            assert_eq!(found.matched, Some(FamilyMatch::Name), "{family}");
            (found.id.as_str(), found.synthesis)
        })
    };
    let real = Synthesis::default();
    let thickened = Synthesis {
        faux_bold: true,
        ..real
    };
    for name in ["Cairo SemiBold", "cairo-semibold", "CAIRO  Semibold"] {
        assert_eq!(of(name, false, false), [("cairo:600", real); 3]);
    }
    assert_eq!(of("Cairo SemiBold", true, false), [("cairo:600", real); 3]);
    assert_eq!(
        of("Cairo SemiBold", false, true),
        [("cairo:600:italic", real); 3]
    );
    assert_eq!(of("Cairo Light", false, false), [("cairo:300", real); 3]);
    assert_eq!(
        of("Cairo Light", true, false),
        [("cairo:300", thickened); 3]
    );
    /* The family itself has the four faces it had. */
    assert_eq!(of("Cairo", false, false), [("cairo", real); 3]);
    assert_eq!(of("Cairo", true, false), [("cairo:bold", real); 3]);
    assert_eq!(of("Cairo", false, true), [("cairo:italic", real); 3]);
    /* A font nobody has is not one that sounds like it. */
    let nobody = fonts.resolve_family("Cairo Play", Script::Latin, false, false);
    assert!(nobody.is_none());
}

/// Text that names no weight never meets one: not as the default of its script,
/// nor for a letter its own font lacks.
#[test]
fn a_weight_draws_nothing_but_the_text_that_names_it() {
    let cairo = || face("cairo", CAIRO);
    let bare = |fonts: &FontStack| {
        let default = |script, bold| fonts.resolve(script, None, bold, false).expect("a face");
        let mut ids = Vec::new();
        for script in [Script::Latin, Script::Arabic, Script::Common] {
            for bold in [false, true] {
                ids.push(default(script, bold).0.clone());
            }
        }
        ids.push(fonts.resolve_covering('\u{0628}').expect("beh").0.clone());
        let beh = fonts.resolve_cluster("\u{0628}", true, true);
        ids.push(beh.expect("beh").id.clone());
        ids
    };
    /* `other_styles` alone, as before. */
    let mut before = HashMap::new();
    for font in [face("liberation", LIBERATION), cairo()] {
        for style in font.other_styles() {
            before.insert(style.id().to_string(), Arc::new(style));
        }
        before.insert(font.id().to_string(), Arc::new(font));
    }
    let before = FontStack::from_faces(before, "liberation");
    let now = stack(&[face("liberation", LIBERATION), cairo()]);
    assert_eq!(bare(&now), bare(&before));
    assert!(bare(&now).iter().all(|id| !id.contains(":6")));
}

/// A document that brings the variable file along under the name of a weight.
#[test]
fn a_font_listed_by_the_name_of_a_weight_opens_in_it() {
    let listed = |name: &str, bold, italic| {
        let names = vec![name.to_string()];
        face("doc:x", CAIRO).listed_as(names, bold, italic)
    };
    let semi = listed("Cairo SemiBold", false, false);
    assert_eq!((semi.weight(), semi.is_italic()), (600, false));
    assert_eq!(widths(&semi, "Ham"), [673, 508, 839]);
    let styles = semi.other_styles();
    let others: Vec<_> = styles.iter().map(|f| (f.id(), f.weight())).collect();
    assert_eq!(others, [("doc:x:italic", 600)], "no plain one beside it");
    assert_eq!(listed("Cairo SemiBold", true, false).weight(), 700);
    let light = listed("cairo light", false, true);
    assert_eq!((light.weight(), light.is_italic()), (300, true));
    /* Another name says nothing of the weight. */
    let house = listed("House", false, false);
    assert_eq!((house.weight(), house.other_styles().len()), (400, 3));
}

/// `fvar` with `count` named places, `at` telling the weight of each.
fn with_places(count: u16, name: u16, at: impl Fn(u16) -> i32) -> Vec<u8> {
    let (place, len) = sfnt_table(CAIRO, b"fvar").expect("fvar");
    let mut table = CAIRO[place..place + len].to_vec();
    let instances = usize::from(word(&table, 4).unwrap()) + 2 * 20;
    table.truncate(instances);
    table[12..14].copy_from_slice(&count.to_be_bytes());
    table[14..16].copy_from_slice(&12u16.to_be_bytes());
    for i in 0..count {
        table.extend(name.to_be_bytes());
        table.extend([0; 2]);
        table.extend((at(i) << 16).to_be_bytes());
        table.extend([0; 4]);
    }
    with_table(CAIRO, b"fvar", &table)
}

/// A file can name 65 535 places: they cost no time and no memory.
#[test]
fn a_font_with_very_many_places_stays_cheap() {
    let begun = std::time::Instant::now();
    /* All one weight, all another, and none that the axis has. */
    for (places, faces) in [
        (with_places(u16::MAX, 262, |_| 600), 2),
        (
            with_places(u16::MAX, 262, |i| i32::from(i) + 200),
            2 * MAX_WEIGHTS,
        ),
        (with_places(u16::MAX, 9_999, |i| i32::from(i)), 0),
    ] {
        let font = LoadedFont::parse("own:1".into(), places).expect("a font");
        let made = font.named_weights();
        assert_eq!(made.len(), faces);
        assert_eq!(font.weight_called(&["No Such".into()]), None);
    }
    /* A few hundred milliseconds in a debug build; every place in a face of its
    own took minutes. */
    let took = begun.elapsed();
    assert!(took.as_secs() < 20, "{took:?}");
}

/// Cut short or lying about its sizes, the table names what is there.
#[test]
fn a_damaged_table_names_what_can_be_read() {
    let (place, len) = sfnt_table(CAIRO, b"fvar").expect("fvar");
    for keep in (0..len).step_by(11) {
        let cut = with_table(CAIRO, b"fvar", &CAIRO[place..place + keep]);
        if let Ok(font) = LoadedFont::parse("own:1".into(), cut) {
            assert!(font.named_weights().len() <= 16, "{keep}");
        }
    }
    for at in [4, 8, 10, 12, 14] {
        for value in [[0, 0], [0xff, 0xff], [0x80, 0], [0, 1]] {
            let odd = patched(CAIRO, b"fvar", at, &value);
            if let Ok(font) = LoadedFont::parse("own:1".into(), odd) {
                assert!(
                    font.named_weights().len() <= 2 * MAX_WEIGHTS,
                    "{at} {value:?}"
                );
            }
        }
    }
}
