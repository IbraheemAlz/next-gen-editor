//! Issue #460 — uneven `<w:cols>` end to end: `uneven_columns.docx`
//! (three LTR columns of 90 / 180 / 145.3 pt with the line between, then
//! a right-to-left section of Word's "Right" preset) → reader → layout
//! (every fragment at its own column's x and width, wrapped to it) →
//! hit-test click bands → display list → PDF export.

use super::*;

/// Native engine with the Latin test face at scale 1 (1 layout unit =
/// 1 pt), like the page-decor scaffold.
pub(super) fn columns_engine() -> Engine {
    let mut e = assemble_engine(None, None);
    let latin = LoadedFont::parse(
        "test-latin".to_string(),
        include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec(),
    )
    .expect("parse LiberationSans");
    e.fonts.insert("test-latin".to_string(), Arc::new(latin));
    e.layout_cfg = Some(RenderConfig {
        font_id: "test-latin".to_string(),
        base_direction: ShapingDirection::Ltr,
        px_size: 16.0,
        line_height: 26.0,
        alignment: Alignment::Start,
        scale: 1.0,
        base_scale: 1.0,
        zoom: 1.0,
    });
    let evt = e.load_docx_bytes(
        &format_docx::test_fixtures::uneven_columns_docx(),
        "LoadDocx",
        None,
    );
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    e
}

