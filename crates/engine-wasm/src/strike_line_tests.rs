//! Issue #1208 — the line through text goes through its letters wherever they
//! stand. Under a raised number it would look like the line of an insertion,
//! and that is how the deletion of a footnote looked.

use super::cell_note_tests::{caret_at, insert, ok};
use super::shared_page_tests::at_scale_1;
use super::*;
use engine::{CharAdvanced, NoteKind, SpanStyle, VertAlign};
use render::scene::DisplayCmd;

/// Per struck run its size and how high over the foot of its letters the
/// line lies, on the canvas.
fn on_the_canvas(e: &Engine) -> Vec<(f32, f32)> {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let cmds = render::scene::build_document_scene(&pages, 0.0).cmds;
    let struck = |pair: &[DisplayCmd]| match pair {
        [
            DisplayCmd::DrawGlyphRun(run),
            DisplayCmd::FillRect { rect, .. },
        ] => {
            let foot = run.glyphs.first()?.y;
            Some((run.px_size, (foot - rect.center().y) as f32))
        }
        _ => None,
    };
    cmds.windows(2).filter_map(struck).collect()
}

/// The same in a PDF.
fn in_a_pdf(e: &mut Engine) -> Vec<(f32, f32)> {
    let conformance = bridge::PdfConformance::Plain;
    let Event::PdfExported { bytes, .. } = ok(
        e,
        Command::ExportPdf {
            conformance,
            page_background: None,
        },
    ) else {
        panic!("no PDF");
    };
    let mut runs: Vec<(f32, f32)> = Vec::new();
    let mut lines = Vec::new();
    for stream in format_pdf::test_support::content_streams(&bytes) {
        let text = String::from_utf8_lossy(&stream).into_owned();
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut size = 0.0;
        for (i, word) in words.iter().enumerate() {
            let number = |back: usize| words[i - back].parse::<f32>().expect("a number");
            match *word {
                "Tf" => size = number(1),
                "Tm" if runs.last() != Some(&(size, number(1))) => runs.push((size, number(1))),
                "re" => lines.push(number(3) + number(1) / 2.0),
                _ => {}
            }
        }
    }
    assert_eq!(runs.len(), lines.len(), "a line for each run");
    let over = runs.iter().zip(lines);
    over.map(|((size, foot), line)| (*size, line - foot))
        .collect()
}

/// The canvas puts a line on the nearest whole pixels (issue #1213).
const HALF_A_PIXEL: f32 = 0.52;

/// A quarter of the size over the foot is the middle of a small letter.
fn go_through_the_letters(e: &mut Engine, runs: usize, what: &str) {
    for (place, lines, near) in [
        ("canvas", on_the_canvas(e), HALF_A_PIXEL),
        ("PDF", in_a_pdf(e), 0.05),
    ] {
        assert_eq!(lines.len(), runs, "{what}, {place}: {lines:?}");
        for (size, over) in lines {
            let want = size * 0.25;
            assert!(
                (over - want).abs() < near,
                "{what}, {place}: the line of text of {size} px lies {over} over its foot"
            );
        }
    }
}

#[test]
fn the_line_goes_through_raised_and_lowered_letters() {
    let raise = |half_points: i32| SpanStyle {
        advanced: CharAdvanced {
            position_half_pt: Some(half_points),
            ..Default::default()
        },
        ..Default::default()
    };
    let script = |place: VertAlign| SpanStyle {
        vert_align: Some(place),
        ..Default::default()
    };
    let looks = [
        ("on the line", SpanStyle::default()),
        ("superscript", script(VertAlign::Superscript)),
        ("subscript", script(VertAlign::Subscript)),
        ("raised by 12 pt", raise(24)),
        ("lowered by 6 pt", raise(-12)),
    ];
    for (what, look) in looks {
        let mut doc = DocumentTree::from_text("nd");
        let Some(engine::Block::Paragraph(p)) = doc.blocks.get_mut(0) else {
            unreachable!()
        };
        p.spans.push(engine::StyleRun {
            start: 0,
            end: 2,
            style: SpanStyle {
                strike: Some(true),
                ..look
            },
        });
        go_through_the_letters(&mut at_scale_1(doc), 1, what);
    }
}

/// With changes tracked, a deleted note keeps its number, struck out.
#[test]
fn a_deleted_note_number_is_struck_through() {
    for kind in [NoteKind::Footnote, NoteKind::Endnote] {
        let mut e = at_scale_1(DocumentTree::from_text("a"));
        caret_at(&mut e, &bpos_top(0, 1));
        insert(&mut e, kind, "note");
        caret_at(&mut e, &bpos_top(0, 4));
        ok(&mut e, Command::ToggleTrackChanges { enabled: true });
        let forward = false;
        let by_word = false;
        ok(&mut e, Command::DeleteAtCaret { forward, by_word });
        let lines = on_the_canvas(&e);
        assert_eq!(lines.len(), 1, "{kind:?}: {lines:?}");
        let (size, over) = lines[0];
        assert!(
            (over - size * 0.25).abs() < HALF_A_PIXEL,
            "{kind:?}: {over}"
        );
    }
}
