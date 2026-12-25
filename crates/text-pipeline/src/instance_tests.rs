//! Issue #1329 — the styles inside a variable font. Cairo is one: axes of weight
//! (200 to 1000) and slant (11 degrees to either side).

use super::*;
use crate::script::Script;
use crate::test_fonts::{patched, renamed, restyled, sfnt_table, with_table};
use crate::{FontStack, Synthesis, first_strong_direction, shape_text};
use std::collections::HashMap;
use std::sync::Arc;

const CAIRO: &[u8] = include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf");
const LIBERATION: &[u8] = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");

fn face(id: &str, bytes: &[u8]) -> LoadedFont {
    LoadedFont::parse(id.to_string(), bytes.to_vec()).expect("a font")
}

/// The face and its other styles, as the engine takes them.
fn stack(faces: Vec<LoadedFont>) -> FontStack {
    let mut all = HashMap::new();
    for face in faces {
        for style in face.other_styles() {
            all.insert(style.id().to_string(), Arc::new(style));
        }
        all.insert(face.id().to_string(), Arc::new(face));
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

fn style(face: &LoadedFont, id: &str) -> LoadedFont {
    let mut styles = face.other_styles().into_iter();
    styles.find(|f| f.id() == id).expect("the style")
}

/// What HarfBuzz 12 gives for the file at `wght` 700 and `slnt` -11 (`hb-shape
/// --variations`): kerning with it, which changes along the axes too.
#[test]
fn bold_text_has_the_widths_of_the_axis_of_weight() {
    let cairo = face("cairo", CAIRO);
    let regular = [675, 502, 836, 527, 532, 341, 515];
    let bold = [667, 523, 846, 543, 549, 351, 533];
    let italic = [676, 501, 837, 528, 533, 344, 514];
    let both = [668, 524, 847, 544, 550, 356, 533];
    assert_eq!(widths(&cairo, "Hamburg"), regular);
    assert_eq!(widths(&style(&cairo, "cairo:bold"), "Hamburg"), bold);
    assert_eq!(widths(&style(&cairo, "cairo:italic"), "Hamburg"), italic);
    assert_eq!(widths(&style(&cairo, "cairo:bold-italic"), "Hamburg"), both);
    let salam = [701, 697, 417, 352, 578, 218, 665, 723, 945, 317, 313];
    let mut arabic = widths(&style(&cairo, "cairo:bold"), "السلام عليكم");
    arabic.sort_unstable();
    let mut wanted = salam.to_vec();
    wanted.sort_unstable();
    assert_eq!(arabic, wanted);
}

#[test]
fn what_is_drawn_and_measured_stands_at_the_same_place() {
    let cairo = face("cairo", CAIRO);
    let bold = style(&cairo, "cairo:bold");
    assert_eq!((bold.weight(), bold.is_italic()), (700, false));
    assert!(bold.is_bold() && !cairo.is_bold());
    assert_eq!(bold.style_of(), Some("cairo"));
    assert_eq!(cairo.style_of(), None);
    assert!(cairo.coords().is_empty(), "the file opens at 400");
    assert_eq!(bold.coords().len(), 2);
    /* The same file, once. */
    assert!(Arc::ptr_eq(&cairo.shared_data(), &bold.shared_data()));
    let h = cairo.glyph_id('H').expect("a letter");
    let ink = |face: &LoadedFont| {
        let mask = face.rasterize_glyph(h, 200.0).expect("a mask");
        mask.alpha.iter().map(|&a| u64::from(a)).sum::<u64>()
    };
    assert!(ink(&bold) * 10 > ink(&cairo) * 14, "a bold H has more ink");
    let advance = |face: &LoadedFont| face.glyph_metrics('H', 1000.0).expect("H").advance_width;
    assert_eq!((advance(&cairo), advance(&bold)), (675.0, 667.0));
    assert_eq!(bold.widths_em1000()[usize::from(h)], 667.0);
    /* The upright stem of a slanted H leans to the right. */
    let slanted = style(&cairo, "cairo:italic");
    assert!(slanted.is_italic() && !slanted.is_bold());
    let top = |face: &LoadedFont| {
        let points = face.glyph_outline(h, 1000.0).expect("an outline");
        let mut on = points.into_iter().filter_map(|c| match c {
            crate::OutlineCmd::MoveTo(p) | crate::OutlineCmd::LineTo(p) => Some(p),
            _ => None,
        });
        on.by_ref()
            .filter(|p| p[1] > 500.0)
            .map(|p| p[0])
            .fold(f32::MAX, f32::min)
    };
    assert!(top(&slanted) > top(&cairo) + 80.0);
}

#[test]
fn a_bold_run_takes_the_axis_and_nothing_is_thickened() {
    let fonts = stack(vec![face("liberation", LIBERATION), face("cairo", CAIRO)]);
    let of = |script, bold, italic| {
        let found = fonts.resolve_detailed(script, Some("Cairo"), bold, italic);
        found.map(|r| (r.id.as_str(), r.synthesis))
    };
    let real = Synthesis::default();
    for script in [Script::Latin, Script::Arabic, Script::Common] {
        assert_eq!(of(script, false, false), Some(("cairo", real)));
        assert_eq!(of(script, true, false), Some(("cairo:bold", real)));
        assert_eq!(of(script, false, true), Some(("cairo:italic", real)));
        assert_eq!(of(script, true, true), Some(("cairo:bold-italic", real)));
    }
    assert_eq!(fonts.regular_face("cairo:bold"), "cairo");
}

/// A family's own bold file is drawn by its maker: it comes before the axis,
/// whatever the two are called.
#[test]
fn a_bold_file_comes_before_the_axis() {
    let file = renamed(&restyled(LIBERATION, 700, false), &[(0x409, "Cairo")]);
    let fonts = stack(vec![
        face("liberation", LIBERATION),
        face("own:1", CAIRO),
        face("own:2", &file),
    ]);
    let bold = fonts.resolve_detailed(Script::Latin, Some("Cairo"), true, false);
    assert_eq!(bold.map(|r| r.id.as_str()), Some("own:2"));
}

/// LibreOffice puts one variable font into the places of the regular and the
/// bold face.
#[test]
fn one_file_in_the_places_of_two_styles_is_both() {
    let listed =
        |id: &str, bold, italic| face(id, CAIRO).listed_as(vec!["House".into()], bold, italic);
    let regular = listed("doc:House", false, false);
    let bold = listed("doc:House:bold", true, false);
    assert_eq!((regular.weight(), bold.weight()), (400, 700));
    assert_eq!(bold.id(), "doc:House:bold");
    assert_eq!(bold.family_name(), Some("House"));
    assert_eq!(bold.style_of(), None, "a file was loaded as this one");
    assert_eq!(widths(&bold, "H"), [667]);
    let both = listed("doc:House:bold-italic", true, true);
    assert_eq!((both.is_bold(), both.is_italic()), (true, true));
    /* Without the axis of slant: its bold, and the slant is made. */
    let (fvar, _) = sfnt_table(CAIRO, b"fvar").expect("axes");
    let at = CAIRO[fvar..].windows(4).position(|w| w == b"slnt");
    let upright = patched(CAIRO, b"fvar", at.expect("slant"), b"SLNT");
    let near = face("doc:X", &upright).listed_as(vec!["X".into()], true, true);
    assert_eq!((near.is_bold(), near.is_italic()), (true, false));
    assert_eq!(face("doc:X", &upright).other_styles().len(), 1);
}

/// Noto Sans SC opens at weight 100 and calls that "Noto Sans SC Thin".
#[test]
fn a_font_that_opens_in_its_thinnest_draws_plain_text_plain() {
    let (fvar, _) = sfnt_table(CAIRO, b"fvar").expect("axes");
    let at = CAIRO[fvar..].windows(4).position(|w| w == b"wght");
    let opens_at = |weight: i32| {
        let bytes = (weight << 16).to_be_bytes();
        patched(CAIRO, b"fvar", at.expect("weight") + 8, &bytes)
    };
    /* A `name` table of two records: the family, and the one of this style. */
    let mut names: Vec<u8> = Vec::new();
    let records = [(1_u16, "House Thin"), (16, "House")];
    let mut text: Vec<u8> = Vec::new();
    let push = |names: &mut Vec<u8>, values: &[u16]| {
        names.extend(values.iter().flat_map(|v| v.to_be_bytes()));
    };
    push(&mut names, &[0, 2, 30]);
    for (id, name) in records {
        let from = text.len() as u16;
        text.extend(name.encode_utf16().flat_map(u16::to_be_bytes));
        push(
            &mut names,
            &[3, 1, 0x409, id, text.len() as u16 - from, from],
        );
    }
    names.extend(text);
    let thin = restyled(&with_table(&opens_at(200), b"name", &names), 200, false);
    let thin = face("own:1", &thin);
    assert_eq!(thin.weight(), 400);
    assert!(!thin.coords().is_empty());
    assert_eq!(thin.family_name(), Some("House"));
    /* One that opens at 400 keeps the name Windows lists it under. */
    let plain = face("own:1", &with_table(CAIRO, b"name", &names));
    assert_eq!(plain.family_name(), Some("House Thin"));
    /* One that is bold all along its axis has no plain style. */
    let heavy = face("own:1", &restyled(&opens_at(1000), 900, false));
    assert!(heavy.is_bold());
}

/// The measures of a line follow (`MVAR`). Cairo's has those of its caret, which
/// are called others here.
#[test]
fn the_height_of_a_line_follows_the_axes() {
    let (mvar, _) = sfnt_table(CAIRO, b"MVAR").expect("measures");
    assert_eq!(&CAIRO[mvar + 12..mvar + 16], b"hcrn");
    assert_eq!(&CAIRO[mvar + 20..mvar + 24], b"hcrs");
    let named = patched(CAIRO, b"MVAR", 12, b"hasc");
    let named = patched(&named, b"MVAR", 20, b"hcla");
    let (cairo, other) = (face("cairo", CAIRO), face("cairo", &named));
    assert_eq!(cairo.line_metrics(), other.line_metrics(), "at 400");
    let slanted = |face: &LoadedFont| style(face, "cairo:italic").line_metrics();
    assert_eq!(slanted(&cairo), cairo.line_metrics(), "nothing moves");
    assert_ne!(slanted(&other), other.line_metrics());
}

/// A font that asks for too much is drawn as it opens.
#[test]
fn axes_that_cost_too_much_are_not_used() {
    let own = |bytes: &[u8]| face("doc:X", bytes);
    assert_eq!(own(CAIRO).other_styles().len(), 3);
    let none = |bytes: Vec<u8>, what: &str| {
        let font = own(&bytes);
        assert!(font.other_styles().is_empty(), "{what}");
        assert!(font.coords().is_empty(), "{what}");
        let listed = font.listed_as(vec!["X".into()], true, false);
        assert!(!listed.is_bold(), "{what}: it is thickened");
    };
    let get = |at: usize| u32::from_be_bytes(CAIRO[at..at + 4].try_into().unwrap()) as usize;
    /* The number of changes of a letter with many points. */
    let (gvar, _) = sfnt_table(CAIRO, b"gvar").expect("changes");
    let (first, long) = (get(gvar + 16), CAIRO[gvar + 15] & 1 == 1);
    let place = |i: usize| match long {
        true => get(gvar + 20 + 4 * i),
        false => 2 * (get(gvar + 20 + 2 * i) >> 16),
    };
    let ttf = rustybuzz::ttf_parser::Face::parse(CAIRO, 0).expect("a font");
    let files = LetterFiles::of(&ttf).expect("outlines");
    let most = (0..usize::from(ttf.number_of_glyphs()))
        .max_by_key(|&letter| points(files.get(letter)))
        .expect("letters");
    let many = patched(CAIRO, b"gvar", first + place(most), &[0x0f, 0xff]);
    none(many, "4095 changes of every point of a letter");
    /* A width made of 65 535 numbers. */
    let (hvar, _) = sfnt_table(CAIRO, b"HVAR").expect("widths");
    let store = get(hvar + 4);
    let data = store + get(hvar + store + 8);
    none(
        patched(CAIRO, b"HVAR", data + 4, &[0xff, 0xff]),
        "a width of too many regions",
    );
    /* More axes than are read. */
    none(
        patched(CAIRO, b"fvar", 8, &[0, 200]),
        "axes past the end of the table",
    );
}

#[test]
fn a_font_without_axes_has_one_style() {
    let plain = face("liberation", LIBERATION);
    assert!(plain.other_styles().is_empty());
    assert!(plain.stands_in_its_file());
}
