//! Issue #352 — `<w:pBdr>` `<w:start>` / `<w:end>`: the RTL fixture's
//! border strokes land on the physical side the paragraph's direction
//! names. The display list is the golden here: the committed
//! `(side, x, y)` table below is what the canvas and Vello backends paint
//! (both walk this list), so a drift is a visible regression.

/// Red (`FF0000`) vertical border strokes of page 1, top to bottom, as
/// `(x_center, y_top, height)` rounded to whole px.
fn red_vertical_strokes(scene: &render::scene::DisplayList) -> Vec<(i32, i32, i32)> {
    let mut out: Vec<(i32, i32, i32)> = scene
        .cmds
        .iter()
        .filter_map(|c| match c {
            render::scene::DisplayCmd::FillRect { rect, paint }
                if (rect.x1 - rect.x0) < 8.0
                    && (rect.y1 - rect.y0) > (rect.x1 - rect.x0)
                    && paint.solid_rgba8() == Some([255, 0, 0, 255]) =>
            {
                Some((
                    ((rect.x0 + rect.x1) / 2.0).round() as i32,
                    rect.y0.round() as i32,
                    (rect.y1 - rect.y0).round() as i32,
                ))
            }
            _ => None,
        })
        .collect();
    out.sort_by_key(|s| s.1);
    out
}

#[test]
fn rtl_start_border_paints_on_the_right_and_end_on_the_left() {
    let bytes = format_docx::test_fixtures::paragraph_start_end_borders_docx();
    let doc = format_docx::read_docx(&bytes).expect("read").document;
    let engine = crate::tests::test_engine_with_doc(crate::tests::with_config_look(doc));
    let (pages, _, _, info) = engine.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    let scene = render::scene::build_document_scene(&pages, 0.0);
    let strokes = red_vertical_strokes(&scene);
    /* Issue #648 — the last two paragraphs show the same physical left
    border (an RTL `end` and a legacy `left`): one box, one line over both. */
    assert_eq!(strokes.len(), 3, "one vertical border per box: {strokes:?}");

    /* The page's left content edge and right content edge in px. */
    let left_edge = strokes[0].0;
    let right_edge = strokes[1].0;
    assert!(
        right_edge > left_edge + 300,
        "RTL start is on the far side: {strokes:?}"
    );
    /* LTR start, RTL end and the legacy physical `w:left` all paint left. */
    assert_eq!(strokes[2].0, left_edge, "RTL end → left: {strokes:?}");

    /* Golden table (A4, 72 pt margins, 3 pt stroke at scale 1). */
    assert_eq!(
        strokes.iter().map(|s| s.0).collect::<Vec<_>>(),
        GOLDEN_X,
        "stroke x positions: {strokes:?}"
    );
    assert_eq!(
        strokes.iter().map(|s| (s.1, s.2)).collect::<Vec<_>>(),
        GOLDEN_Y,
        "stroke y/height: {strokes:?}"
    );
}

/// Issue #648 — 4 pt of `w:space` plus half the 3 pt line off the text.
const GOLDEN_X: [i32; 3] = [67, 529, 67];
/// Issue #329 — one line of the test face (Liberation Sans, 16 px) under
/// Word's font-derived pitch: 18.4 px (was the configured 26 px). Issue
/// #648 — a side line without a top or bottom one covers exactly its text;
/// the last one covers two paragraphs. Issue #989 — whole pixels: the lines
/// of two paragraphs meet.
const GOLDEN_Y: [(i32, i32); 3] = [(72, 18), (90, 19), (109, 37)];
