//! Issue #900: a vowel sign is as far from its letter in every line, wherever
//! on a pixel the line happens to stand.

use crate::scene::{DisplayCmd, build_single_page_scene};
use crate::text_lines_tests::{SCALES, page, span};
use layout::{LayoutBlock, ParagraphConfig, layout_paragraph};
use std::collections::BTreeMap;
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

#[test]
fn a_sign_is_as_far_from_its_letter_in_every_line() {
    let bytes = include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf").to_vec();
    let face = LoadedFont::parse("naskh".to_string(), bytes).expect("font");
    let faces = [("naskh".to_string(), Arc::new(face))];
    let fonts = FontStack::from_faces(faces.into_iter().collect(), "naskh");
    /* A kasra under a shadda, a damma, a tanween: in every line. */
    let text = "رَبِّ مُحَمَّدٌ ".repeat(40);
    for scale in SCALES {
        let paragraph = layout_paragraph(ParagraphConfig {
            text: &text,
            fonts: &fonts,
            spans: &[span(0, text.len(), scale)],
            base_direction: ShapingDirection::Rtl,
            max_width: 200.0 * scale,
            line_height: 23.7 * scale,
            line_height_exact: true,
            alignment: Alignment::Start,
            indent_start_px: 0.0,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: None,
            px_size_for_marker: 12.0 * scale,
            inline_objects: &[],
            tab_stops_px: &[],
            default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
            breaks: Default::default(),
            font_line: None,
            hyphenation: None,
        });
        let offsets: Vec<f32> = paragraph
            .lines
            .iter()
            .flat_map(|line| &line.runs)
            .flat_map(|run| &run.glyphs)
            .filter(|glyph| glyph.id != 0)
            .map(|glyph| glyph.y_offset)
            .collect();
        let lines = paragraph.lines.len();
        let blocks = vec![LayoutBlock::Paragraph(paragraph)];
        let cmds = build_single_page_scene(&page(blocks, Vec::new(), scale)).cmds;
        let rows: Vec<Vec<f64>> = cmds
            .iter()
            .filter_map(|c| match c {
                DisplayCmd::DrawGlyphRun(run) => Some(run.glyphs.iter().map(|g| g.y).collect()),
                _ => None,
            })
            .collect();
        assert!(lines >= 5 && rows.len() >= lines, "{lines} lines");
        assert_eq!(rows.iter().map(Vec::len).sum::<usize>(), offsets.len());
        /* Per height over the letters' row, in how many pixels over it. */
        let mut above: BTreeMap<i64, f64> = BTreeMap::new();
        let mut of = offsets.iter();
        for row in &rows {
            let said: Vec<(f32, f64)> = of.by_ref().copied().zip(row.iter().copied()).collect();
            let letters = said.iter().find(|(up, _)| *up == 0.0).expect("a letter").1;
            assert_eq!(letters.fract(), 0.0);
            for (up, y) in said {
                let first = *above.entry((up * 64.0) as i64).or_insert(letters - y);
                assert_eq!(letters - y, first, "{up} px up, at {scale}");
            }
        }
        assert!(above.len() > 3, "{above:?}");
    }
}
