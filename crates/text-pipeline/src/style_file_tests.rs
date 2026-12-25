//! Issue #474 — the bold and italic files of a family are loaded when a
//! document needs them, so what a page looks like must not depend on which of
//! them happen to be there. With the shipped faces.

use crate::{FontId, FontStack, LoadedFont, Script, Synthesis};
use std::collections::HashMap;
use std::sync::Arc;

const SERIF: &str = "liberation-serif";
const FILES: [(&str, &str); 4] = [
    (SERIF, "LiberationSerif-Regular"),
    ("liberation-serif:bold", "LiberationSerif-Bold"),
    ("liberation-serif:italic", "LiberationSerif-Italic"),
    ("liberation-serif:bold-italic", "LiberationSerif-BoldItalic"),
];

/// The faces named, as the shell loads them, and Liberation Sans behind them.
fn stack(ids: &[&str]) -> FontStack {
    let face = |id: &str, file: &str| {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ts/public/fonts");
        let bytes = std::fs::read(format!("{dir}/{file}.ttf")).expect("a shipped font");
        let face = LoadedFont::parse(id.to_string(), bytes).expect("parse");
        (id.to_string(), Arc::new(face))
    };
    let faces: HashMap<FontId, Arc<LoadedFont>> = FILES
        .iter()
        .filter(|(id, _)| ids.contains(id))
        .map(|&(id, file)| face(id, file))
        .chain([face("sans", "LiberationSans-Regular")])
        .collect();
    FontStack::from_faces(faces, "sans").with_priority(Script::Latin, &["sans"])
}

/// The face and the made-up styles of Times New Roman text.
fn times(stack: &FontStack, bold: bool, italic: bool) -> (String, Synthesis) {
    let r = stack
        .resolve_detailed(Script::Latin, Some("Times New Roman"), bold, italic)
        .expect("a face");
    (r.id.clone(), r.synthesis)
}

#[test]
fn each_style_of_a_substituted_family_has_its_own_file() {
    let all = stack(&FILES.map(|(id, _)| id));
    for (style, (id, _)) in [(false, false), (true, false), (false, true), (true, true)]
        .into_iter()
        .zip(FILES)
    {
        let expected = (id.to_string(), Synthesis::default());
        assert_eq!(times(&all, style.0, style.1), expected, "{style:?}");
    }
}

/// While a file is missing its text is thickened / slanted from the nearest
/// one, never from a file with a style the text does not have.
#[test]
fn a_missing_style_is_made_up_from_the_nearest_file() {
    let regular = stack(&[SERIF]);
    let made_up = |faux_bold, faux_italic| Synthesis {
        faux_bold,
        faux_italic,
    };
    assert_eq!(
        times(&regular, true, false),
        (SERIF.into(), made_up(true, false))
    );
    assert_eq!(
        times(&regular, true, true),
        (SERIF.into(), made_up(true, true))
    );
    let italic = stack(&[
        SERIF,
        "liberation-serif:italic",
        "liberation-serif:bold-italic",
    ]);
    assert_eq!(
        times(&italic, true, false),
        (SERIF.into(), made_up(true, false))
    );
}

/// U+F001 is in the italic file alone. Which text has loaded that file must
/// not decide whether the character is drawn: nothing draws it.
#[test]
fn a_character_only_a_style_file_has_is_drawn_by_none() {
    let odd = '\u{F001}';
    let with = stack(&[SERIF, "liberation-serif:italic"]);
    let italic = with.face("liberation-serif:italic").expect("loaded");
    assert!(italic.covers(odd));
    for (stack, what) in [(&with, "loaded"), (&stack(&[SERIF]), "not loaded")] {
        assert!(stack.resolve_covering(odd).is_none(), "{what}");
        for italic in [false, true] {
            let cluster = stack.resolve_cluster("\u{F001}", false, italic);
            assert!(cluster.is_none(), "{what}, italic: {italic}");
        }
    }
    /* Of a family with no regular face the styled file is all there is. */
    let alone = stack(&["liberation-serif:italic"]);
    let (id, _) = alone.resolve_covering(odd).expect("the italic file");
    assert_eq!(id, "liberation-serif:italic");
}

#[test]
fn a_family_is_known_by_its_regular_face() {
    let all = stack(&FILES.map(|(id, _)| id));
    for (id, _) in FILES {
        assert_eq!(all.regular_face(id), SERIF);
    }
    assert_eq!(all.regular_face("sans"), "sans");
    assert_eq!(all.regular_face("no-such-face"), "no-such-face");
    let bold = stack(&["liberation-serif:bold", "liberation-serif:bold-italic"]);
    for id in ["liberation-serif:bold", "liberation-serif:bold-italic"] {
        assert_eq!(bold.regular_face(id), "liberation-serif:bold", "nearest");
    }
}

/// Caladea's italic file has no "ș" (Romanian), its regular one does: the
/// letter stays in the family, slanted, and is not taken from Liberation Sans.
#[test]
fn what_a_style_file_lacks_its_regular_face_draws() {
    let face = |id: &str, file: &str| {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ts/public/fonts");
        let bytes = std::fs::read(format!("{dir}/{file}.ttf")).expect("a shipped font");
        let face = LoadedFont::parse(id.to_string(), bytes).expect("parse");
        (id.to_string(), Arc::new(face))
    };
    let faces: HashMap<FontId, Arc<LoadedFont>> = [
        face("caladea", "Caladea-Regular"),
        face("caladea:italic", "Caladea-Italic"),
        face("sans", "LiberationSans-Regular"),
    ]
    .into();
    let fonts = FontStack::from_faces(faces, "sans").with_priority(Script::Latin, &["sans"]);
    let own = |family: &str, italic: bool| {
        let r = fonts.resolve_detailed(Script::Latin, Some(family), false, italic);
        r.expect("a face")
    };
    let italic = own("Cambria", true);
    assert_eq!(italic.id, "caladea:italic");
    assert!(!italic.face.covers('ș') && fonts.face("sans").expect("it").covers('ș'));
    let drawn = fonts
        .resolve_cluster_for(italic.face, "ș", false, true)
        .expect("a face");
    let slanted = Synthesis {
        faux_bold: false,
        faux_italic: true,
    };
    assert_eq!((drawn.id.as_str(), drawn.synthesis), ("caladea", slanted));
    /* A letter the whole family lacks is another's. */
    let hebrew = fonts.resolve_cluster_for(italic.face, "ש", false, true);
    assert_eq!(hebrew.expect("a face").id, "sans");
}
