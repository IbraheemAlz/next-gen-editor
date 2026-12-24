//! Issue #859 — charts laid out by the real engine: what is drawn, where,
//! and that it is drawn once.

use super::*;
use format_docx::test_fixtures as fx;
use layout::{DrawingBox, DrawingItem, PathSeg};

pub(super) const SALES: [u8; 4] = [0x44, 0x72, 0xC4, 0xFF];
pub(super) const COSTS: [u8; 4] = [0xED, 0x7D, 0x31, 0xFF];
pub(super) const THIRD: [u8; 4] = [0xA5, 0xA5, 0xA5, 0xFF];
pub(super) const FOURTH: [u8; 4] = [0xFF, 0xC0, 0x00, 0xFF];

/// The editor over `docx` with the faces the shell ships for Calibri and
/// Arabic.
pub(super) fn engine_of(docx: &[u8]) -> Engine {
    let mut e = crate::page_decor_tests::decor_engine(docx);
    for (id, bytes) in [
        (
            "carlito",
            include_bytes!("../../../ts/public/fonts/Carlito-Regular.ttf").as_slice(),
        ),
        (
            "amiri",
            include_bytes!("../../../ts/fonts/Amiri-Regular.ttf").as_slice(),
        ),
    ] {
        let face = LoadedFont::parse(id.to_string(), bytes.to_vec()).expect("a face");
        e.fonts.insert(id.to_string(), Arc::new(face));
    }
    /* As `LoadFont` does. */
    e.layout_cache.borrow_mut().clear();
    e
}

