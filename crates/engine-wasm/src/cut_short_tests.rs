//! Issues #1406 / #1408 — who opens a file is told that the page shows only a
//! part of a drawing or of a chart in it, and a save keeps all of it.

use super::*;
use crate::played_metafile::tests::test_files::Wmf;
use crate::story_tab_tests::engine_with;
use format_docx::test_fixtures as fx;

fn opened(file: &[u8]) -> (Engine, Vec<bridge::ReadWarning>) {
    let mut e = engine_with(DocumentTree::from_text(""));
    match e.load_docx_bytes(file, "test", None) {
        Event::DocumentLoaded { warnings, .. } => (e, warnings),
        other => panic!("{other:?}"),
    }
}

fn told(file: &[u8]) -> Vec<(String, u32)> {
    let cut = |w: &bridge::ReadWarning| w.kind == bridge::ReadWarningKind::CutShort;
    let (_, mut warnings) = opened(file);
    warnings.retain(cut);
    warnings.into_iter().map(|w| (w.detail, w.count)).collect()
}

fn lines(n: usize) -> Vec<u8> {
    let page = Wmf::new(100, 100);
    (0..n).fold(page, |f, _| f.text(b"a", 4, 4)).finish()
}

#[test]
fn a_drawing_shown_in_part_is_named_at_the_opening() {
    let most = layout::metafile::MAX_WORDS;
    let (whole, cut, other) = (lines(most), lines(most + 1), lines(most + 2));
    assert!(told(&fx::part_scoped_media_docx(&whole, &whole)).is_empty());
    let one = fx::part_scoped_media_docx(&whole, &cut);
    assert_eq!(told(&one), [("a drawing".to_string(), 1)]);
    let two = fx::part_scoped_media_docx(&other, &cut);
    assert_eq!(told(&two), [("a drawing".to_string(), 2)]);

    let (e, _) = opened(&two);
    let Event::DocumentSaved { bytes, .. } = e.save_docx_bytes("test") else {
        panic!("not saved");
    };
    let (again, _) = opened(&bytes);
    let files = |e: &Engine| {
        let media = e.undo.current().media.values();
        let mut files: Vec<_> = media.map(|blob| blob.data.to_vec()).collect();
        files.sort();
        files
    };
    let mut both = [cut, other];
    both.sort();
    assert_eq!(files(&again), both);
}

#[test]
fn a_chart_shown_in_part_is_named_at_the_opening() {
    let run = fx::chart_run_xml(1, 1_000_000, 1_000_000);
    let file = |points: usize| {
        let line = fx::chart_series_xml(0, "S", &vec![1.0; points], "");
        let plot = format!("<c:lineChart>{line}</c:lineChart>");
        let part = fx::chart_part_xml(None, &plot, None);
        fx::docx_with_charts(&format!("<w:p>{run}</w:p>"), &[part])
    };
    let most = engine::chart::MAX_CHART_POINTS;
    assert!(told(&file(most)).is_empty());
    assert_eq!(told(&file(most + 1)), [("a chart".to_string(), 1)]);
}
