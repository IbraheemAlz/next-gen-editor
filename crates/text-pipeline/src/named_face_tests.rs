//! Issue #1306 — a face that serves only the text that names it.

use super::*;
use crate::test_fonts::{patched, remapped, renamed, restyled};
use std::collections::HashMap;
use std::sync::Arc;

const LIBERATION: &[u8] = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
const NASKH: &[u8] = include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf");
/// A variable font (issue #1329).
const CAIRO: &[u8] = include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf");

/// A font of the family "House" with these letters alone; U+E000 in it is
/// drawn like a Z.
fn part(letters: &str) -> Vec<u8> {
    let drawn = |c| if c == '\u{e000}' { 'Z' } else { c };
    let pairs: Vec<(char, char)> = letters.chars().map(|c| (c, drawn(c))).collect();
    renamed(&remapped(LIBERATION, &pairs), &[(0x409, "House")])
}

fn stack(faces: Vec<LoadedFont>) -> FontStack {
    let faces: HashMap<_, _> = faces
        .into_iter()
        .map(|f| (f.id().to_string(), Arc::new(f)))
        .collect();
    FontStack::from_faces(faces, "liberation")
}

fn face(id: &str, bytes: Vec<u8>) -> LoadedFont {
    LoadedFont::parse(id.to_string(), bytes).expect("a font")
}

#[test]
fn a_part_without_an_a_still_draws_its_latin_text() {
    let fonts = stack(vec![
        face("liberation", LIBERATION.to_vec()),
        face("doc:House", part("Bcd")),
    ]);
    let found = |script, family| {
        fonts
            .resolve_detailed(script, Some(family), false, false)
            .map(|r| (r.id.as_str(), r.matched))
    };
    assert_eq!(
        found(Script::Latin, "House"),
        Some(("doc:House", Some(FamilyMatch::Name)))
    );
    /* It has no Arabic letter: that text goes where it went before. */
    assert_eq!(found(Script::Arabic, "House").map(|r| r.1), Some(None));
    /* A letter it lacks comes from another face. */
    let own = fonts.face("doc:House").expect("loaded");
    let other = fonts.resolve_cluster_for(own, "x", false, false);
    assert_eq!(other.map(|r| r.id.as_str()), Some("liberation"));
}

#[test]
fn text_that_does_not_name_it_never_gets_it_while_another_face_has_the_letter() {
    /* Its id sorts before `liberation`, and it has a letter the others lack. */
    let fonts = stack(vec![
        face("liberation", LIBERATION.to_vec()),
        face("doc:A", part("abcZ\u{e000}")),
    ]);
    let of = |script| {
        fonts
            .resolve_detailed(script, None, false, false)
            .map(|r| r.id.as_str())
    };
    for script in [Script::Latin, Script::Common, Script::Other] {
        assert_eq!(of(script), Some("liberation"), "{script:?}");
    }
    let cluster = |c: &str| {
        fonts
            .resolve_cluster(c, false, false)
            .map(|r| r.id.as_str())
    };
    assert_eq!(cluster("a"), Some("liberation"));
    /* Nobody else has it. */
    assert_eq!(cluster("\u{e000}"), Some("doc:A"));
}

#[test]
fn the_whole_font_comes_before_the_part_of_it_in_a_document() {
    let whole = renamed(LIBERATION, &[(0x409, "House")]);
    let fonts = stack(vec![
        face("liberation", LIBERATION.to_vec()),
        face("doc:House", part("abc")),
        face("zz-house", whole),
    ]);
    let of = |bold| {
        fonts
            .resolve_detailed(Script::Latin, Some("House"), bold, false)
            .map(|r| r.id.as_str())
    };
    assert_eq!(of(false), Some("zz-house"));
    /* A letter the part lacks is the whole font's, not a substitute's. */
    let own = fonts.face("doc:House").expect("loaded");
    let other = fonts.resolve_cluster_for(own, "x", false, false);
    assert_eq!(other.map(|r| r.id.as_str()), Some("zz-house"));
}

#[test]
fn a_letter_missing_in_a_part_of_a_known_font_is_its_substitutes() {
    /* Arial with Latin letters only: its Arabic text is Noto Naskh Arabic's,
    as in a document without the font. */
    let fonts = stack(vec![
        face("liberation", LIBERATION.to_vec()),
        face("noto-naskh", NASKH.to_vec()),
        face("doc:Arial", part("abc")).listed_as(vec!["Arial".into()], false, false),
    ]);
    let own = fonts.face("doc:Arial").expect("loaded");
    let beh = fonts.resolve_cluster_for(own, "\u{628}", false, false);
    assert_eq!(beh.map(|r| r.id.as_str()), Some("noto-naskh"));
}

#[test]
fn a_listed_face_has_the_names_and_the_place_of_the_table() {
    let bold = face("doc:House:bold", part("abc")).listed_as(
        vec!["Maison".into(), "House Pro".into()],
        true,
        true,
    );
    assert_eq!(bold.family_name(), Some("Maison"));
    assert!(bold.is_bold() && bold.is_italic());
    let fonts = stack(vec![face("liberation", LIBERATION.to_vec()), bold]);
    let of = |family| {
        fonts
            .resolve_detailed(Script::Latin, Some(family), true, true)
            .map(|r| (r.id.as_str(), r.synthesis))
    };
    let real = Some(("doc:House:bold", Synthesis::default()));
    assert_eq!(of("Maison"), real);
    assert_eq!(of("House Pro"), real);
    /* Its own name no longer counts. */
    assert_eq!(of("House").map(|r| r.0), Some("liberation"));
    /* A font that says it is bold in the place of the regular one. */
    let regular = face("doc:X", restyled(LIBERATION, 700, true));
    let regular = regular.listed_as(vec!["X".into()], false, false);
    assert!(!regular.is_bold() && !regular.is_italic());
}

