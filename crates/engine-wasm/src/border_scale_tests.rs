//! Issue #647 — what the display list paints in points (border widths,
//! the note and column separator rules) follows the layout scale: at 200 %
//! zoom (or on a 2x display) every rect is the 100 % one times two.

use super::*;
use render::scene::{DisplayCmd, DisplayList};

fn fills(scene: &DisplayList) -> Vec<([f64; 4], [u8; 4])> {
    scene
        .cmds
        .iter()
        .filter_map(|c| match c {
            DisplayCmd::FillRect { rect, paint } => {
                let rgba = paint.solid_rgba8().expect("solid paint");
                Some(([rect.x0, rect.y0, rect.x1, rect.y1], rgba))
            }
            _ => None,
        })
        .collect()
}

fn fills_at(engine: &Engine, scale: f32) -> Vec<([f64; 4], [u8; 4])> {
    let (pages, _, _, info) = engine.build_pages(scale, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    assert!(pages.iter().all(|p| p.scale == scale), "the pages carry it");
    fills(&render::scene::build_document_scene(&pages, 0.0))
}

/// Every filled rect of `engine`'s document at scale 16 is the one at scale 8
/// times two (at 8 pixels to the point every width of the fixtures is a whole
/// number of them), but for the place: each is on whole pixels (issue #989).
fn assert_scales(name: &str, engine: &Engine, at_least: usize) {
    let (a, b) = (fills_at(engine, 8.0), fills_at(engine, 16.0));
    assert!(a.len() >= at_least, "{name}: {} fills", a.len());
    assert_eq!(a.len(), b.len(), "{name}");
    for ((ra, ca), (rb, cb)) in a.iter().zip(&b) {
        assert_eq!(ca, cb, "{name}");
        for (va, vb) in ra.iter().zip(rb) {
            assert!((va * 2.0 - vb).abs() < 3.0, "{name}: {ra:?} vs {rb:?}");
        }
    }
}

#[test]
fn page_paragraph_and_cell_borders_scale_with_the_zoom() {
    use format_docx::test_fixtures as fx;
    for (name, docx, n) in [
        ("page borders", fx::page_borders_docx(), 4),
        ("border styles", fx::border_styles_docx(), 100),
        ("cell paragraph decor", fx::cell_paragraph_decor_docx(), 16),
    ] {
        assert_scales(name, &page_decor_tests::decor_engine(&docx), n);
    }
}

#[test]
fn the_note_separator_and_the_column_rule_scale_with_the_zoom() {
    let notes = tests::test_engine_with_doc(note_band_tests::float_over_band_doc());
    assert_scales("note separator", &notes, 1);
    assert_scales("column rules", &uneven_columns_tests::columns_engine(), 2);
}

/// A 1 pt border is one device pixel at scale 1 and two at scale 2, always
/// whole ones (issue #989): the display list used to paint 1.333 px at every
/// zoom.
#[test]
fn a_one_point_border_is_twice_as_thick_at_200_percent() {
    let engine =
        page_decor_tests::decor_engine(&format_docx::test_fixtures::cell_paragraph_decor_docx());
    /* The boxed cell paragraph: four navy edges, sz 8. */
    let thickness = |scale: f32| -> Vec<f64> {
        fills_at(&engine, scale)
            .into_iter()
            .filter(|(_, c)| *c == [0x1F, 0x38, 0x64, 0xFF])
            .map(|([x0, y0, x1, y1], _)| (x1 - x0).min(y1 - y0))
            .collect()
    };
    for (scale, want) in [
        (1.0_f32, 1.0),
        (4.0 / 3.0, 1.0),
        (2.0, 2.0),
        (8.0 / 3.0, 3.0),
    ] {
        let got = thickness(scale);
        assert_eq!(got.len(), 4, "four edges");
        for t in got {
            assert_eq!(t, want, "at scale {scale}");
        }
    }
}
