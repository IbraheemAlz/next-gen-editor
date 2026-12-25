//! Issue #1293 — where a text may be cut without changing a letter
//! ([`ShapedGlyph::ends_clean`], [`ShapedGlyph::begins_clean`]).

use super::*;
use crate::joined_across;

const LTR: ShapingDirection = ShapingDirection::Ltr;
const RTL: ShapingDirection = ShapingDirection::Rtl;

/// Text with every kind of neighbour that changes a letter.
const LATIN: [&str; 16] = [
    "a",
    "fi",
    "ffl",
    "ti",
    "tt",
    "W",
    "AV",
    "To",
    "r,",
    "1",
    "/",
    ".",
    "e\u{0301}",
    "ffi",
    "\u{00A0}",
    "x",
];
const ARABIC: [&str; 16] = [
    "\u{0628}",
    "\u{0633}",
    "\u{0644}\u{0627}",
    "\u{0645}\u{064E}",
    "\u{0649}",
    "\u{0640}\u{0640}\u{0640}",
    "\u{0661}",
    "\u{060C}",
    "\u{0627}",
    "\u{0648}",
    "\u{062F}",
    "\u{0631}",
    "\u{0647}",
    "\u{0627}\u{0644}\u{0644}\u{0647}",
    "\u{0645}\u{062D}\u{0645}\u{062F}",
    " ",
];

type Glyph = (u32, u32, f32, f32, f32);

/// The glyphs of `text`, whose bytes stand behind `behind` others, in the
/// order of the text.
fn shaped(font: &LoadedFont, text: &str, direction: ShapingDirection, behind: usize) -> Vec<Glyph> {
    let run = shape_text(font, text, direction, 24.0);
    let glyph = |g: &ShapedGlyph| {
        let at = g.cluster + behind as u32;
        (g.glyph_id, at, g.x_advance, g.x_offset, g.y_offset)
    };
    let mut glyphs: Vec<Glyph> = run.glyphs.iter().map(glyph).collect();
    if direction == RTL {
        glyphs.reverse();
    }
    glyphs
}

/// Each side that is called clean is shaped by itself: the glyphs of the
/// whole.
#[test]
fn a_clean_side_looks_the_same_alone() {
    let faces: [(&str, &[u8]); 5] = [
        (
            "liberation",
            include_bytes!("../../../ts/public/fonts/LiberationSans-Regular.ttf"),
        ),
        (
            "carlito",
            include_bytes!("../../../ts/public/fonts/Carlito-Regular.ttf"),
        ),
        (
            "amiri",
            include_bytes!("../../../ts/public/fonts/Amiri-Regular.ttf"),
        ),
        (
            "scheherazade",
            include_bytes!("../../../ts/public/fonts/ScheherazadeNew-Regular.ttf"),
        ),
        (
            "noto-naskh",
            include_bytes!("../../../ts/public/fonts/NotoNaskhArabic-Regular.ttf"),
        ),
    ];
    let mut state = 0x1293_u64;
    let mut below = |n: usize| {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        ((state.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize) % n
    };
    let (mut places, mut ends, mut begins) = (0, 0, 0);
    for (id, bytes) in faces {
        let font = LoadedFont::parse(id.into(), bytes.to_vec()).expect("a font");
        for case in 0..80 {
            let (from, direction) = match case % 2 {
                0 => (&LATIN, LTR),
                _ => (&ARABIC, RTL),
            };
            /* Every fourth without a letter in front, some without any. */
            let signs = ["1", ".", "\u{060C}", "\u{0640}"][below(4)];
            let mut text = signs.repeat([0, 0, 0, 3][below(4)]);
            for _ in 0..[0, 14, 14, 14][below(4)] {
                text.push_str(from[below(from.len())]);
            }
            let whole = shaped(&font, &text, direction, 0);
            let run = shape_text(&font, &text, direction, 24.0);
            let mut stops: Vec<&ShapedGlyph> = run.glyphs.iter().collect();
            stops.sort_by_key(|g| g.cluster);
            stops.dedup_by_key(|g| g.cluster);
            for stop in stops.into_iter().filter(|g| g.cluster > 0) {
                places += 1;
                let at = stop.cluster as usize;
                let here = whole.partition_point(|g| (g.1 as usize) < at);
                if stop.ends_clean {
                    ends += 1;
                    let alone = shaped(&font, &text[..at], direction, 0);
                    assert_eq!(alone, whole[..here], "{id}: {text:?} up to {at}");
                }
                if stop.begins_clean {
                    begins += 1;
                    let alone = shaped(&font, &text[at..], direction, at);
                    assert_eq!(alone, whole[here..], "{id}: {text:?} from {at}");
                }
            }
        }
    }
    println!("{places} places, {ends} clean ends, {begins} clean beginnings");
    assert!(ends * 2 > places && begins * 3 > places);
}

/// A text without a letter is set by other rules: the full stop behind a word
/// is not the one that stands alone.
#[test]
fn a_sign_goes_by_the_letters_of_its_text() {
    let bytes = include_bytes!("../../../ts/public/fonts/Amiri-Regular.ttf");
    let font = LoadedFont::parse("amiri".into(), bytes.to_vec()).expect("a font");
    assert_ne!(
        shaped(&font, "a.", LTR, 0)[1],
        shaped(&font, ".", LTR, 1)[0]
    );
    let run = shape_text(&font, "a.b", LTR, 24.0);
    let flags = |k: usize| (run.glyphs[k].ends_clean, run.glyphs[k].begins_clean);
    assert_eq!((flags(1), flags(2)), ((true, false), (true, true)));
    let run = shape_text(&font, "..b", LTR, 24.0);
    let flags = |k: usize| (run.glyphs[k].ends_clean, run.glyphs[k].begins_clean);
    assert_eq!((flags(1), flags(2)), ((false, false), (false, true)));
}

#[test]
fn letters_join_across_a_border() {
    let border = |in_front: &str, behind: &str| {
        let at = joined_across(&[in_front, behind].concat(), in_front.len())?;
        Some(at - in_front.len())
    };
    let (beh, alef, fatha) = ("\u{0628}", "\u{0627}", "\u{064E}");
    assert_eq!(border(beh, beh), Some(0));
    assert_eq!(border(beh, alef), Some(0));
    assert_eq!(border(beh, "\u{0640}"), Some(0));
    assert_eq!(border("\u{1820}", "\u{1820}"), Some(0), "Mongolian");
    assert_eq!(border("\u{0715}", "\u{0710}"), Some(0), "dalath, alaph");
    /* Over the marks, whichever side they are on. */
    assert_eq!(border("\u{0628}\u{064E}", beh), Some(0));
    assert_eq!(border(beh, "\u{064E}\u{0628}"), Some(fatha.len()));
    for (in_front, behind) in [
        (alef, beh),
        ("a", "b"),
        (beh, "a"),
        ("1", beh),
        (beh, "\u{FFFC}"),
        (beh, fatha),
        ("", beh),
        (beh, ""),
    ] {
        assert_eq!(border(in_front, behind), None, "{in_front:?} {behind:?}");
    }
}
