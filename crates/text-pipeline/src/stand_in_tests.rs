use super::*;
use crate::{FontStack, LoadedFont, Script, family_key};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

const SHIPPED: &[(&str, &[u8])] = &[
    (
        "liberation",
        include_bytes!("../../../ts/public/fonts/LiberationSans-Regular.ttf"),
    ),
    (
        "liberation-serif",
        include_bytes!("../../../ts/public/fonts/LiberationSerif-Regular.ttf"),
    ),
    (
        "carlito",
        include_bytes!("../../../ts/public/fonts/Carlito-Regular.ttf"),
    ),
    (
        "caladea",
        include_bytes!("../../../ts/public/fonts/Caladea-Regular.ttf"),
    ),
    (
        "noto-naskh",
        include_bytes!("../../../ts/public/fonts/NotoNaskhArabic-Regular.ttf"),
    ),
    (
        "amiri",
        include_bytes!("../../../ts/public/fonts/Amiri-Regular.ttf"),
    ),
];

/// The shipped faces for a document with this font table.
fn stack(table: &[(&str, FontFacts)]) -> FontStack {
    static FACES: OnceLock<HashMap<String, Arc<LoadedFont>>> = OnceLock::new();
    let faces = FACES.get_or_init(|| {
        let parsed = SHIPPED.iter().map(|(id, data)| {
            let face = LoadedFont::parse(id.to_string(), data.to_vec()).expect("parse");
            (id.to_string(), Arc::new(face))
        });
        parsed.collect()
    });
    let rows = table.iter();
    let rows = rows.map(|(name, facts)| (family_key(name), facts.clone()));
    FontStack::from_faces(faces.clone(), "liberation")
        .with_priority(Script::Latin, &["liberation"])
        .with_priority(Script::Arabic, &["noto-naskh"])
        .with_font_table(Arc::new(rows.collect()))
}

/// The face text in `family` is drawn with, and its line above and below the
/// baseline in thousandths of an em.
fn drawn(stack: &FontStack, family: &str, script: Script) -> (String, i32, i32) {
    let r = stack
        .resolve_detailed(script, Some(family), false, false)
        .expect("a face");
    assert!(r.matched.is_none(), "{family} is a font nobody has");
    let line = stack
        .line_metrics(r.metrics_id.unwrap_or(r.id))
        .expect("its line");
    let (above, below) = line.scaled(1000.0);
    (r.id.clone(), above.round() as i32, below.round() as i32)
}

fn facts(charset: u8, roman: bool, other_name: Option<&str>) -> FontFacts {
    FontFacts {
        other_name: other_name.map(String::from),
        charset,
        roman,
    }
}

/// Word's own page: what it drew eighteen fonts nobody has in, by what the
/// document's table said of them.
#[test]
fn a_font_nobody_has_is_drawn_in_the_one_word_takes() {
    const CAMBRIA: (&str, i32, i32) = ("caladea", 950, 222);
    const CALIBRI: (&str, i32, i32) = ("carlito", 952, 269);
    const ARIAL: (&str, i32, i32) = ("liberation", 938, 212);
    let naskh = |(_, above, below): (&'static str, i32, i32)| ("noto-naskh", above, below);
    const TIMES: (&str, i32, i32) = ("noto-naskh", 934, 216);
    let stack = stack(&[
        ("Roman", facts(0, true, None)),
        ("Swiss", facts(0, false, None)),
        ("Arabic Roman", facts(0xB2, true, None)),
        ("Arabic Swiss", facts(0xB2, false, None)),
        ("Like Arial", facts(0, true, Some("Arial"))),
        ("Like Georgia", facts(0, false, Some("Georgia"))),
        (
            "Like Traditional",
            facts(0xB2, false, Some("Traditional Arabic")),
        ),
        ("Like Nobody", facts(0, false, Some("Another House Font"))),
        ("Like Comic", facts(0, false, Some("Comic Sans MS"))),
    ]);
    for (family, latin, arabic) in [
        ("Not listed", CAMBRIA, TIMES),
        ("Roman", CAMBRIA, TIMES),
        ("Swiss", CALIBRI, naskh(CALIBRI)),
        ("Arabic Swiss", ARIAL, naskh(ARIAL)),
        ("Like Arial", ARIAL, naskh(ARIAL)),
        ("Like Nobody", CALIBRI, naskh(CALIBRI)),
    ] {
        for (script, want) in [(Script::Latin, latin), (Script::Arabic, arabic)] {
            let (id, above, below) = drawn(&stack, family, script);
            assert_eq!((&*id, above, below), want, "{family} {script:?}");
        }
    }
    /* Sakkal Majalla and Traditional Arabic have no clone: their lines. */
    for (family, script, id, high) in [
        ("Arabic Roman", Script::Latin, "liberation", 1396),
        ("Arabic Roman", Script::Arabic, "noto-naskh", 1396),
        ("Like Traditional", Script::Latin, "liberation", 1495),
        ("Like Traditional", Script::Arabic, "amiri", 1495),
        ("Like Georgia", Script::Latin, "liberation", 1136),
        ("Like Georgia", Script::Arabic, "noto-naskh", 1149),
        ("Like Comic", Script::Latin, "liberation", 1394),
        ("Like Comic", Script::Arabic, "noto-naskh", 1149),
    ] {
        let (drawn_in, above, below) = drawn(&stack, family, script);
        assert_eq!(drawn_in, id, "{family} {script:?}");
        assert!(
            (above + below - high).abs() <= 1,
            "{family} {script:?}: {above} {below}"
        );
    }
}

/// A font with known measures keeps its lines, and its Arabic letters come
/// from another font with that one's.
#[test]
fn a_font_whose_measures_are_known_needs_no_table() {
    let stack = stack(&[]);
    assert_eq!(
        drawn(&stack, "Comic Sans MS", Script::Latin),
        ("liberation".into(), 1102, 292)
    );
    assert_eq!(
        drawn(&stack, "Comic Sans MS", Script::Arabic),
        ("noto-naskh".into(), 934, 216)
    );
    /* A cut without measures of its own has its family's. */
    let (_, above, below) = drawn(&stack, "Aptos Narrow", Script::Latin);
    assert_eq!(above + below, 1221);
    let (_, above, below) = drawn(&stack, "Arial Black", Script::Latin);
    assert_eq!(above + below, 1411);
}

/// Text without a family of its own is the default face's.
#[test]
fn no_family_is_no_font_nobody_has() {
    let stack = stack(&[]);
    for family in [None, Some(""), Some("  ")] {
        let r = stack.resolve_detailed(Script::Arabic, family, false, false);
        assert_eq!(r.expect("a face").metrics_id, None, "{family:?}");
        let r = stack.resolve_detailed(Script::Latin, family, false, false);
        assert_eq!(r.expect("a face").id, "liberation", "{family:?}");
    }
}

/// Two documents whose tables differ are not drawn from one stack: what was
/// laid out for the one must not serve the other.
#[test]
fn the_table_is_part_of_what_a_stack_is() {
    let roman = stack(&[("House", facts(0, true, None))]).fingerprint();
    let swiss = stack(&[("House", facts(0, false, None))]).fingerprint();
    assert_ne!(roman, swiss);
    assert_eq!(
        roman,
        stack(&[("House", facts(0, true, None))]).fingerprint()
    );
}
