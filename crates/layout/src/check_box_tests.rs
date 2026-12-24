//! Issues #862 / #275 — the drawn check box: a box character no face covers
//! and a legacy form field's box take room, have one caret stop on each side
//! and are measured as they are built.

use super::*;
use crate::boxes::{ReadsAs, StyleSpan};
use crate::check_box::CheckMark;
use std::collections::HashMap;
use std::sync::Arc;

pub(super) const PX: f32 = 20.0;

pub(super) fn face(id: &str, bytes: &[u8]) -> (String, Arc<text_pipeline::LoadedFont>) {
    let face = text_pipeline::LoadedFont::parse(id.into(), bytes.to_vec()).expect("font");
    (id.to_string(), Arc::new(face))
}

fn latin() -> (String, Arc<text_pipeline::LoadedFont>) {
    let latin = face(
        "latin",
        include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf"),
    );
    assert!(!latin.1.covers('\u{2610}'), "the boot faces have no box");
    latin
}

fn fonts() -> FontStack {
    FontStack::from_faces(HashMap::from([latin()]), "latin")
}

/// With the symbols face the editor fetches when a character needs it.
fn fonts_with_symbols() -> FontStack {
    let symbols = face(
        "symbols",
        include_bytes!("../../../ts/public/fonts/NotoSansSymbols2-Regular.ttf"),
    );
    assert!(symbols.1.covers('\u{2610}'), "it has the box");
    FontStack::from_faces(HashMap::from([latin(), symbols]), "latin")
}

pub(super) fn span(len: usize) -> StyleSpan {
    StyleSpan {
        start: 0,
        end: len as u32,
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
        fx: Default::default(),
    }
}

fn lay(text: &str, objects: &[InlineObjectInfo], rtl: bool) -> ParagraphBox {
    lay_in(&fonts(), text, objects, rtl)
}

fn lay_in(fonts: &FontStack, text: &str, objects: &[InlineObjectInfo], rtl: bool) -> ParagraphBox {
    lay_with(fonts, text, objects, &[span(text.len())], rtl)
}

pub(super) fn lay_with(
    fonts: &FontStack,
    text: &str,
    objects: &[InlineObjectInfo],
    spans: &[StyleSpan],
    rtl: bool,
) -> ParagraphBox {
    layout_paragraph(ParagraphConfig {
        text,
        fonts,
        inline_objects: objects,
        spans,
        base_direction: if rtl {
            ShapingDirection::Rtl
        } else {
            ShapingDirection::Ltr
        },
        max_width: 1000.0,
        line_height: 24.0,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: PX,
        tab_stops_px: &[],
        default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
        hyphenation: None,
        font_line: None,
        breaks: Default::default(),
    })
}

pub(super) fn object(at: u32, kind: InlineObjectInfoKind) -> InlineObjectInfo {
    InlineObjectInfo {
        at,
        width_px: 0.0,
        height_px: 0.0,
        kind,
    }
}

/// The width the filler measures is the width the line has.
fn assert_measured(text: &str, objects: &[InlineObjectInfo]) {
    let para = lay(text, objects, false);
    let probe = measure_text(
        &fonts(),
        text,
        0,
        &[span(text.len())],
        ShapingDirection::Ltr,
        objects,
        None,
    );
    assert!(
        (probe - para.lines[0].width).abs() < 0.01,
        "{probe} vs {}",
        para.lines[0].width
    );
}

