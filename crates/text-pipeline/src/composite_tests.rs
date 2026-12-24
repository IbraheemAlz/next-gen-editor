//! Issue #1435 — over a font built of a few letters.

use super::*;
use crate::test_fonts::{patched, with_table};
use crate::{LoadedFont, OutlineCmd};

const SANS: &[u8] = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");

/// Liberation Sans with other letters: `letters[i]` says what the letter `i` is
/// made of, a triangle when of nothing. All others are empty.
fn font(letters: &[Vec<u16>]) -> Vec<u8> {
    let words = |values: &[u16]| -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| value.to_be_bytes())
            .collect()
    };
    let mut glyf: Vec<u8> = Vec::new();
    let mut places = vec![0u32];
    for parts in letters {
        if parts.is_empty() {
            /* One contour, its box, its last point, no program; three points on
            the line, how far each is from the one before. */
            glyf.extend(words(&[1, 0, 0, 100, 100, 2, 0]));
            glyf.extend([1, 1, 1]);
            glyf.extend(words(&[0, 100, -100i16 as u16, 0, 0, 100]));
        } else {
            glyf.extend(words(&[u16::MAX, 0, 0, 100, 100]));
            for (i, part) in parts.iter().enumerate() {
                /* Its place is two words of units; another part follows. */
                let more = if i + 1 < parts.len() { 0x20 } else { 0 };
                glyf.extend(words(&[0x03 | more, *part, 0, 0]));
            }
        }
        glyf.resize(glyf.len().next_multiple_of(4), 0);
        places.push(glyf.len() as u32);
    }
    let glyphs = Face::parse(SANS, 0).expect("a font").number_of_glyphs();
    places.resize(usize::from(glyphs) + 1, glyf.len() as u32);
    let loca: Vec<u8> = places.into_iter().flat_map(u32::to_be_bytes).collect();
    let font = patched(SANS, b"head", 50, &[0, 1]);
    with_table(&with_table(&font, b"glyf", &glyf), b"loca", &loca)
}

/// So many letters, each made of the next one `times` over.
fn chain(letters: u16, times: usize) -> Vec<Vec<u16>> {
    let parts = |next| if next == letters { 0 } else { times };
    (1..=letters).map(|next| vec![next; parts(next)]).collect()
}

fn read(letters: &[Vec<u16>]) -> Result<LoadedFont, crate::FontError> {
    LoadedFont::parse("f".to_string(), font(letters))
}

#[test]
fn the_letters_of_a_letter_are_counted_with_theirs() {
    let made = |letters: &[Vec<u16>]| {
        let file = font(letters);
        let face = Face::parse(&file, 0).expect("a font");
        let first = counted(&face).expect("within the limits")[0];
        first.map(|made| (made.letters, made.depth))
    };
    assert_eq!(made(&chain(1, 0)), Some((1, 1)));
    /* 1 + 2 + 4 + 8 */
    assert_eq!(made(&chain(4, 2)), Some((15, 4)));
    /* Of a triangle, of a letter with two, and of one the font does not have. */
    let mixed = [vec![2, 1, u16::MAX], vec![2, 2], vec![]];
    assert_eq!(made(&mixed), Some((6, 3)));

    /* The eight are what is drawn. */
    let outline = read(&chain(4, 2)).expect("a font").glyph_outline(0, 16.0);
    let outline = outline.expect("an outline");
    let ends = outline.iter().filter(|c| matches!(c, OutlineCmd::Close));
    assert_eq!(ends.count(), 8);
}

#[test]
fn a_font_with_a_letter_past_the_limits_is_not_taken() {
    assert!(read(&chain(8, 2)).is_ok(), "255 letters");
    assert!(read(&chain(9, 2)).is_err(), "511");
    assert!(read(&chain(33, 2)).is_err(), "it was never read to its end");
    let deepest = MAX_DEPTH as u16;
    assert!(read(&chain(deepest, 1)).is_ok());
    assert!(read(&chain(deepest + 1, 1)).is_err());
    assert!(read(&[vec![0]]).is_err(), "inside itself");
    assert!(read(&chain(2, MAX_LETTERS as usize)).is_err());
}
