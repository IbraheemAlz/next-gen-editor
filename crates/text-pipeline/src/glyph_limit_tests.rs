//! Issues #1394 / #1395 — a font a document brings along says itself how large
//! its letters and pictures are, and how many names it has.

use crate::test_fonts::{patched, renamed};
use crate::{FontError, LoadedFont};

const SANS: &[u8] = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");

fn font(bytes: Vec<u8>) -> LoadedFont {
    LoadedFont::parse("f".to_string(), bytes).expect("a font")
}

/// Its letters are drawn for an em of 2048 units; in one of 16 an H is 88 em
/// tall, 8 800 px at 100.
#[test]
fn a_letter_too_large_for_a_mask_keeps_its_outline() {
    let units_per_em = 16u16.to_be_bytes();
    let giant = font(patched(SANS, b"head", 18, &units_per_em));
    let refused = |px| matches!(giant.rasterize('H', px), Err(FontError::SizeOutOfRange));
    assert!(refused(100.0));
    let h = giant.face_rustybuzz().glyph_index('H').expect("H").0;
    let outline = giant.glyph_outline(h, 100.0).expect("an outline");
    assert!(outline.len() > 10, "{outline:?}");

    /* What fits is drawn, and a space has nothing that could be too large. */
    let small = giant.rasterize('H', 8.0).expect("a mask");
    assert_eq!(small.alpha.len(), (small.width * small.height) as usize);
    assert!((690..720).contains(&small.height), "{}", small.height);
    assert!(giant.rasterize(' ', 100.0).expect("blank").alpha.is_empty());
}

#[test]
fn a_font_has_so_many_names_and_no_more() {
    let many: Vec<String> = (0..200).map(|i| format!("Family {i}")).collect();
    let mut names = vec![(0x409, "x".repeat(600))];
    names.extend(many.iter().map(|name| (0x409, name.clone())));
    let names: Vec<(u16, &str)> = names.iter().map(|(l, n)| (*l, &**n)).collect();
    let font = font(renamed(SANS, &names));
    assert_eq!(font.family_names(), &many[..64]);
    assert_eq!(font.family_name(), Some("Family 0"));
}