#[test]
fn a_box_character_without_a_glyph_is_drawn() {
    for (ch, mark, strokes) in [
        ('\u{2610}', CheckMark::Empty, 4),
        ('\u{2612}', CheckMark::Cross, 6),
        ('\u{2611}', CheckMark::Check, 6),
    ] {
        let text = format!("a{ch} b");
        let para = lay(&text, &[], false);
        let line = &para.lines[0];
        let run = line
            .runs
            .iter()
            .find(|r| r.source_range == (1..4))
            .expect("the box is a run of its own");
        assert_eq!(run.reads_as, Some(ReadsAs::Symbol(ch)));
        assert_eq!(run.glyphs.len(), 1, "one caret stop on each side");
        let shape = run.check_box_at(100.0, 50.0).expect("drawn");
        assert_eq!(shape.mark, mark);
        assert_eq!(shape.strokes().len(), strokes);
        /* Centred in a full-width cell, a little below the baseline. */
        assert!((run.glyphs[0].x_advance - PX).abs() < 0.01);
        assert!((shape.side - 0.8 * PX).abs() < 0.01);
        assert!((shape.at.x - (100.0 + 0.1 * PX)).abs() < 0.01);
        assert!((shape.at.y + shape.side - (50.0 + 0.14 * PX)).abs() < 0.01);
        assert_measured(&text, &[]);
    }
    /* Any other missing character draws no box. */
    let para = lay("a\u{4E00}", &[], false);
    assert!(
        para.lines[0]
            .runs
            .iter()
            .all(|r| r.check_box_at(0.0, 0.0).is_none())
    );
}

/// The page does not depend on which faces happen to be loaded: a box the
/// run's own face lacks is drawn, also when another face has it.
#[test]
fn a_loaded_symbols_face_does_not_restyle_the_boxes() {
    let drawn = |fonts: &FontStack, text: &str| {
        let line = lay_in(fonts, text, &[], false).lines.remove(0);
        let boxes = line.runs.iter().filter_map(|r| r.check_box_at(0.0, 0.0));
        (boxes.map(|b| b.mark).collect::<Vec<_>>(), line.width)
    };
    let (boot, more) = (fonts(), fonts_with_symbols());
    let text = "a \u{2610} \u{2611} \u{2612} b";
    let marks = vec![CheckMark::Empty, CheckMark::Check, CheckMark::Cross];
    let (found, width) = drawn(&boot, text);
    assert_eq!(found, marks);
    assert_eq!(drawn(&more, text), (marks, width));
    /* The box as a colour picture, and the stand-in for any missing
    character, are not check boxes. */
    for other in ["a\u{2611}\u{FE0F}", "a\u{25A1}"] {
        assert_eq!(drawn(&more, other).0, vec![], "{other:?}");
        assert_eq!(drawn(&boot, other).0, vec![], "{other:?}");
    }
}

#[test]
fn a_form_fields_box_stands_at_the_pen_in_its_own_size() {
    let text = "a\u{FFFC}b";
    for (size_px, want) in [(None, PX), (Some(40.0), 40.0)] {
        let box_of = |checked| {
            [object(
                1,
                InlineObjectInfoKind::FormBox { checked, size_px },
            )]
        };
        let para = lay(text, &box_of(true), false);
        let run = &para.lines[0].runs[1];
        let shape = run.check_box_at(10.0, 50.0).expect("drawn");
        assert_eq!(shape.mark, CheckMark::Cross);
        assert_eq!(shape.at.x, 10.0);
        assert!((shape.side - 0.8 * want).abs() < 0.01);
        /* What follows starts just behind it. */
        let gap = run.glyphs[0].x_advance - shape.side;
        assert!(gap > 0.0 && gap < 0.05 * want, "{gap}");
        assert_measured(text, &box_of(false));
        let empty = lay(text, &box_of(false), false);
        let empty = empty.lines[0].runs[1].check_box_at(0.0, 0.0).unwrap();
        assert_eq!(empty.mark, CheckMark::Empty);
    }
}

#[test]
fn a_form_fields_list_is_its_entry_as_one_object() {
    let text = "a\u{FFFC}b";
    let list = [object(
        1,
        InlineObjectInfoKind::FormText {
            text: "North".into(),
        },
    )];
    for rtl in [false, true] {
        let para = lay(text, &list, rtl);
        let run = para.lines[0]
            .runs
            .iter()
            .find(|r| r.source_range == (1..4))
            .expect("the entry");
        assert_eq!(run.glyphs.len(), 5);
        assert!(run.glyphs.iter().all(|g| g.id != 0 && g.cluster == 0));
        assert_eq!(
            run.glyphs.iter().filter(|g| !g.synthetic).count(),
            1,
            "one caret stop in front"
        );
    }
    assert_measured(text, &list);
}