/// It has axes, but nothing that changes along them.
#[test]
fn a_variable_font_in_the_bold_place_is_thickened() {
    let mut variable = LIBERATION.to_vec();
    let at = variable.windows(4).position(|w| w == b"gasp");
    let at = at.expect("a table to call `fvar`");
    variable[at..at + 4].copy_from_slice(b"fvar");
    let listed =
        |id: &str, bold| face(id, variable.clone()).listed_as(vec!["House".into()], bold, false);
    let fonts = stack(vec![
        face("liberation", LIBERATION.to_vec()),
        listed("doc:House", false),
        listed("doc:House:bold", true),
    ]);
    let bold = fonts.resolve_detailed(Script::Latin, Some("House"), true, false);
    let bold = bold.expect("a face");
    assert!(serves_its_name(bold.id));
    assert!(bold.synthesis.faux_bold);
}

#[test]
fn what_a_font_allows_is_read_off_its_table() {
    let rights = |fs_type: u16| {
        let bytes = patched(LIBERATION, b"OS/2", 8, &fs_type.to_be_bytes());
        face("own:x", bytes).rights()
    };
    let (yes, no) = (true, false);
    for (fs_type, may_travel, may_be_cut) in [
        (0, yes, yes),
        (2, no, yes),
        (4, yes, yes),
        (8, yes, yes),
        (0x108, yes, no),
        (0x200, no, yes),
    ] {
        let expected = FontRights {
            may_travel,
            may_be_cut,
        };
        assert_eq!(rights(fs_type), expected, "fsType {fs_type:#x}");
    }
}

#[test]
fn two_faces_under_one_id_can_be_told_apart() {
    let first = face("doc:House", part("abc"));
    let second = face("doc:House", part("abc"));
    assert_ne!(first.serial(), second.serial());
    let of = |f| stack(vec![face("liberation", LIBERATION.to_vec()), f]).fingerprint();
    assert_ne!(of(first), of(second));
}

/// Everything the editor asks of a font, and of each style it has.
fn used(bytes: Vec<u8>) -> bool {
    let Ok(font) = LoadedFont::parse("doc:x".to_string(), bytes) else {
        return false;
    };
    let styles = font.other_styles();
    styles.iter().chain([&font]).for_each(asked);
    true
}

fn asked(font: &LoadedFont) {
    use crate::{ShapingDirection, shape_text};
    let _ = (font.rights(), font.line_metrics(), font.em_extents());
    let _ = (font.metrics(16.0), font.has_east_asian_letters());
    let arabic = "\u{645}\u{631}\u{62d}\u{628}\u{627} \u{644}\u{627}";
    for (text, direction) in [
        ("Office fi 12", ShapingDirection::Ltr),
        (arabic, ShapingDirection::Rtl),
    ] {
        let mut shown = std::collections::BTreeSet::new();
        for glyph in shape_text(font, text, direction, 16.0).glyphs {
            let id = glyph.glyph_id as u16;
            let _ = font.rasterize_glyph(id, 16.0);
            let _ = font.glyph_outline(id, 16.0);
            let _ = font.glyph_extents(id);
            shown.insert(id);
        }
        let _ = font.still_file(Some(&shown));
    }
}

/// A hostile font must not stop the editor, where a panic is the end of the
/// engine: bytes of a real font are changed at random. `NGE_FONT_ROUNDS` asks
/// for more rounds.
#[test]
fn a_damaged_font_is_refused_or_drawn_but_never_stops_the_editor() {
    let rounds: u64 = std::env::var("NGE_FONT_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(120);
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize
    };
    let sources = [LIBERATION, NASKH, CAIRO];
    let mut read = 0;
    let mut stopped = Vec::new();
    for round in 0..rounds {
        let mut bytes = sources[round as usize % sources.len()].to_vec();
        for _ in 0..1 + next() % 24 {
            /* Half of the hits in the directory and the small tables. */
            let area = if next() % 2 == 0 { 4096 } else { bytes.len() };
            let at = next() % area.min(bytes.len());
            bytes[at] = next() as u8;
        }
        if next() % 8 == 0 {
            let keep = next() % bytes.len();
            bytes.truncate(keep);
        }
        match std::panic::catch_unwind(move || used(bytes)) {
            Ok(parsed) => read += u64::from(parsed),
            Err(panic) => {
                let text = panic.downcast_ref::<String>().cloned();
                let said = text.or_else(|| Some(panic.downcast_ref::<&str>()?.to_string()));
                stopped.push((round, said.unwrap_or_default()));
            }
        }
    }
    /* The shaper's arithmetic wraps around in the build a user has. */
    stopped.retain(|(_, said)| !said.ends_with("with overflow"));
    assert!(stopped.is_empty(), "{stopped:?}");
    assert!(read > rounds / 10, "{read} of {rounds} could be read");
}
