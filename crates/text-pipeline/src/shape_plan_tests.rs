//! Issue #1287 — what a face says about a kind of text is read out of its
//! tables once. Counted in plans made, not in seconds.

use super::*;

const LTR: ShapingDirection = ShapingDirection::Ltr;
const RTL: ShapingDirection = ShapingDirection::Rtl;

fn face(id: &str, bytes: &[u8]) -> LoadedFont {
    LoadedFont::parse(id.into(), bytes.to_vec()).expect("a font")
}

fn amiri() -> LoadedFont {
    let bytes = include_bytes!("../../../ts/public/fonts/Amiri-Regular.ttf");
    face("amiri", bytes)
}

type Glyph = (u32, u32, f32, f32, f32);

fn glyphs(run: &ShapedRun) -> Vec<Glyph> {
    let glyph = |g: &ShapedGlyph| (g.glyph_id, g.cluster, g.x_advance, g.x_offset, g.y_offset);
    run.glyphs.iter().map(glyph).collect()
}

/// What `rustybuzz::shape`, which reads the tables anew each time, makes of
/// `text` at 24 px.
fn read_anew(
    font: &LoadedFont,
    text: &str,
    direction: ShapingDirection,
    context: ShapeContext<'_>,
) -> Vec<Glyph> {
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.set_direction(match direction {
        ShapingDirection::Ltr => Direction::LeftToRight,
        ShapingDirection::Rtl => Direction::RightToLeft,
    });
    let features = switched_off(&context, text.len() as u32);
    let shaped = rustybuzz::shape(font.face_rustybuzz(), &features, buffer);
    let scale = 24.0 / font.face_rustybuzz().units_per_em() as f32;
    let all = shaped.glyph_infos().iter().zip(shaped.glyph_positions());
    all.map(|(info, pos)| {
        let [x, dx, dy] = [pos.x_advance, pos.x_offset, pos.y_offset].map(|v| v as f32 * scale);
        (info.glyph_id, info.cluster, x, dx, dy)
    })
    .collect()
}

/// A word whose letters all look different is shaped letter by letter: its
/// face is asked what applies to such a text once, and every glyph is the one
/// the shaper makes alone.
#[test]
fn a_plan_is_made_once_for_a_kind_of_text() {
    let font = amiri();
    let (seen, waw) = ("\u{0628}\u{0633}", "\u{0644}\u{0627}\u{0648}");
    PLANS_MADE.set(0);
    for round in 0..50 {
        for text in ["f", "ffi", "AV", "12", ".", seen, waw] {
            for direction in [LTR, RTL] {
                for (apart, unkerned) in [(false, false), (true, false), (true, true)] {
                    let whole = [0..text.len() as u32];
                    let of = |on: bool| if on { &whole[..] } else { &[] };
                    let context = ShapeContext {
                        no_ligatures: of(apart),
                        no_kerning: of(unkerned),
                        ..ShapeContext::default()
                    };
                    let run = shape_text_in_context(&font, text, direction, 24.0, context);
                    let alone = read_anew(&font, text, direction, context);
                    assert_eq!(glyphs(&run), alone, "{text:?}, {direction:?}, {round}");
                }
            }
        }
    }
    /* Latin, Arabic and no letter, both directions, three sets of features:
    whatever number of texts. */
    assert_eq!(PLANS_MADE.get(), 18);
}

/// More kinds of text than a face keeps plans for: what is made anew is what
/// was thrown away, and the glyphs stay the same.
#[test]
fn a_plan_that_was_dropped_is_made_again() {
    let font = amiri();
    let letters = [
        "a", "\u{0628}", "\u{03B1}", "\u{0431}", "\u{05D0}", "1", "\u{0E01}",
    ];
    let texts: Vec<_> = letters.iter().flat_map(|&t| [(t, LTR), (t, RTL)]).collect();
    let all = |unkerned: bool| {
        for &(text, direction) in &texts {
            for apart in [false, true] {
                let whole = [0..text.len() as u32];
                let of = |on: bool| if on { &whole[..] } else { &[] };
                let context = ShapeContext {
                    no_ligatures: of(apart),
                    no_kerning: of(unkerned),
                    ..ShapeContext::default()
                };
                let run = shape_text_in_context(&font, text, direction, 24.0, context);
                assert_eq!(glyphs(&run), read_anew(&font, text, direction, context));
            }
        }
    };
    PLANS_MADE.set(0);
    for _ in 0..3 {
        all(false);
        all(true);
        let kept = font.shape_plans().0.lock().expect("no panic").len();
        assert_eq!(kept, KEPT_PLANS);
    }
    assert!(texts.len() * 4 > KEPT_PLANS && PLANS_MADE.get() > texts.len() * 4);
}

/// Features of a part of a text say where that part is: their plan serves no
/// other text and is not kept.
#[test]
fn features_of_a_part_of_a_text_stay_with_it() {
    let carlito = include_bytes!("../../../ts/public/fonts/Carlito-Regular.ttf");
    let font = face("carlito", carlito);
    let unkerned = |range: Range<u32>| {
        let ranges = [range];
        let context = ShapeContext {
            no_kerning: &ranges,
            ..ShapeContext::default()
        };
        let run = shape_text_in_context(&font, "AVAVAV", LTR, 24.0, context);
        assert_eq!(glyphs(&run), read_anew(&font, "AVAVAV", LTR, context));
        glyphs(&run)
    };
    assert_ne!(unkerned(0..2), unkerned(4..6));
    assert_eq!(unkerned(0..2), unkerned(0..2));
    assert!(font.shape_plans().0.lock().expect("no panic").is_empty());
}
