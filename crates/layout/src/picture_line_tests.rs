//! Issue #932 — line spacing stretches the text of a line, not the pictures
//! in it (measured on a page printed by Word: charts 170.08 pt high, each in a
//! 278/240 line with 8 pt after it, stand 180.5 pt apart).

use std::collections::HashMap;
use std::sync::Arc;

use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

use crate::InlinePicture;
use crate::boxes::{SpanFx, StyleSpan};
use crate::paragraph::{
    FontLinePitch, InlineObjectInfo, InlineObjectInfoKind, ParagraphConfig, layout_paragraph,
};

const MULTIPLE: f32 = 278.0 / 240.0;

/// The height of the one line `text` makes, its pictures `picture` high, and
/// the height of a single line of its 12 px text.
fn line_height(text: &str, picture: f32) -> (f32, f32) {
    let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
    let font = LoadedFont::parse("latin".into(), bytes.to_vec()).expect("font");
    let (ascent, descent) = font.line_metrics().scaled(12.0);
    let fonts = FontStack::from_faces(HashMap::from([("latin".into(), Arc::new(font))]), "latin");
    let objects: Vec<InlineObjectInfo> = text
        .match_indices('\u{FFFC}')
        .map(|(at, _)| InlineObjectInfo {
            at: at as u32,
            width_px: 50.0,
            height_px: picture,
            kind: InlineObjectInfoKind::Image {
                picture: InlinePicture::Media("rId9".into()),
                foot: Default::default(),
            },
        })
        .collect();
    let span = StyleSpan {
        start: 0,
        end: text.len() as u32,
        px_size: 12.0,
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
        fx: SpanFx::default(),
    };
    let para = layout_paragraph(ParagraphConfig {
        text,
        fonts: &fonts,
        inline_objects: &objects,
        spans: &[span],
        base_direction: ShapingDirection::Ltr,
        max_width: 1000.0,
        line_height: 24.0,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: 12.0,
        tab_stops_px: &[],
        default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
        breaks: Default::default(),
        font_line: Some(FontLinePitch {
            multiple: MULTIPLE,
            at_least: 0.0,
            empty: (ascent, descent),
        }),
        hyphenation: None,
    });
    assert_eq!(para.lines.len(), 1);
    (para.lines[0].height, ascent + descent)
}

/// Alone on its line it has nothing below the baseline but the extra space.
#[test]
fn a_picture_takes_its_own_height_and_the_extra_space_of_its_size() {
    let (height, single) = line_height("\u{FFFC}", 170.08);
    let extra = single * (MULTIPLE - 1.0);
    assert!((height - (170.08 + extra)).abs() < 0.01, "{height}");
    /* Word's page: 180.5 pt from one chart to the next, 8 of them after it. */
    assert!((height + 8.0 - 180.5).abs() < 0.3, "{height}");
}

#[test]
fn a_picture_lower_than_the_text_leaves_the_line_as_it_is() {
    let (text, single) = line_height("ab", 0.0);
    assert!((text - single * MULTIPLE).abs() < 0.01);
    let (both, _) = line_height("a\u{FFFC}b", 6.0);
    assert!((both - text).abs() < 0.01, "{both} != {text}");
}
