//! Issue #855 — character spacing, scale and position in the layout. The
//! numbers are Word's rules (see `engine::CharAdvanced`).

use std::collections::HashMap;
use std::sync::Arc;

use text_pipeline::{Alignment, FontStack, LoadedFont, Script, ShapingDirection};

use crate::boxes::{LineBox, ParagraphBox, SpanFx, StyleSpan};
use crate::paragraph::{FontLinePitch, ParagraphConfig, layout_paragraph};

const PX: f32 = 20.0;
const ARABIC: &str = "\u{0628}\u{064E}\u{064A}\u{062A}\u{0646}\u{0627}";

fn fonts() -> FontStack {
    let face = |id: &str, bytes: &[u8]| {
        let font = LoadedFont::parse(id.into(), bytes.to_vec()).expect("font");
        (id.to_string(), Arc::new(font))
    };
    let latin = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
    let amiri = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf");
    let faces = HashMap::from([face("latin", latin), face("amiri", amiri)]);
    FontStack::from_faces(faces, "latin")
        .with_priority(Script::Arabic, &["amiri"])
        .with_priority(Script::Latin, &["latin"])
}

/// `parts` laid out as one paragraph, each part with its effects.
fn lay_out(parts: &[(&str, SpanFx)], max_width: f32, alignment: Alignment) -> ParagraphBox {
    let (text, spans) = styled(parts);
    lay_out_spans(&fonts(), &text, &spans, max_width, alignment)
}

fn styled(parts: &[(&str, SpanFx)]) -> (String, Vec<StyleSpan>) {
    let mut text = String::new();
    let mut spans = Vec::new();
    for &(part, fx) in parts {
        let start = text.len() as u32;
        text.push_str(part);
        spans.push(StyleSpan {
            start,
            end: text.len() as u32,
            px_size: PX,
            color: [0, 0, 0, 255],
            bold: false,
            italic: false,
            underline: engine::UnderlineStyle::None,
            strike: false,
            bg_color: None,
            font_family: None,
            caps_transform: false,
            baseline_shift_px: 0.0,
            cs: None,
            fx,
        });
    }
    (text, spans)
}

fn lay_out_spans(
    fonts: &FontStack,
    text: &str,
    spans: &[StyleSpan],
    max_width: f32,
    alignment: Alignment,
) -> ParagraphBox {
    let rtl = text_pipeline::first_strong_direction(text) == Some(ShapingDirection::Rtl);
    layout_paragraph(ParagraphConfig {
        text,
        fonts,
        inline_objects: &[],
        spans,
        base_direction: if rtl {
            ShapingDirection::Rtl
        } else {
            ShapingDirection::Ltr
        },
        max_width,
        line_height: 24.0,
        line_height_exact: false,
        alignment,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: PX,
        tab_stops_px: &[],
        default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
        breaks: Default::default(),
        font_line: Some(FontLinePitch {
            multiple: 1.5,
            at_least: 0.0,
            empty: (0.0, 0.0),
        }),
        hyphenation: None,
    })
}

fn spaced(px: f32) -> SpanFx {
    SpanFx {
        spacing_px: px,
        ..SpanFx::default()
    }
}

fn scaled(x_scale: f32) -> SpanFx {
    SpanFx {
        x_scale,
        ..SpanFx::default()
    }
}

fn raised(raise_px: f32) -> SpanFx {
    SpanFx {
        raise_px,
        ..SpanFx::default()
    }
}

const WIDE: f32 = 4000.0;

fn line(text: &str, fx: SpanFx) -> LineBox {
    lay_out(&[(text, fx)], WIDE, Alignment::Start).lines[0].clone()
}

fn width(l: &LineBox) -> f32 {
    let glyphs = l.runs.iter().flat_map(|r| &r.glyphs);
    glyphs.map(|g| g.x_advance).sum()
}

