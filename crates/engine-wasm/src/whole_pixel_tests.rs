//! Issue #1213 — on a screen every line and every background stands on whole
//! device pixels, whatever kind of thing it belongs to: a line between two
//! pixels is two grey ones. (What it looks like under each line of a text is
//! pinned in `render`, `text_lines_tests`.)

use super::*;
use format_docx::test_fixtures as fx;
use render::scene::DisplayCmd;

/// 100, 125, 150 and 200 % on an ordinary screen and on a fine one, then 90
/// and 140 % on one between them.
const SCALES: [f32; 9] = [
    4.0 / 3.0,
    5.0 / 3.0,
    2.0,
    8.0 / 3.0,
    10.0 / 3.0,
    4.0,
    16.0 / 3.0,
    1.5,
    7.0 / 3.0,
];

/// What a text can wear, in lines whose baselines all have fractions of
/// their own.
fn dressed_text() -> Vec<u8> {
    let run = |look: &str, text: &str| {
        format!("<w:r><w:rPr>{look}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
    };
    let line = |runs: &str| {
        format!(
            "<w:p><w:pPr><w:tabs><w:tab w:val=\"right\" w:leader=\"dot\" w:pos=\"4000\"/>\
             <w:tab w:val=\"right\" w:leader=\"hyphen\" w:pos=\"7000\"/>\
             <w:tab w:val=\"right\" w:leader=\"underscore\" w:pos=\"9000\"/></w:tabs>\
             <w:spacing w:line=\"293\" w:lineRule=\"exact\"/></w:pPr>{runs}</w:p>"
        )
    };
    let mut body = String::new();
    for look in [
        "<w:u w:val=\"single\"/>",
        "<w:u w:val=\"double\"/>",
        "<w:u w:val=\"dotted\"/>",
        "<w:u w:val=\"dash\"/>",
        "<w:u w:val=\"wave\"/>",
        "<w:strike/>",
        "<w:highlight w:val=\"yellow\"/>",
        "<w:u w:val=\"single\"/><w:vertAlign w:val=\"superscript\"/>",
        "<w:shd w:val=\"clear\" w:fill=\"C0C0C0\"/><w:strike/><w:position w:val=\"9\"/>",
    ] {
        let words = run(look, "Some words, ") + &run(&format!("<w:b/>{look}"), "bold ones");
        body += &line(&(words + "<w:r><w:tab/><w:t>1</w:t><w:tab/><w:t>2</w:t><w:tab/></w:r>"));
        body += &line(&run("", "\u{2610} no \u{2612} yes"));
    }
    fx::docx_with_body(&body)
}

fn engines() -> Vec<(&'static str, Engine, usize)> {
    let fraction = "<w:p><w:r><w:rPr><w:u w:val=\"single\"/></w:rPr><w:t>Half: </w:t></w:r>\
        <m:oMath><m:f><m:num><m:r><m:t>1</m:t></m:r></m:num><m:den><m:r><m:t>2</m:t></m:r>\
        </m:den></m:f></m:oMath></w:p>";
    let decor = page_decor_tests::decor_engine;
    let notes = tests::test_engine_with_doc(note_band_tests::float_over_band_doc());
    vec![
        ("dressed text", decor(&dressed_text()), 400),
        (
            "cell decorations",
            decor(&fx::cell_paragraph_decor_docx()),
            16,
        ),
        ("page borders", decor(&fx::page_borders_docx()), 4),
        ("columns", uneven_columns_tests::columns_engine(), 2),
        ("notes", notes, 1),
        ("a formula", formula_tests::open(&fraction.repeat(5)), 10),
    ]
}

#[test]
fn every_line_and_background_covers_whole_pixels() {
    for (name, engine, at_least) in engines() {
        for scale in SCALES {
            let (pages, ..) = engine.build_pages(scale, false, None).expect("layout");
            let scene = render::scene::build_document_scene(&pages, 0.0);
            let (mut turned, mut count) = (0, 0);
            for cmd in &scene.cmds {
                match cmd {
                    DisplayCmd::PushTransform(_) => turned += 1,
                    DisplayCmd::PopTransform => turned -= 1,
                    DisplayCmd::FillRect { rect, .. } if turned == 0 => {
                        count += 1;
                        let edges = [rect.x0, rect.y0, rect.x1, rect.y1];
                        let whole = edges.iter().all(|v| v.fract() == 0.0);
                        assert!(whole, "{name} at {scale}: {rect:?}");
                        assert!(rect.area() >= 1.0, "{name} at {scale}: {rect:?}");
                    }
                    DisplayCmd::DrawGlyphRun(run) if turned == 0 && !run.overlaps => {
                        let foot = run.glyphs.iter().all(|g| g.y.fract() == 0.0);
                        assert!(foot, "{name} at {scale}: letters between two rows");
                    }
                    _ => {}
                }
            }
            assert!(count >= at_least, "{name} at {scale}: {count} fills");
        }
    }
}

/// Issue #1372 — Word's horizontal line is as thick and as grey in one place
/// of the page as in the next.
#[test]
fn a_horizontal_line_covers_whole_pixels() {
    let line = engine::InlineKind::HorizontalLine(Default::default());
    let mut blocks = Vec::new();
    for i in 0..12 {
        blocks.push(engine::Block::Paragraph(engine::Paragraph {
            text: format!("Line {i}").into(),
            ..Default::default()
        }));
        blocks.push(engine::Block::Paragraph(engine::Paragraph {
            text: "\u{FFFC}".into(),
            inline_objects: vec![engine::InlineObject {
                at: 0,
                kind: line.clone(),
                source_xml: None,
                drawing: None,
                look: None,
                anchor: None,
            }],
            ..Default::default()
        }));
    }
    let mut doc = engine::DocumentTree::new();
    doc.blocks = blocks.into();
    let engine = tests::test_engine_with_doc(doc);
    let mut uneven = false;
    for scale in SCALES {
        let (pages, ..) = engine.build_pages(scale, false, None).expect("layout");
        let scene = render::scene::build_document_scene(&pages, 0.0);
        let mut lines = scene.cmds.iter().filter_map(|c| match c {
            DisplayCmd::FillRect { rect, .. } => Some(*rect),
            _ => None,
        });
        let first = lines.next().expect("a line");
        let thick = first.height();
        let off = (thick - 1.5 * f64::from(scale)).abs();
        assert!(thick.fract() == 0.0 && off < 0.51, "at {scale}: {thick}");
        let mut count = 1;
        for r in lines {
            count += 1;
            assert_eq!((r.x0, r.x1), (first.x0, first.x1), "at {scale}");
            assert_eq!(r.height(), thick, "at {scale}");
            assert_eq!(
                [r.x0, r.x1, r.y0].map(f64::fract),
                [0.0; 3],
                "at {scale}: {r:?}"
            );
        }
        assert_eq!(count, 12, "at {scale}");
        uneven |= (1.5 * scale).fract() != 0.0;
    }
    assert!(uneven, "one of the sizes is no whole number of pixels");
}

/// A box around the only paragraph of a cell stands between the lines of the
/// cell, wherever on the screen the table begins. Its upper line used to lie
/// under the cell's in half of all places, a thin one always.
#[test]
fn the_box_of_a_paragraph_in_a_cell_keeps_its_four_lines() {
    let navy = [0x1F, 0x38, 0x64, 0xFF];
    let grey = [0xBF, 0xBF, 0xBF, 0xFF];
    for (size, cell_size) in [(4, 4), (8, 4), (4, 12), (12, 8)] {
        let edge = |name: &str| {
            format!("<w:{name} w:val=\"single\" w:sz=\"{size}\" w:space=\"1\" w:color=\"1F3864\"/>")
        };
        let around = ["top", "left", "bottom", "right"].map(edge).concat();
        let line = |name: &str| {
            format!("<w:{name} w:val=\"single\" w:sz=\"{cell_size}\" w:color=\"BFBFBF\"/>")
        };
        let lines = ["top", "left", "bottom", "right", "insideH", "insideV"].map(line);
        let row = format!(
            "<w:tr><w:tc><w:tcPr><w:tcW w:w=\"4000\" w:type=\"dxa\"/></w:tcPr><w:p><w:pPr>\
             <w:pBdr>{around}</w:pBdr></w:pPr><w:r><w:t>boxed</w:t></w:r></w:p></w:tc></w:tr>"
        );
        let body = format!(
            "<w:tbl><w:tblPr><w:tblW w:w=\"4000\" w:type=\"dxa\"/><w:tblBorders>{}\
             </w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid>{}</w:tbl>\
             <w:p/>",
            lines.concat(),
            row.repeat(3),
        );
        let engine = page_decor_tests::decor_engine(&fx::docx_with_body(&body));
        for scale in [1.0].into_iter().chain(SCALES) {
            let (mut pages, ..) = engine.build_pages(scale, false, None).expect("layout");
            let top = pages[0].margins.top;
            for step in 0..20 {
                pages[0].margins.top = top + step as f32 * 0.05;
                let scene = render::scene::build_document_scene(&pages, 0.0);
                let of = |color: [u8; 4]| -> Vec<_> {
                    let fills = scene.cmds.iter().filter_map(|c| match c {
                        DisplayCmd::FillRect { rect, paint } => {
                            (paint.solid_rgba8() == Some(color)).then_some(*rect)
                        }
                        _ => None,
                    });
                    fills.filter(|r| r.width() > r.height()).collect()
                };
                let what = format!("sz {size} in {cell_size} at {scale}, {step} steps down");
                let (own, cells) = (of(navy), of(grey));
                assert_eq!((own.len(), cells.len()), (6, 4), "{what}");
                for r in &own {
                    let hidden = cells.iter().any(|c| r.y0 < c.y1 && c.y0 < r.y1);
                    assert!(!hidden, "{what}: {r:?} under one of {cells:?}");
                }
            }
        }
    }
}
