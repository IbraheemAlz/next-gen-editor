//! Issue #900 — what the page canvas shows of its letters. Browser-only: the
//! pixels are read back from an `OffscreenCanvas`
//! (`wasm-pack test --headless --chrome crates/engine-wasm`).

use super::*;
use engine::SpanStyle;
use render::atlas::GlyphKey;
use render::scene::{DisplayCmd, DisplayList};
use web_sys::OffscreenCanvas;

/// An engine with the shell's faces, page 1 on a canvas of its own.
fn shown(doc: DocumentTree) -> (Engine, OffscreenCanvasRenderingContext2d, DisplayList) {
    let faces: [(&str, &[u8]); 3] = [
        (
            "liberation",
            include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf"),
        ),
        (
            "amiri",
            include_bytes!("../../../ts/fonts/Amiri-Regular.ttf"),
        ),
        (
            "noto-naskh",
            include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf"),
        ),
    ];
    let mut e = tests::test_engine_with_doc(doc);
    e.fonts.clear();
    for (id, bytes) in faces {
        let font = LoadedFont::parse(id.to_string(), bytes.to_vec()).expect("face");
        e.fonts.insert(id.to_string(), Arc::new(font));
    }
    if let Some(cfg) = e.layout_cfg.as_mut() {
        cfg.font_id = "liberation".to_string();
    }
    let canvas = OffscreenCanvas::new(1, 1).expect("canvas");
    let ctx = canvas
        .get_context("2d")
        .expect("2d")
        .expect("2d")
        .dyn_into::<OffscreenCanvasRenderingContext2d>()
        .expect("2d ctx");
    e.set_page_canvas(0, canvas).expect("register");
    assert!(e.render_document(None).is_ok(), "paint");
    let (_, scene) = e.page_ctxs[0]
        .as_ref()
        .and_then(|slot| slot.painted.clone())
        .expect("page 1 is painted");
    (e, ctx, scene)
}

/// Every pixel of every letter's mask is on the canvas: none was wiped by a
/// letter, a run, a line or a fill that came later. The text is black and
/// everything behind it red at full strength, so the red channel is the ink.
#[wasm_bindgen_test::wasm_bindgen_test]
fn every_letter_is_whole_on_the_canvas() {
    let arabic = "لا يجوز السلام الأول بخط الجامعة";
    let latin = "fulfill Although jelly gypsy";
    let of = |text: &str, family: engine::FontFamily| {
        let doc = DocumentTree::from_text(text);
        let Some(engine::Block::Paragraph(p)) = doc.blocks.get(0) else {
            panic!("one paragraph");
        };
        let patch = SpanStyle {
            font_family_cs: Some(family.clone()),
            font_family: Some(family),
            ..Default::default()
        };
        p.apply_style(0, text.len() as u32, patch)
    };
    let yellow = SpanStyle {
        highlight: Some([255, 255, 0, 255]),
        ..Default::default()
    };
    let lined = SpanStyle {
        underline: Some(engine::UnderlineStyle::Single),
        strike: Some(true),
        ..Default::default()
    };
    let leaning = SpanStyle {
        italic: Some(true),
        ..Default::default()
    };
    /* Runs that part in the middle of a word, one of them with its lines. */
    let parted = |p: engine::Paragraph, patch: &SpanStyle| {
        let stops: Vec<u32> = p.text.char_indices().map(|(i, _)| i as u32).collect();
        stops
            .chunks_exact(6)
            .fold(p, |p, s| p.apply_style(s[1], s[3], patch.clone()))
    };
    let mut paragraphs = Vec::new();
    for (text, family) in [
        (arabic, engine::FontFamily::NotoNaskhArabic),
        (arabic, engine::FontFamily::Amiri),
        (latin, engine::FontFamily::LiberationSans),
    ] {
        paragraphs.push(of(text, family.clone()));
        for patch in [&yellow, &lined, &leaning] {
            paragraphs.push(parted(of(text, family.clone()), patch));
        }
    }
    let blocks = paragraphs.into_iter().map(engine::Block::Paragraph);
    let (mut e, ctx, scene) = shown(DocumentTree::from_blocks(blocks));

    let canvas = ctx.canvas();
    let (w, h) = (canvas.width() as usize, canvas.height() as usize);
    let px = ctx
        .get_image_data(0.0, 0.0, w as f64, h as f64)
        .expect("read")
        .data();
    let ink = |x: usize, y: usize| {
        let at = (y * w + x) * 4;
        u32::from(px[at + 3]) * (255 - u32::from(px[at])) / 255
    };
    let mut letters = 0;
    for cmd in &scene.cmds {
        let DisplayCmd::DrawGlyphRun(run) = cmd else {
            continue;
        };
        let font = e.fonts[&run.font].clone();
        for g in &run.glyphs {
            let key = GlyphKey::new(
                run.font.clone(),
                g.glyph_id,
                run.px_size,
                run.faux_bold,
                run.faux_italic,
            );
            let mask = e
                .atlas
                .get_or_rasterize(&key, &font, run.px_size)
                .expect("mask");
            let x0 = (g.x + f64::from(mask.left)) as usize;
            let y0 = (g.y - f64::from(mask.top)) as usize;
            for (i, &a) in mask.alpha.iter().enumerate() {
                let (x, y) = (x0 + i % mask.width as usize, y0 + i / mask.width as usize);
                assert!(
                    ink(x, y) + 3 >= u32::from(a),
                    "glyph {} of {} at ({x}, {y}): {} of {a}",
                    g.glyph_id,
                    run.font,
                    ink(x, y)
                );
            }
            letters += 1;
        }
    }
    assert!(letters > 250, "{letters} letters");
}