fn ids(l: &LineBox) -> Vec<u16> {
    let glyphs = l.runs.iter().flat_map(|r| &r.glyphs);
    glyphs.map(|g| g.id).collect()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn spacing_follows_every_character_the_last_one_included() {
    let plain = line("ab cd", SpanFx::default());
    for amount in [3.0, -1.0] {
        let l = line("ab cd", spaced(amount));
        assert!(near(width(&l), width(&plain) + 5.0 * amount), "{amount}");
        assert_eq!(ids(&l), ids(&plain));
    }
}

#[test]
fn no_character_is_condensed_past_its_own_width() {
    for text in ["ab cd", ARABIC] {
        let l = line(text, spaced(-500.0));
        assert!(near(width(&l), 0.0), "{}", width(&l));
        assert_eq!(ids(&l), ids(&line(text, SpanFx::default())));
    }
}

/// The room goes to the letter: a vowel sign in front of it in the run takes none,
/// as in text without spacing, and stays over it (issue #1504).
#[test]
fn a_vowel_sign_takes_no_room_in_spaced_text() {
    let ink = |l: &LineBox| {
        let mut pen = 0.0;
        let glyphs = l.runs.iter().flat_map(|r| &r.glyphs);
        let at = glyphs.map(|g| {
            pen += g.x_advance;
            (g.cluster, g.x_advance, pen - g.x_advance + g.x_offset)
        });
        at.collect::<Vec<_>>()
    };
    let plain = ink(&line(ARABIC, SpanFx::default()));
    for amount in [2.0, -1.0] {
        let spaced = ink(&line(ARABIC, spaced(amount)));
        let mut signs = 0;
        for (a, b) in plain.windows(2).zip(spaced.windows(2)) {
            if a[0].0 == a[1].0 {
                assert_eq!((a[0].1, b[0].1), (0.0, 0.0), "{amount}: the sign");
                assert!(near(b[1].1, a[1].1 + amount), "{amount}: its letter");
                assert!(near(b[1].2 - b[0].2, a[1].2 - a[0].2), "{amount}");
                signs += 1;
            }
        }
        assert_eq!(signs, 1);
    }
}

/// One face for everything: Calibri's stand-in, which glues `ffi`; or an
/// Arabic one whose `liga` holds shadda with kasra.
fn only(bytes: &[u8]) -> FontStack {
    let font = LoadedFont::parse("one".into(), bytes.to_vec()).expect("font");
    let faces = HashMap::from([("one".to_string(), Arc::new(font))]);
    FontStack::from_faces(faces, "one")
}

const CARLITO: &[u8] = include_bytes!("../../../ts/public/fonts/Carlito-Regular.ttf");

/// Every letter that stands apart gets its own glyph and its own gap; the
/// ligatures of the text beside it stay.
#[test]
fn spaced_letters_are_not_glued_into_a_ligature() {
    let fonts = only(CARLITO);
    let of = |parts: &[(&str, SpanFx)]| {
        let (text, spans) = styled(parts);
        lay_out_spans(&fonts, &text, &spans, WIDE, Alignment::Start).lines[0].clone()
    };
    let plain = SpanFx::default();
    let glued = ids(&of(&[("office", plain)])).len();
    assert_eq!(glued, 4, "o, ffi, c, e");
    let widths = [3.0, 1.0].map(|px| {
        let l = of(&[("office", spaced(px))]);
        assert_eq!(ids(&l).len(), 6);
        width(&l)
    });
    assert!(near(widths[0] - widths[1], 6.0 * 2.0), "{widths:?}");
    // Not across the edge of the spaced text either, on both sides of it.
    for parts in [
        [("of", plain), ("fice", spaced(3.0))],
        [("off", spaced(3.0)), ("ice", plain)],
    ] {
        assert_eq!(ids(&of(&parts)).len(), 6, "{parts:?}");
    }
    let beside = of(&[("office ", plain), ("office", spaced(3.0))]);
    assert_eq!(ids(&beside).len(), 5 + 6);
}

/// Capitals may take more bytes than their small letters (`ŉ` is `ʼN`): the
/// spaced letters are still the ones without ligatures.
#[test]
fn capitals_in_front_do_not_move_the_spaced_letters() {
    let plain = SpanFx::default();
    let (text, mut spans) = styled(&[("\u{0149}", plain), ("f", spaced(3.0)), ("fi", plain)]);
    spans[0].caps_transform = true;
    let l = lay_out_spans(&only(CARLITO), &text, &spans, WIDE, Alignment::Start);
    let letters: usize = l.lines[0].runs[1..].iter().map(|r| r.glyphs.len()).sum();
    assert_eq!(letters, 2, "f, then the fi ligature: {:?}", l.lines[0].runs);
}

/// In an Arabic face `liga` holds what the script needs.
#[test]
fn spaced_arabic_keeps_its_ligatures() {
    let fonts = only(include_bytes!(
        "../../../ts/public/fonts/ScheherazadeNew-Regular.ttf"
    ));
    let of = |fx| {
        let (text, spans) = styled(&[("\u{0628}\u{0651}\u{0650}\u{0628}", fx)]);
        lay_out_spans(&fonts, &text, &spans, WIDE, Alignment::Start).lines[0].clone()
    };
    assert_eq!(ids(&of(spaced(3.0))), ids(&of(SpanFx::default())));
}

/// What `<w:kern>` and `<w14:ligatures>` ask for.
fn asks(kerning: bool, ligatures: bool) -> SpanFx {
    SpanFx {
        unkerned: !kerning,
        unjoined: !ligatures,
        ..SpanFx::default()
    }
}

/// Issue #912 — the widths Word sets, in points at 11 pt (its PDF of
/// `tools/layout-compare`, probe `kern`; it rounds every place to a quarter
/// point): the plain widths of the letters where the document asks for nothing,
/// less where it asks for ligatures. The pairs a face kerns are its own: our
/// faces have the letter widths of Word's, not its pairs.
#[test]
fn pairs_are_kerned_and_letters_joined_only_on_demand() {
    const GRID: f32 = 0.4;
    let sans = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
    let serif = include_bytes!("../../../ts/public/fonts/LiberationSerif-Regular.ttf");
    let pairs = "AVAVAV To Ty We LT P. 11 Ta Yo r. v,";
    let joined = "office ffi fi fl ft tt ti affluent";
    for (face, text, kerning, ligatures, word, off) in [
        (&sans[..], pairs, false, false, 193.215, GRID),
        (&sans[..], joined, false, false, 121.187, GRID),
        (&sans[..], pairs, true, false, 179.289, 2.5),
        (&serif[..], pairs, false, false, 188.100, GRID),
        (&serif[..], joined, false, false, 121.979, GRID),
        (&serif[..], pairs, true, false, 170.753, 2.5),
        (CARLITO, pairs, false, false, 164.912, GRID),
        (CARLITO, joined, false, false, 119.075, GRID),
        (CARLITO, pairs, true, false, 154.726, 2.5),
        (CARLITO, joined, false, true, 117.645, GRID),
    ] {
        let (text, spans) = styled(&[(text, asks(kerning, ligatures))]);
        let laid = lay_out_spans(&only(face), &text, &spans, WIDE, Alignment::Start);
        let got = width(&laid.lines[0]) * 11.0 / PX;
        assert!((got - word).abs() < off, "{text}: {got}, Word {word}");
    }
}

/// Each run by its own rule, and what the line filler measures is what is
/// painted: words measured one by one add up to the line.
#[test]
fn kerning_is_a_property_of_the_run() {
    let of = |parts: &[(&str, SpanFx)]| lay_out(parts, WIDE, Alignment::Start).lines[0].clone();
    let (on, off) = (asks(true, true), asks(false, false));
    let gain = width(&of(&[("AVA ", off)])) - width(&of(&[("AVA ", on)]));
    assert!(gain > 1.0, "{gain}");
    let both = of(&[("AVA ", off), ("AVA ", on)]);
    let plain = of(&[("AVA AVA ", off)]);
    assert!(near(width(&plain) - width(&both), gain), "{gain}");
    let words = ["To ", "AV ", "11 ", ". "].map(|w| width(&of(&[(w, off)])));
    let line = width(&of(&[("To AV 11 . ", off)]));
    assert!(near(words.iter().sum(), line), "{words:?}, {line}");
}

/// Issue #1449 — the full stop behind the bracket stands on its left in Arabic
/// text, whether or not the document asks for kerning.
#[test]
fn signs_are_read_from_right_to_left_without_kerning() {
    let text = "(\u{0628} Word).";
    let signs = |kerning| -> Vec<char> {
        let l = line(text, asks(kerning, false));
        let run = &l.runs[0];
        let at = |cluster: u32| (run.source_range.start + cluster) as usize;
        let glyphs = run.glyphs.iter();
        glyphs
            .filter_map(|g| text[at(g.cluster)..].chars().next())
            .collect()
    };
    assert_eq!(signs(true), ['.', ')']);
    assert_eq!(signs(false), ['.', ')']);
}

/// A complex script keeps what it is read by: its joined forms, lam-alef and
/// the ligatures its faces hold in `liga`.
#[test]
fn arabic_is_joined_whatever_the_document_asks() {
    let naskh = include_bytes!("../../../ts/public/fonts/ScheherazadeNew-Regular.ttf");
    for text in [
        ARABIC,
        "\u{0644}\u{0627}",
        "\u{0628}\u{0651}\u{0650}\u{0628}",
    ] {
        let of = |fx| {
            let (text, spans) = styled(&[(text, fx)]);
            lay_out_spans(&only(naskh), &text, &spans, WIDE, Alignment::Start).lines[0].clone()
        };
        let (plain, asked) = (of(asks(false, false)), of(asks(true, true)));
        assert_eq!(ids(&plain), ids(&asked), "{text}");
        assert!(near(width(&plain), width(&asked)), "{text}");
    }
}

#[test]
fn arabic_letters_stay_joined_and_part_with_real_gaps() {
    let plain = line(ARABIC, SpanFx::default());
    let l = line(ARABIC, spaced(3.0));
    // The same joined shapes, no Tatweel between them.
    assert_eq!(ids(&l), ids(&plain));
    // One gap per letter; the fatha rides on its beh.
    assert!(near(width(&l), width(&plain) + 5.0 * 3.0));
    // The gap opens on the left of each letter: seen from the right edge,
    // the first letter stands where it did.
    let from_right = |l: &LineBox| {
        let glyphs = &l.runs[0].glyphs;
        let mut pen = 0.0;
        let mut out = Vec::new();
        for g in glyphs {
            out.push(pen + g.x_offset - width(l));
            pen += g.x_advance;
        }
        out
    };
    let (a, b) = (from_right(&plain), from_right(&l));
    let last = a.len() - 1;
    assert!(near(a[last], b[last]), "{a:?} {b:?}");
    assert!(near(a[0] - b[0], 4.0 * 3.0), "{a:?} {b:?}");
}

#[test]
fn scale_widens_the_advances_and_keeps_the_height() {
    let of = |fx| lay_out(&[("wide", fx)], WIDE, Alignment::Start);
    let (plain, l) = (of(SpanFx::default()), of(scaled(1.5)));
    assert!(near(width(&l.lines[0]), width(&plain.lines[0]) * 1.5));
    assert_eq!(l.size.height, plain.size.height);
    assert_eq!(l.lines[0].runs[0].attrs.fx.x_scale, 1.5);
}

#[test]
fn a_raised_run_makes_its_line_taller_by_the_raise_on_top_of_the_spacing() {
    let fx = SpanFx::default();
    let of = |raise| {
        lay_out(
            &[("on ", fx), ("off", raised(raise))],
            WIDE,
            Alignment::Start,
        )
    };
    let plain = of(0.0);
    let (up, down) = (of(6.0), of(-6.0));
    // The multiple (1.5 here) does not multiply it.
    assert!(near(up.size.height, plain.size.height + 6.0));
    assert!(near(down.size.height, plain.size.height + 6.0));
    // Raised: the room is above; lowered: below.
    assert!(near(up.lines[0].baseline, plain.lines[0].baseline + 6.0));
    assert!(near(down.lines[0].baseline, plain.lines[0].baseline));
    let shift = |p: &ParagraphBox| p.lines[0].runs[1].attrs.baseline_shift_px;
    assert_eq!((shift(&up), shift(&down)), (6.0, -6.0));
}

#[test]
fn a_spaced_paragraph_breaks_and_justifies_by_what_it_paints() {
    let text = "the quick brown fox jumps over the lazy dog again and again";
    for fx in [spaced(4.0), scaled(1.7)] {
        let plain = lay_out(&[(text, SpanFx::default())], 300.0, Alignment::Start);
        let p = lay_out(&[(text, fx)], 300.0, Alignment::Start);
        assert!(p.lines.len() > plain.lines.len());
        for l in &p.lines {
            let ink: f32 = width(l);
            assert!(ink <= 300.0 + 20.0, "a line of {ink}");
        }
        let j = lay_out(&[(text, fx)], 300.0, Alignment::Justify);
        assert_eq!(j.lines.len(), p.lines.len());
    }
}