fn pages_of(engine: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = engine.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

fn paragraph_drawings(p: &ParagraphBox, out: &mut Vec<Arc<DrawingBox>>) {
    for g in p.lines.iter().flat_map(|l| &l.runs).flat_map(|r| &r.glyphs) {
        if let Some(layout::InlinePicture::Drawing(d)) = &g.inline_picture {
            out.push(d.clone());
        }
    }
}

pub(super) fn drawings(engine: &Engine) -> Vec<Arc<DrawingBox>> {
    let mut out = Vec::new();
    for page in pages_of(engine) {
        for b in &page.blocks {
            if let LayoutBlock::Paragraph(p) = b {
                paragraph_drawings(p, &mut out);
            }
        }
        out.extend(page.floats.iter().filter_map(|f| f.drawing.clone()));
    }
    out
}

/// The one chart of `part`, 340.16 x 170.08 pt at 1 px per point — the size
/// of the charts in the Word reference.
pub(super) fn drawn(part: &str) -> Arc<DrawingBox> {
    let all = drawings(&engine_of(&fx::one_chart_docx(part)));
    assert_eq!(all.len(), 1);
    all[0].clone()
}

fn chart(plot: &str, legend: Option<&str>) -> Arc<DrawingBox> {
    drawn(&fx::chart_part_xml(Some("Title"), plot, legend))
}

/// A text of a drawing with its box: left, top, right, bottom.
pub(super) fn texts(d: &DrawingBox) -> Vec<(String, [f32; 4])> {
    d.items
        .iter()
        .filter_map(|i| match i {
            DrawingItem::Text(t) => {
                let LayoutBlock::Paragraph(p) = &t.blocks[0] else {
                    panic!("a label is a paragraph")
                };
                let own = [0.0, 0.0, p.size.width, p.size.height];
                Some((t.texts[0].clone(), t.transform.map_rect(own)))
            }
            _ => None,
        })
        .collect()
}

pub(super) fn text_at(d: &DrawingBox, text: &str) -> [f32; 4] {
    let found: Vec<_> = texts(d).into_iter().filter(|(t, _)| t == text).collect();
    assert_eq!(found.len(), 1, "{text}: {:?}", texts(d));
    found[0].1
}

/// The boxes of every closed figure filled with `color`, in paint order.
pub(super) fn filled(d: &DrawingBox, color: [u8; 4]) -> Vec<[f32; 4]> {
    let mut out = Vec::new();
    for i in &d.items {
        let DrawingItem::Path(p) = i else { continue };
        if p.fill != Some(layout::VectorPaint::Solid(color)) {
            continue;
        }
        let mut figure: Vec<layout::Point> = Vec::new();
        for s in p.path.segs() {
            match *s {
                PathSeg::MoveTo(a) | PathSeg::LineTo(a) => figure.push(a),
                PathSeg::QuadTo(_, a) => figure.push(a),
                PathSeg::CubicTo(_, _, a) => figure.push(a),
                PathSeg::Close => {
                    let xs = figure.iter().map(|p| p.x);
                    let ys = figure.iter().map(|p| p.y);
                    out.push([
                        xs.clone().fold(f32::INFINITY, f32::min),
                        ys.clone().fold(f32::INFINITY, f32::min),
                        xs.fold(f32::NEG_INFINITY, f32::max),
                        ys.fold(f32::NEG_INFINITY, f32::max),
                    ]);
                    figure.clear();
                }
            }
        }
    }
    out
}

pub(super) fn close(a: f32, b: f32, by: f32, what: &str) {
    assert!((a - b).abs() <= by, "{what}: {a}, want {b}");
}

/* ------------------------------ geometry ------------------------------ */

#[test]
fn a_column_chart_stands_where_word_draws_it() {
    let d = chart(&fx::bar_plot_xml("col", "clustered"), Some("b"));
    /* Measured off Word's page rendering of the same chart. */
    let (left, right, top, bottom) = (20.8, 340.16 - 10.8, 36.0, 120.3);
    let (sales, costs) = (filled(&d, SALES), filled(&d, COSTS));
    assert_eq!((sales.len(), costs.len()), (5, 5), "4 bars and a key each");
    let category = (right - left) / 4.0;
    let bar = category / 3.5;
    for (i, b) in sales[1..].iter().enumerate() {
        let x = left + category * i as f32 + 0.75 * bar;
        close(b[0], x, 1.0, "bar left");
        close(b[2] - b[0], bar, 0.3, "bar width");
        close(b[3], bottom, 1.0, "bars stand on the axis");
        let h = (bottom - top) * fx::CHART_SERIES[0].1[i] as f32 / 5.0;
        close(b[3] - b[1], h, 1.0, "bar height");
        close(costs[1 + i][0], b[2], 0.01, "the second series beside it");
    }
    let title = text_at(&d, "Title");
    close((title[0] + title[2]) / 2.0, 170.08, 0.5, "title centred");
    close(title[1], 7.7, 1.0, "title top");
    for (i, t) in ["0", "1", "2", "3", "4", "5"].iter().enumerate() {
        let l = text_at(&d, t);
        close(l[2], left - 9.0, 1.0, "value label right edge");
        let y = bottom - (bottom - top) * i as f32 / 5.0;
        close((l[1] + l[3]) / 2.0, y, 1.0, "value label height");
    }
    for (i, c) in fx::CHART_CATEGORIES.iter().enumerate() {
        let l = text_at(&d, c);
        close(
            (l[0] + l[2]) / 2.0,
            left + category * (i as f32 + 0.5),
            1.0,
            "category label centre",
        );
        close((l[1] + l[3]) / 2.0, 133.2, 1.0, "category label height");
    }
    let (a, b) = (text_at(&d, "Sales"), text_at(&d, "Costs"));
    close((a[1] + a[3]) / 2.0, 154.3, 1.0, "legend height");
    close(b[0] - a[2], 8.0 + 5.5 + 2.8, 1.0, "entry distance");
    close(sales[0][2] - sales[0][0], 5.5, 0.1, "square key");
}

#[test]
fn bars_list_their_categories_from_the_bottom_and_stack() {
    let d = chart(&fx::bar_plot_xml("bar", "stacked"), Some("b"));
    let (sales, costs) = (filled(&d, SALES), filled(&d, COSTS));
    let (q1, q4) = (text_at(&d, "Q1"), text_at(&d, "Q4"));
    assert!(q1[1] > q4[1], "Q1 is at the bottom");
    close(sales[1][1] + sales[1][3], q1[1] + q1[3], 2.0, "Q1's bar");
    for (a, b) in sales[1..].iter().zip(&costs[1..]) {
        close(a[2], b[0], 0.01, "stacked");
        assert_eq!((a[1], a[3]), (b[1], b[3]));
    }
    /* 4.5 + 2.8 = 7.3: the axis ends at 8. */
    let eight = text_at(&d, "8");
    assert!(texts(&d).iter().all(|(t, _)| t != "9"));
    let x = |v: f32| {
        let zero = text_at(&d, "0");
        let (z, e) = ((zero[0] + zero[2]) / 2.0, (eight[0] + eight[2]) / 2.0);
        z + (e - z) * v / 8.0
    };
    close(costs[4][2], x(7.3), 0.5, "the sum of both");
    assert!(eight[2] <= 340.16, "the last label stays inside");
}

#[test]
fn a_hundred_percent_chart_fills_its_axis() {
    let d = chart(&fx::bar_plot_xml("col", "percentStacked"), Some("r"));
    let (sales, costs) = (filled(&d, SALES), filled(&d, COSTS));
    let (zero, whole) = (text_at(&d, "0%"), text_at(&d, "100%"));
    let y = |r: [f32; 4]| (r[1] + r[3]) / 2.0;
    for (i, (a, b)) in sales[1..].iter().zip(&costs[1..]).enumerate() {
        close(b[1], y(whole), 0.6, "up to 100 %");
        close(a[3], y(zero), 0.6, "from 0 %");
        let (s, c) = (fx::CHART_SERIES[0].1[i], fx::CHART_SERIES[1].1[i]);
        let part = (s / (s + c)) as f32;
        close((a[3] - a[1]) / (a[3] - b[1]), part, 0.01, "the share");
    }
    /* The legend: right of the plot, one entry under the other. */
    let (a, b) = (text_at(&d, "Sales"), text_at(&d, "Costs"));
    assert!(a[0] > sales[4][2] && a[1] < b[1] && a[0] == b[0]);
}

#[test]
fn a_line_chart_joins_its_points_smoothly() {
    let d = chart(&fx::line_plot_xml(), Some("b"));
    let stroked: Vec<_> = d
        .items
        .iter()
        .filter_map(|i| match i {
            DrawingItem::Path(p) => {
                let s = p.stroke.as_ref()?;
                (s.paint == layout::VectorPaint::Solid(SALES)).then_some(p.path.segs())
            }
            _ => None,
        })
        .collect();
    assert_eq!(stroked.len(), 2, "the key and the curve");
    assert!(matches!(stroked[1][0], PathSeg::MoveTo(_)));
    assert!(
        stroked[1][1..]
            .iter()
            .all(|s| matches!(s, PathSeg::CubicTo(..))),
        "`c:smooth` absent = smooth"
    );
    assert_eq!(stroked[1].len(), 4);
    /* A marker on every point, one in the key. */
    assert_eq!(filled(&d, SALES).len(), 5);
    let straight = drawn(
        &fx::chart_part_xml(None, &fx::line_plot_xml(), None)
            .replace("<c:cat>", "<c:smooth val=\"0\"/><c:cat>"),
    );
    assert!(straight.items.iter().all(|i| {
        match i {
            DrawingItem::Path(p) if p.stroke.is_some() && p.fill.is_none() => !p
                .path
                .segs()
                .iter()
                .any(|s| matches!(s, PathSeg::CubicTo(..))),
            _ => true,
        }
    }));
}

#[test]
fn a_pie_starts_at_twelve_and_runs_clockwise() {
    let d = chart(&fx::pie_plot_xml(), Some("b"));
    let slices: Vec<[f32; 4]> = [SALES, COSTS, THIRD, FOURTH]
        .iter()
        .map(|c| {
            let all = filled(&d, *c);
            assert_eq!(all.len(), 2, "a key and a slice in {c:?}");
            all[1]
        })
        .collect();
    let (cx, cy) = (170.08, slices[0][3].min(slices[3][3]).max(slices[0][1]));
    let _ = cy;
    close(slices[0][0], cx, 0.5, "the first slice starts at twelve");
    assert!(slices[0][2] > cx + 40.0 && slices[1][1] > slices[0][1]);
    assert!(slices[3][2] <= cx + 0.5, "the last one ends there");
    let top = slices[0][1].min(slices[3][1]);
    let bottom = slices.iter().map(|s| s[3]).fold(0.0, f32::max);
    close(bottom - top, 98.0, 3.0, "Word's pie is 98 pt across");
    for c in fx::CHART_CATEGORIES {
        text_at(&d, c);
    }
}

#[test]
fn what_is_not_drawn_is_named_in_a_frame() {
    let surface = drawn(&fx::chart_part_xml(
        Some("Heights"),
        &fx::surface_plot_xml(),
        None,
    ));
    assert_eq!(texts(&surface).len(), 1);
    let l = text_at(&surface, "Chart: Heights");
    close((l[0] + l[2]) / 2.0, 170.08, 0.5, "centred");
    assert_eq!(surface.items.len(), 2, "the frame and its text");
    for broken in [
        "",
        "<c:chartSpace",
        "<c:chartSpace><c:chart/></c:chartSpace>",
    ] {
        text_at(&drawn(broken), "Chart");
    }
    /* A part that is not in the package. */
    let body = format!("<w:p>{}</w:p>", fx::chart_run_xml(1, 4_320_000, 2_160_000));
    let all = drawings(&engine_of(&fx::docx_with_charts(&body, &[])));
    text_at(&all[0], "Chart");
}

#[test]
fn values_below_zero_and_missing_ones_are_drawn_as_word_does() {
    let ser = |v: &[f64]| fx::chart_series_xml(0, "S", v, "");
    let plot = |kind: &str, v: &[f64]| {
        format!(
            "<c:{kind}><c:grouping val=\"standard\"/>{}</c:{kind}>{}",
            ser(v),
            fx::chart_axes_xml(false)
        )
    };
    let d = drawn(&fx::chart_part_xml(
        None,
        &plot("barChart", &[3.0, -2.0, 1.0]),
        None,
    ));
    let bars = filled(&d, SALES);
    let zero = text_at(&d, "0");
    let y = (zero[1] + zero[3]) / 2.0;
    close(bars[0][3], y, 0.6, "a positive bar stands on zero");
    close(bars[1][1], y, 0.6, "a negative one hangs from it");
    assert!(text_at(&d, "Q1")[1] > y, "labels under the zero line");
    text_at(&d, "-2");
    /* A gap in a line. */
    let gap =
        plot("lineChart", &[1.0, 2.0, 3.0, 4.0]).replace("<c:pt idx=\"2\"><c:v>3</c:v></c:pt>", "");
    let pieces = |part: &str| {
        drawn(part)
            .items
            .iter()
            .filter_map(|i| match i {
                DrawingItem::Path(p)
                    if p.stroke.as_ref()?.paint == layout::VectorPaint::Solid(SALES) =>
                {
                    Some(p.path.segs().len())
                }
                _ => None,
            })
            .sum::<usize>()
    };
    let part = fx::chart_part_xml(None, &gap, None);
    assert_eq!(pieces(&part), 2, "one stretch of two points");
    let span = part.replace("</c:chart>", "<c:dispBlanksAs val=\"span\"/></c:chart>");
    assert_eq!(pieces(&span), 3, "joined over the gap");
    let zero = part.replace("</c:chart>", "<c:dispBlanksAs val=\"zero\"/></c:chart>");
    assert_eq!(pieces(&zero), 4, "a point at zero");
}

#[test]
fn labels_of_many_categories_never_overlap() {
    let values: Vec<f64> = (0..60).map(f64::from).collect();
    for name in ["Category number", "A", "A longer name of several words"] {
        let ser = fx::chart_series_xml(0, "S", &values, "").replace("Category", name);
        for dir in ["col", "bar"] {
            let plot = format!(
                "<c:barChart><c:barDir val=\"{dir}\"/>{ser}</c:barChart>{}",
                fx::chart_axes_xml(dir == "bar")
            );
            let d = drawn(&fx::chart_part_xml(None, &plot, None));
            let all = texts(&d);
            assert!(all.len() > 8, "{name} {dir}: {}", all.len());
            for (i, (a, r)) in all.iter().enumerate() {
                for (b, s) in &all[i + 1..] {
                    let apart = r[2] <= s[0] + 0.01
                        || s[2] <= r[0] + 0.01
                        || r[3] <= s[1] + 0.3
                        || s[3] <= r[1] + 0.3;
                    assert!(apart, "{dir}: {a:?} {r:?} over {b:?} {s:?}");
                }
                assert!(r[0] > -0.5 && r[2] < 340.7 && r[3] < 170.6, "{a} {r:?}");
            }
        }
    }
}

#[test]
fn reversed_axes_mirror_the_plot() {
    /* An Arabic document's chart: categories from right to left, the values
    on the right. */
    let part = fx::chart_part_xml(None, &fx::bar_plot_xml("col", "clustered"), None).replacen(
        "<c:orientation val=\"minMax\"/>",
        "<c:orientation val=\"maxMin\"/>",
        1,
    );
    let d = drawn(&part);
    assert!(text_at(&d, "Q1")[0] > text_at(&d, "Q4")[0]);
    let bars = filled(&d, SALES);
    assert!(bars[0][0] > bars[3][0]);
    assert!(text_at(&d, "5")[0] > bars[0][2], "values on the right");
}

#[test]
fn hostile_sizes_and_numbers_paint_something_finite() {
    let parts = [
        fx::chart_part_xml(Some("T"), &fx::bar_plot_xml("col", "clustered"), Some("b")),
        fx::chart_part_xml(
            Some("T"),
            &fx::bar_plot_xml("bar", "percentStacked"),
            Some("tr"),
        ),
        fx::chart_part_xml(Some("T"), &fx::line_plot_xml(), Some("l")),
        fx::chart_part_xml(Some("T"), &fx::pie_plot_xml(), Some("t")),
    ];
    for part in &parts {
        for (cx, cy) in [
            (0, 0),
            (1, 1),
            (12_700, 8_000_000),
            (8_000_000, 12_700),
            (300_000, 300_000),
        ] {
            let body = format!("<w:p>{}</w:p>", fx::chart_run_xml(1, cx, cy));
            for d in drawings(&engine_of(&fx::docx_with_charts(
                &body,
                std::slice::from_ref(part),
            ))) {
                for i in &d.items {
                    if let DrawingItem::Path(p) = i {
                        assert!(p.is_finite());
                    }
                }
            }
        }
        for v in ["1e308", "-1e308", "1e-300", "0"] {
            let _ = drawn(&part.replace("4.3", v));
        }
        for unit in ["1e-9", "0", "-1", "1e300"] {
            let _ = drawn(&part.replace(
                "<c:crossAx val=\"1\"/>",
                &format!("<c:crossAx val=\"1\"/><c:majorUnit val=\"{unit}\"/>"),
            ));
        }
        /* A point behind the exponent used to stop the engine. */
        for format in ["0E+0.0", "E-.", "[", ";;;"] {
            let _ = drawn(&part.replace("General", format));
        }
    }
}

/* -------------------- caches, recovery, names, PDF -------------------- */

#[test]
fn a_chart_is_drawn_once_however_often_it_is_laid_out() {
    let part = fx::chart_part_xml(
        Some("Once only"),
        &fx::bar_plot_xml("col", "clustered"),
        Some("b"),
    );
    let engine = engine_of(&fx::one_chart_docx(&part));
    let first = drawings(&engine);
    let count = draw::DRAWN_COUNT.get();
    let again = drawings(&engine);
    assert!(Arc::ptr_eq(&first[0], &again[0]));
    assert_eq!(draw::DRAWN_COUNT.get(), count, "a warm layout");
    engine.layout_cache.borrow_mut().clear();
    let cold = drawings(&engine);
    assert!(Arc::ptr_eq(&first[0], &cold[0]), "the memo");
    assert_eq!(draw::DRAWN_COUNT.get(), count);
}

#[test]
fn two_documents_with_the_same_part_name_do_not_share_a_drawing() {
    let part =
        |t: &str| fx::one_chart_docx(&fx::chart_part_xml(Some(t), &fx::pie_plot_xml(), None));
    let mut engine = engine_of(&part("First"));
    text_at(&drawings(&engine)[0], "First");
    let evt = engine.load_docx_bytes(&part("Second"), "LoadDocx", None);
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    text_at(&drawings(&engine)[0], "Second");
}

#[test]
fn a_recovered_session_draws_its_charts_again() {
    let mut engine = engine_of(&fx::charts_docx());
    let before = drawings(&engine);
    assert_eq!(before.len(), fx::CHART_NAMES.len());
    let bytes = engine.snapshot_bytes().expect("a snapshot");
    let mut other = engine_of(&fx::one_chart_docx(""));
    other.restore_from_bytes(&bytes).expect("restores");
    let after = drawings(&other);
    assert_eq!(after.len(), before.len());
    for (a, b) in before.iter().zip(&after) {
        assert_eq!(texts(a), texts(b));
    }
    /* An undone and redone edit keeps them too. */
    let _ = engine.undo.undo();
    assert_eq!(drawings(&engine).len(), before.len());
}

#[test]
fn an_anchored_chart_and_one_in_a_header_are_drawn() {
    let run = fx::chart_run_xml(1, 1_440_000, 1_440_000)
        .replace(
            "<wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">",
            "<wp:anchor distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" simplePos=\"0\" \
             relativeHeight=\"1\" behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\">\
             <wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"column\"><wp:posOffset>0</wp:posOffset>\
             </wp:positionH><wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV>",
        )
        .replace("<wp:docPr", "<wp:wrapSquare wrapText=\"bothSides\"/><wp:docPr")
        .replace("</wp:inline>", "</wp:anchor>");
    let body = format!("<w:p>{run}<w:r><w:t>Text beside the chart</w:t></w:r></w:p>");
    let part = fx::chart_part_xml(Some("Floats"), &fx::pie_plot_xml(), None);
    let all = drawings(&engine_of(&fx::docx_with_charts(&body, &[part])));
    assert_eq!(all.len(), 1);
    text_at(&all[0], "Floats");
}

#[test]
fn a_chart_is_a_picture_with_its_kind_and_title() {
    let engine = engine_of(&fx::charts_docx());
    let names: Vec<String> = engine
        .build_a11y_nodes()
        .iter()
        .filter_map(|n| match n {
            A11yNode::Paragraph(p) => Some(p),
            _ => None,
        })
        .flat_map(|p| &p.runs)
        .filter_map(|r| r.object.as_ref())
        .map(|o| {
            assert_eq!(o.kind, bridge::A11yObjectKind::Image);
            o.alt.clone().expect("a name")
        })
        .collect();
    assert_eq!(names, fx::CHART_NAMES);
    /* An author's own description wins. */
    let body = format!(
        "<w:p>{}</w:p>",
        fx::chart_run_xml(1, 1_000_000, 1_000_000).replace(
            "name=\"Chart 1\"",
            "name=\"Chart 1\" descr=\"Sales went up\""
        )
    );
    let part = fx::chart_part_xml(Some("T"), &fx::pie_plot_xml(), None);
    let engine = engine_of(&fx::docx_with_charts(&body, &[part]));
    let nodes = engine.build_a11y_nodes();
    let A11yNode::Paragraph(p) = &nodes[0] else {
        panic!("a paragraph")
    };
    let object = p.runs.iter().find_map(|r| r.object.as_ref()).unwrap();
    assert_eq!(object.alt.as_deref(), Some("Sales went up"));
}

#[test]
fn a_tagged_pdf_has_one_figure_per_chart() {
    let engine = engine_of(&fx::one_chart_docx(&fx::chart_part_xml(
        Some("Exported"),
        &fx::bar_plot_xml("col", "clustered"),
        Some("b"),
    )));
    let export = |profile| match engine.do_export_pdf(profile) {
        Event::PdfExported { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    };
    let text = format_pdf::test_support::searchable_text(&export(format_pdf::PdfProfile::Ua1));
    assert_eq!(text.matches("/Alt (Column chart: Exported)").count(), 1);
    assert_eq!(text.matches("/S /Figure").count(), 1);
    /* The labels are text a reader can find. */
    let plain = export(format_pdf::PdfProfile::A1b);
    let words = format_pdf::test_support::extracted_text(&plain).join(" ");
    for t in ["Exported", "Sales", "Costs", "Q1", "Q4"] {
        assert!(words.contains(t), "{t} in {words:?}");
    }
}

/* ---------------------------- the other kinds ---------------------------- */

/// The corners of the one figure filled with `color` that has more than
/// four (a legend key is a square).
fn outline(d: &DrawingBox, color: [u8; 4]) -> Vec<layout::Point> {
    let mut found: Vec<Vec<layout::Point>> = Vec::new();
    for i in &d.items {
        let DrawingItem::Path(p) = i else { continue };
        if p.fill == Some(layout::VectorPaint::Solid(color)) {
            let all: Vec<layout::Point> = p
                .path
                .segs()
                .iter()
                .filter_map(|s| match *s {
                    PathSeg::MoveTo(a) | PathSeg::LineTo(a) => Some(a),
                    _ => None,
                })
                .collect();
            found.extend((all.len() > 4).then_some(all));
        }
    }
    assert_eq!(found.len(), 1);
    found.remove(0)
}

/// The value axis of `d`, whose labels 0 and `top` are drawn: the y of `v`.
fn height_of(d: &DrawingBox, top: f64) -> impl Fn(f64) -> f32 {
    let middle = |t: &str| {
        let b = text_at(d, t);
        (b[1] + b[3]) / 2.0
    };
    let (zero, end) = (middle("0"), middle(&top.to_string()));
    move |v| zero + (end - zero) * (v / top) as f32
}

#[test]
fn areas_reach_down_to_the_axis_or_to_the_series_below() {
    let d = chart(&fx::area_plot_xml("standard"), Some("b"));
    let y = height_of(&d, 5.0);
    let area = outline(&d, SALES);
    assert_eq!(area.len(), 8, "four points and their feet");
    for (p, v) in area.iter().zip(fx::CHART_SERIES[0].1) {
        close(p.y, y(v), 0.6, "a point stands at its value");
    }
    assert!(area[4..].iter().all(|p| (p.y - y(0.0)).abs() < 0.6));
    /* `midCat`: from edge to edge, the names under the tick marks. */
    let q1 = text_at(&d, "Q1");
    close((q1[0] + q1[2]) / 2.0, area[0].x, 0.6, "the first name");
    close(area[3].x, 340.16 - 10.8, 0.6, "the last point");

    let d = chart(&fx::area_plot_xml("stacked"), Some("b"));
    let y = height_of(&d, 8.0);
    let (below, above) = (outline(&d, SALES), outline(&d, COSTS));
    for i in 0..4 {
        let (a, b) = (fx::CHART_SERIES[0].1[i], fx::CHART_SERIES[1].1[i]);
        close(above[i].y, y(a + b), 0.6, "on top of the series below");
        assert_eq!(above[7 - i], below[i], "with no gap between them");
    }
}

#[test]
fn a_column_stands_over_its_name_whatever_the_axis_says() {
    let mid_cat = "<c:crossBetween val=\"midCat\"/></c:valAx>";
    let plot = fx::bar_plot_xml("col", "stacked").replace("</c:valAx>", mid_cat);
    let d = chart(&plot, None);
    for (bar, name) in filled(&d, SALES).iter().zip(fx::CHART_CATEGORIES) {
        let l = text_at(&d, name);
        close((l[0] + l[2]) / 2.0, (bar[0] + bar[2]) / 2.0, 0.6, name);
    }
}

#[test]
fn a_doughnut_has_a_ring_per_series_around_its_hole() {
    let d = chart(&fx::doughnut_plot_xml(), Some("b"));
    let rings: Vec<[f32; 4]> = [SALES, COSTS, THIRD, FOURTH]
        .iter()
        .flat_map(|c| {
            let all = filled(&d, *c);
            assert_eq!(all.len(), 3, "a key and a slice per ring");
            all[1..].to_vec()
        })
        .collect();
    let across = |of: usize| {
        let ring: Vec<&[f32; 4]> = rings.iter().skip(of).step_by(2).collect();
        let left = ring.iter().map(|b| b[0]).fold(f32::INFINITY, f32::min);
        ring.iter().map(|b| b[2]).fold(0.0, f32::max) - left
    };
    let (inner, outer) = (across(0), across(1));
    close(outer, 98.0, 3.0, "as large as a pie");
    close(inner, outer * 0.75, 3.0, "half of what the hole leaves");
    /* The middle stays empty: no slice reaches the centre. */
    let hole = rings[0];
    close(
        hole[2] - 170.08,
        inner / 2.0,
        1.0,
        "the first slice is right of it",
    );
    for c in fx::CHART_CATEGORIES {
        text_at(&d, c);
    }
}

#[test]
fn scatter_points_stand_at_their_x_and_y() {
    let d = chart(&fx::scatter_plot_xml("lineMarker"), Some("b"));
    let marks = filled(&d, SALES);
    assert_eq!(marks.len(), 4, "three points and the legend's");
    let all = texts(&d);
    /* Both axes start at 0 and end at 4: two labels read "4". */
    let fours: Vec<&(String, [f32; 4])> = all.iter().filter(|(t, _)| t == "4").collect();
    let zeros: Vec<&(String, [f32; 4])> = all.iter().filter(|(t, _)| t == "0").collect();
    assert_eq!((fours.len(), zeros.len()), (2, 2), "{all:?}");
    let x = |b: &[f32; 4]| (b[0] + b[2]) / 2.0;
    let y = |b: &[f32; 4]| (b[1] + b[3]) / 2.0;
    let right = fours.iter().map(|(_, b)| x(b)).fold(0.0, f32::max);
    let left = zeros.iter().map(|(_, b)| x(b)).fold(0.0, f32::max);
    let top = fours
        .iter()
        .map(|(_, b)| y(b))
        .fold(f32::INFINITY, f32::min);
    let bottom = zeros
        .iter()
        .map(|(_, b)| y(b))
        .fold(f32::INFINITY, f32::min);
    for (m, (px, py)) in marks[1..].iter().zip(fx::CHART_POINTS[0]) {
        close(x(m), left + (right - left) * (px / 4.0) as f32, 0.8, "x");
        close(y(m), bottom + (top - bottom) * (py / 4.0) as f32, 0.8, "y");
    }
    /* Lines join the points unless the style says "markers only". */
    let lines = |d: &DrawingBox| {
        let stroked = |i: &&DrawingItem| match i {
            DrawingItem::Path(p) => p.stroke.as_ref().is_some_and(|s| {
                s.paint == layout::VectorPaint::Solid(SALES) && p.path.segs().len() == 3
            }),
            _ => false,
        };
        d.items.iter().filter(stroked).count()
    };
    assert_eq!(lines(&d), 1);
    assert_eq!(lines(&chart(&fx::scatter_plot_xml("marker"), None)), 0);
}

#[test]
fn data_labels_stand_where_their_kind_puts_them() {
    let with = |plot: String, before: &str, labels: &str| {
        chart(&plot.replace(before, &format!("{labels}{before}")), None)
    };
    let shows = fx::chart_labels_xml(&["showVal"]);
    /* Clustered columns: above the bar. */
    let d = with(fx::bar_plot_xml("col", "clustered"), "<c:gapWidth", &shows);
    let bar = filled(&d, SALES)[0];
    let label = text_at(&d, "4.3");
    assert!(
        label[3] <= bar[1] && bar[1] - label[3] < 5.0,
        "{label:?} {bar:?}"
    );
    close(label[0] + label[2], bar[0] + bar[2], 1.0, "over its middle");
    /* Stacked: in the middle of its part. */
    let d = with(fx::bar_plot_xml("bar", "stacked"), "<c:gapWidth", &shows);
    let (bar, label) = (filled(&d, SALES)[0], text_at(&d, "4.3"));
    close(label[0] + label[2], bar[0] + bar[2], 1.0, "x");
    close(label[1] + label[3], bar[1] + bar[3], 1.0, "y");
    /* A pie: its shares, all of them inside slices this large. */
    let shares = fx::chart_labels_xml(&["showPercent"]);
    let d = with(fx::pie_plot_xml(), "<c:firstSliceAng", &shares);
    let slice = filled(&d, SALES)[0];
    let label = text_at(&d, "29%");
    assert!(label[0] > slice[0] && label[2] < slice[2] && label[1] > slice[1]);
    for t in ["17%", "24%", "30%"] {
        text_at(&d, t);
    }
    /* Outside: the pie gives way, nothing leaves the chart. */
    let outside = shares.replace("</c:dLbls>", "<c:dLblPos val=\"outEnd\"/></c:dLbls>");
    let d = with(fx::pie_plot_xml(), "<c:firstSliceAng", &outside);
    let small = filled(&d, SALES)[0];
    assert!(small[3] - small[1] < slice[3] - slice[1]);
    let label = text_at(&d, "29%");
    assert!(label[0] >= small[2] - 25.0 && label[3] < 170.08);
    /* What a label says, in Word's order; one point turned off. */
    let all = fx::chart_labels_xml(&["showVal", "showCatName", "showSerName"]).replace(
        "<c:showLegendKey",
        "<c:dLbl><c:idx val=\"1\"/><c:delete val=\"1\"/></c:dLbl>\
         <c:numFmt formatCode=\"0.00\" sourceLinked=\"0\"/><c:separator>; </c:separator>\
         <c:showLegendKey",
    );
    let d = with(fx::line_plot_xml(), "<c:axId", &all);
    text_at(&d, "Sales; Q1; 4.30");
    assert!(!texts(&d).iter().any(|(t, _)| t.starts_with("Sales; Q2")));
}

#[test]
fn names_that_do_not_fit_are_turned_then_skipped() {
    let names = |n: usize, name: &str, turn: &str| {
        let values: Vec<f64> = (0..n).map(|i| i as f64).collect();
        let ser = fx::chart_series_xml(0, "S", &values, "")
            .replace("<c:v>Q", "<c:v>Category ")
            .replace("Category", name);
        let axes =
            fx::chart_axes_xml(false).replacen("<c:crossAx", &format!("{turn}<c:crossAx"), 1);
        let plot = format!("<c:barChart><c:barDir val=\"col\"/>{ser}</c:barChart>{axes}");
        let d = drawn(&fx::chart_part_xml(None, &plot, None));
        let shown: Vec<(f32, f32)> = d
            .items
            .iter()
            .filter_map(|i| match i {
                DrawingItem::Text(t) if t.texts[0].len() > 3 => {
                    /* Clockwise degrees; where the label's middle hangs. */
                    let turn = t.transform.0[1].atan2(t.transform.0[0]).to_degrees();
                    let own = t.transform.map_rect([0.0, 0.0, 1.0, 1.0]);
                    assert!(own.iter().all(|v| (-1.0..=341.0).contains(v)), "{own:?}");
                    Some((turn, own[0]))
                }
                _ => None,
            })
            .collect();
        (shown.iter().map(|s| s.0.round()).collect::<Vec<_>>(), shown)
    };
    /* Room for every name at 45 degrees; then only upright; then not even
    so for every one. */
    assert_eq!(names(12, "Categorynumber", "").0, vec![-45.0; 12]);
    let (turns, all) = names(24, "Categorynumber", "");
    assert_eq!(turns, vec![-90.0; 24]);
    assert!(all.windows(2).all(|w| w[1].1 - w[0].1 >= 9.0), "{all:?}");
    let (turns, _) = names(90, "Categorynumber", "");
    assert!(turns.len() < 46 && turns.iter().all(|t| *t == -90.0));
    /* The file decides: always upright, never turned. */
    let rot = |v: &str| format!("<c:txPr><a:bodyPr rot=\"{v}\"/><a:p/></c:txPr>");
    assert_eq!(names(4, "Name", &rot("-5400000")).0, vec![-90.0; 4]);
    assert_eq!(names(4, "Name", &rot("-60000000")).0, vec![0.0; 4]);
    let (turns, _) = names(12, "Categorynumber", &rot("0"));
    assert!(turns.len() < 12 && turns.iter().all(|t| *t == 0.0));
}

/// A file may name a group and put no series into it: the chart is the one
/// behind it (a pie without a series used to stop the engine).
#[test]
fn a_group_without_series_is_passed_over() {
    let axes = "<c:axId val=\"1\"/><c:axId val=\"2\"/>";
    for (empty, plot) in [
        ("<c:pieChart/>".to_string(), fx::pie_plot_xml()),
        ("<c:pieChart/>".to_string(), fx::doughnut_plot_xml()),
        ("<c:doughnutChart/>".to_string(), fx::pie_plot_xml()),
        (
            format!("<c:barChart>{axes}</c:barChart>"),
            fx::bar_plot_xml("col", "clustered"),
        ),
        (
            format!("<c:barChart>{axes}</c:barChart>"),
            fx::line_plot_xml(),
        ),
    ] {
        for legend in [Some("b"), None] {
            let alone = chart(&plot, legend);
            let behind = chart(&format!("{empty}{plot}"), legend);
            assert_eq!(texts(&behind), texts(&alone), "{empty}");
            assert_eq!(filled(&behind, SALES), filled(&alone, SALES), "{empty}");
        }
    }
}