fn pages_of(engine: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = engine.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

const MARGIN: f32 = 72.0;

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

/// `(x, width)` of every top-level paragraph fragment on `page`.
fn fragments(page: &PageBox) -> Vec<(f32, f32, &ParagraphBox)> {
    page.blocks
        .iter()
        .filter_map(|b| match b {
            LayoutBlock::Paragraph(p) => Some((p.origin.x, p.size.width, p)),
            LayoutBlock::Table(_) => None,
        })
        .collect()
}

/// Physical right edge of a line's INK, in its fragment's frame: the white
/// space a wrapped line ends with hangs past the column (issue #702), so
/// its glyphs are left out.
fn ink_right(engine: &Engine, p: &ParagraphBox, l: &LineBox) -> f32 {
    let doc = engine.undo.current();
    let text = &doc
        .nth_paragraph(p.source_paragraph_id)
        .expect("source paragraph")
        .text;
    let start = l.source_start as usize;
    let end = l
        .runs
        .iter()
        .map(|r| r.source_range.end as usize)
        .max()
        .unwrap_or(start);
    let ink_end = start + text[start..end].trim_end_matches(' ').len();
    let mut pen = l.origin.x;
    let mut right = l.origin.x;
    for run in &l.runs {
        for g in &run.glyphs {
            if ((run.source_range.start + g.cluster) as usize) < ink_end {
                right = right.max(pen + g.x_advance);
            }
            pen += g.x_advance;
        }
    }
    right
}

/// Every fragment sits at a column's x, laid out at that column's width,
/// and no line's ink runs past its column.
fn assert_in_columns(engine: &Engine, page: &PageBox, want: &[(f32, f32)]) -> Vec<usize> {
    let mut used = Vec::new();
    for (x, w, p) in fragments(page) {
        let col = want
            .iter()
            .position(|&(cx, cw)| approx(x, cx) && approx(w, cw))
            .unwrap_or_else(|| panic!("fragment at ({x}, {w}) is in no column of {want:?}"));
        for l in &p.lines {
            assert!(
                ink_right(engine, p, l) <= w + 0.5,
                "a line of width {} at {} overruns its {w} pt column",
                l.width,
                l.origin.x
            );
        }
        used.push(col);
    }
    used
}

const PAGE_1: [(f32, f32); 3] = [(0.0, 90.0), (108.0, 180.0), (306.0, 145.3)];
/// Right to left: the first (wide) column is on the right.
const PAGE_2: [(f32, f32); 2] = [(180.0, 271.3), (0.0, 144.0)];

#[test]
fn every_fragment_takes_its_own_column_in_both_sections() {
    let engine = columns_engine();
    let sections = engine.undo.current().effective_sections();
    assert_eq!(sections[0].columns.cols.len(), 3);
    assert!(sections[1].bidi);
    let pages = pages_of(&engine);
    assert_eq!(pages.len(), 2, "one page per section");
    let used = assert_in_columns(&engine, &pages[0], &PAGE_1);
    for col in 0..3 {
        assert!(used.contains(&col), "page 1 reaches column {col}: {used:?}");
    }
    let used = assert_in_columns(&engine, &pages[1], &PAGE_2);
    assert_eq!(used[0], 0, "the RTL section opens in its RIGHT column");
    assert!(used.contains(&1), "and flows into the left one: {used:?}");
    /* The section's first paragraph is laid out in the 271.3 pt column. */
    let (x, w, first) = fragments(&pages[1])[0];
    assert!(approx(x, 180.0) && approx(w, 271.3), "({x}, {w})");
    assert_eq!(
        first.lines[0].runs.first().map(|r| r.source_range.start),
        Some(0)
    );
    /* The regions the paginator stamped name the same layouts. */
    let r1 = &pages[0].decor.columns;
    assert_eq!(r1.len(), 1);
    assert!(r1[0].layout.has_separator());
    assert!(pages[1].decor.columns[0].layout.is_rtl());
    assert!(pages[1].decor.columns[0].separator_rules().is_empty());
}

/// A paragraph running from the 90 pt column into the 180 pt one wraps
/// its continuation to 180 pt: the tail's full lines are wider than any
/// line the narrow column can hold.
#[test]
fn a_paragraph_continuing_into_a_wider_column_rewraps_to_it() {
    let engine = columns_engine();
    let pages = pages_of(&engine);
    let frags = fragments(&pages[0]);
    let mut seen_split = false;
    for pair in frags.windows(2) {
        let ((x0, _, a), (x1, _, b)) = (pair[0], pair[1]);
        if a.source_paragraph_id == b.source_paragraph_id && approx(x0, 0.0) && approx(x1, 108.0) {
            seen_split = true;
            /* Ink widths: a wrapped line's trailing space hangs (#702). */
            let widest_narrow = a
                .lines
                .iter()
                .map(|l| ink_right(&engine, a, l) - l.origin.x)
                .fold(0.0, f32::max);
            let widest_tail = b
                .lines
                .iter()
                .map(|l| ink_right(&engine, b, l) - l.origin.x)
                .fold(0.0, f32::max);
            assert!(widest_narrow <= 90.0);
            assert!(
                widest_tail > 120.0,
                "the tail fills the wide column: {widest_tail}"
            );
        }
    }
    assert!(seen_split, "a paragraph runs from column 0 into column 1");
}

/// The hit-test click band of a line is its COLUMN: a click on the first
/// line of the middle column lands there, not on the first column's line
/// at the same height.
#[test]
fn a_click_on_a_columns_first_line_lands_in_that_column() {
    let engine = columns_engine();
    let geom = engine.document_geometry().expect("geometry");
    for (i, &(cx, cw)) in PAGE_1.iter().enumerate() {
        let x = MARGIN + cx;
        let first = geom
            .iter()
            .filter(|l| approx(l.hit_left, x) && approx(l.hit_width, cw))
            .min_by(|a, b| a.y_top.total_cmp(&b.y_top))
            .unwrap_or_else(|| panic!("column {i} has lines"));
        let hit = hit_test_geom(&geom, x + 1.0, first.y_top + first.height / 2.0);
        assert_eq!(hit.path, first.path, "column {i}");
        assert_eq!(hit.offset, first.start_byte, "column {i}: the line's start");
    }
}

/// Issue #460 x #354 — under `<w:mirrorMargins/>` an even page swaps its
/// section's left / right margins (`Margins::for_page`): the columns are
/// text-area relative, so they move with the text area, and the click
/// bands follow them to the swapped edge.
#[test]
fn mirrored_margins_carry_the_columns_with_the_text_area() {
    let mut engine = columns_engine();
    let mut doc = engine.undo.current().clone();
    doc.settings.mirror_margins = true;
    /* 100 + 44 = 144: the text area keeps its 451.3 pt, so the explicit
    widths still sum to it. */
    let (inner, outer) = (100.0, 44.0);
    let lopsided = |g: &mut engine::PageGeometry| {
        g.margin_left = inner;
        g.margin_right = outer;
    };
    lopsided(&mut doc.body_section.geometry);
    for block in doc.blocks.iter_mut() {
        if let engine::Block::Paragraph(p) = block
            && let Some(s) = p.section_end.as_mut()
        {
            lopsided(&mut s.geometry);
        }
    }
    /* A new undo step: the geometry memo is keyed by the revision. */
    engine.undo.push(doc);
    let pages = pages_of(&engine);
    assert_eq!(pages.len(), 2);
    assert!(approx(pages[0].margins.left, inner), "page 1 is odd");
    assert!(
        approx(pages[1].margins.left, outer),
        "page 2 is even: swapped"
    );
    assert_in_columns(&engine, &pages[0], &PAGE_1);
    assert_in_columns(&engine, &pages[1], &PAGE_2);
    let geom = engine.document_geometry().expect("geometry");
    for (margin, cols) in [(inner, &PAGE_1[..]), (outer, &PAGE_2[..])] {
        for &(cx, cw) in cols {
            assert!(
                geom.iter()
                    .any(|l| approx(l.hit_left, margin + cx) && approx(l.hit_width, cw)),
                "a click band at {} pt, {cw} pt wide",
                margin + cx
            );
        }
    }
}

/// The display list paints the line between the columns down the middle
/// of each gap, and the PDF export places every glyph inside a column
/// and draws the same two rules.
#[test]
fn paint_and_pdf_follow_the_columns() {
    let engine = columns_engine();
    let pages = pages_of(&engine);
    let scene = render::scene::build_document_scene(&pages, 0.0);
    let black = Some([0u8, 0, 0, 255]);
    /* One device pixel wide, on whole pixels (issue #1213). */
    let rules: Vec<f64> = scene
        .cmds
        .iter()
        .filter_map(|c| match c {
            render::scene::DisplayCmd::FillRect { rect, paint }
                if paint.solid_rgba8() == black && rect.width() == 1.0 =>
            {
                Some((rect.x0 + rect.x1) / 2.0)
            }
            _ => None,
        })
        .collect();
    assert_eq!(rules.len(), 2, "{rules:?}");
    assert!(
        (rules[0] - f64::from(MARGIN + 99.0)).abs() < 0.52,
        "{rules:?}"
    );
    assert!(
        (rules[1] - f64::from(MARGIN + 297.0)).abs() < 0.52,
        "{rules:?}"
    );

    let pdf = match engine.do_export_pdf(format_pdf::PdfProfile::A1b) {
        Event::PdfExported { bytes, .. } => bytes,
        other => panic!("export: {other:?}"),
    };
    let streams = format_pdf::test_support::content_streams(&pdf);
    assert_eq!(streams.len(), 2, "one content stream per page");
    for (page, cols) in [(0usize, &PAGE_1[..]), (1, &PAGE_2[..])] {
        let text = String::from_utf8_lossy(&streams[page]).into_owned();
        let xs = text_matrix_xs(&text);
        assert!(!xs.is_empty());
        for x in &xs {
            assert!(
                cols.iter()
                    .any(|&(cx, cw)| *x >= MARGIN + cx - 0.5 && *x <= MARGIN + cx + cw + 0.5),
                "page {page}: a glyph at x = {x} sits between the columns"
            );
        }
        for &(cx, _) in cols {
            assert!(
                xs.iter().any(|x| (x - (MARGIN + cx)).abs() < 0.5),
                "page {page}: a line starts at column x {cx}"
            );
        }
    }
    let p1 = String::from_utf8_lossy(&streams[0]).into_owned();
    assert!(
        p1.contains(" 0.75 ") && p1.contains(" re"),
        "the separator rules are drawn"
    );
}

/// Every `x` of a `1 0 0 1 x y Tm` text matrix in a content stream.
fn text_matrix_xs(stream: &str) -> Vec<f32> {
    let tokens: Vec<&str> = stream.split_whitespace().collect();
    tokens
        .iter()
        .enumerate()
        .filter(|(_, t)| **t == "Tm")
        .filter_map(|(i, _)| tokens.get(i.checked_sub(2)?)?.parse::<f32>().ok())
        .collect()
}
