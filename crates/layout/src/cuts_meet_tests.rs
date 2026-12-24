//! Issue #870 — a paragraph none of the page's floats meets is laid out as if
//! there were none.

use crate::boxes::{ParagraphBox, StyleSpan};
use crate::paragraph::{ParagraphConfig, layout_paragraph, layout_paragraph_wrapped};
use crate::wrap::{WrapCutout, cuts_meet};
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

fn fonts() -> FontStack {
    let face = |id: &str, bytes: &[u8]| {
        let font = LoadedFont::parse(id.into(), bytes.to_vec()).expect("a face");
        (id.to_string(), Arc::new(font))
    };
    let faces = HashMap::from([
        face(
            "latin",
            include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf"),
        ),
        face(
            "arabic",
            include_bytes!("../../../ts/fonts/Amiri-Regular.ttf"),
        ),
    ]);
    FontStack::from_faces(faces, "latin")
}

/// xorshift64*.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize) % n
    }
}

/// Equal but for the rounding of the two composers' sums.
fn same(a: &ParagraphBox, b: &ParagraphBox) -> bool {
    let (a, b) = (format!("{a:?}"), format!("{b:?}"));
    let near = |x: &str, y: &str| {
        let number = |s: &str| s.trim_end_matches([',', ']', '}', ')']).parse::<f32>().ok();
        x == y || matches!((number(x), number(y)), (Some(x), Some(y)) if (x - y).abs() < 1.0e-3)
    };
    let (mut a, mut b) = (a.split(' '), b.split(' '));
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) if near(x, y) => {}
            _ => return false,
        }
    }
}

const WORDS: [&str; 10] = [
    "affluent",
    "of",
    "a",
    "measurement",
    "\u{2028}",
    "office",
    "تقرير",
    "المكتب",
    "in",
    "\t",
];

#[test]
fn a_paragraph_no_cutout_meets_is_laid_out_as_without_them() {
    let fonts = fonts();
    let (mut met, mut apart) = (0, 0);
    for seed in 1..60_u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let words: Vec<&str> = (0..rng.below(30)).map(|_| WORDS[rng.below(10)]).collect();
        let text = words.join(" ");
        let spans: Vec<StyleSpan> = {
            let at = text.char_indices().map(|(i, _)| i).nth(rng.below(40));
            let at = at.unwrap_or(text.len()) as u32;
            let span = |start, end, px_size| StyleSpan {
                start,
                end,
                px_size,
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
                fx: Default::default(),
            };
            let size = |rng: &mut Rng| 8.0 + 4.0 * rng.below(6) as f32;
            vec![
                span(0, at, size(&mut rng)),
                span(at, text.len() as u32, size(&mut rng)),
            ]
        };
        let rtl = rng.below(3) == 0;
        let indent = |rng: &mut Rng| 20.0 * rng.below(4) as f32 - 20.0;
        let line_height = 10.0 + 6.0 * rng.below(4) as f32;
        let exact = rng.below(5) == 0;
        let alignment = [
            Alignment::Start,
            Alignment::End,
            Alignment::Justify,
            Alignment::Distribute,
            Alignment::HighKashida,
        ][rng.below(5)];
        let (start, end, first) = (indent(&mut rng), indent(&mut rng), indent(&mut rng));
        let marker = (rng.below(4) == 0).then(|| crate::ListMarker::from("12."));
        let cfg = || ParagraphConfig {
            text: &text,
            fonts: &fonts,
            spans: &spans,
            base_direction: if rtl {
                ShapingDirection::Rtl
            } else {
                ShapingDirection::Ltr
            },
            max_width: 260.0,
            line_height,
            line_height_exact: exact,
            alignment,
            indent_start_px: start,
            indent_end_px: end,
            first_line_indent_px: first,
            hanging_indent_px: 0.0,
            marker_text: marker.clone(),
            px_size_for_marker: 12.0,
            inline_objects: &[],
            tab_stops_px: &[],
            default_tab_px: 36.0,
            font_line: None,
            hyphenation: None,
            breaks: Default::default(),
        };
        let whole: ParagraphBox = layout_paragraph(cfg());
        let outside = 3.0 * 40.0;
        for _ in 0..8 {
            let (x0, y0) = (rng.below(700) as f32 - 250.0, rng.below(300) as f32 - 90.0);
            let cuts = [WrapCutout {
                x0,
                x1: x0 + 60.0,
                y0,
                y1: y0 + 40.0,
            }];
            if cuts_meet(&cuts, &whole, line_height, outside) {
                met += 1;
                continue;
            }
            apart += 1;
            let wrapped = layout_paragraph_wrapped(cfg(), &cuts).paragraph;
            assert!(same(&wrapped, &whole), "seed {seed}: {text:?} {cuts:?}");
        }
    }
    assert!(met > 50 && apart > 50, "{met} met, {apart} apart");
}
