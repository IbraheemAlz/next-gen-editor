//! A line of text as a whole, from the layout to the pixels: its letters are
//! painted in the line they were laid out in, where their outlines stand.
//!
//! The other tests look at one half each: the display list knows where the pen
//! is and nothing of the picture of a letter, and a run of masks was compared
//! with the masks it is made of. So every letter could be painted too low by
//! its own height (#1394), and only the browser showed it.

use crate::atlas::GlyphAtlas;
use crate::canvas2d_text::merge_run;
use crate::drawing_tests::{page, paragraph};
use crate::outline::glyph_path;
use crate::scene::{DisplayCmd, build_single_page_scene};
use kurbo::{Rect, Shape};
use layout::LayoutBlock;
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::{FontStack, LoadedFont};

const LATIN: &str = "LiberationSans-Regular.ttf";
const ARABIC: &str = "NotoNaskhArabic-Regular.ttf";
const PAGE: Rect = Rect::new(0.0, 0.0, 500.0, 600.0);

fn face(file: &str) -> (String, Arc<LoadedFont>) {
    let path = format!("{}/../../ts/fonts/{file}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(path).expect("file");
    let font = LoadedFont::parse(file.to_string(), bytes).expect("a font");
    (file.to_string(), Arc::new(font))
}

/// Where the outlines of the letters of `run` stand.
fn outlines(run: &crate::scene::GlyphRun, font: &LoadedFont) -> Rect {
    let paths = run.glyphs.iter().filter_map(|g| {
        let at = (g.x, g.y);
        let path = glyph_path(font, g.glyph_id, run.px_size, at, false, 1.0).expect("an outline");
        (!path.elements().is_empty()).then(|| path.bounding_box())
    });
    paths.reduce(|all, one| all.union(one)).expect("letters")
}

#[test]
fn the_letters_of_a_line_are_painted_in_the_line() {
    let faces: HashMap<_, _> = [face(LATIN), face(ARABIC)].into_iter().collect();
    let fonts = FontStack::from_faces(faces.clone(), LATIN);
    let word = "\u{062A}\u{0641}\u{0635}\u{064A}\u{0644}\u{064A}\u{0629}";
    for (text, runs) in [
        ("Hxgp".to_string(), vec![LATIN]),
        (word.to_string(), vec![ARABIC]),
        (format!("Hxgp {word}"), vec![LATIN, ARABIC]),
    ] {
        let laid_out = paragraph(&text, &[], None, &fonts);
        assert_eq!(laid_out.lines.len(), 1);
        let page = page(vec![LayoutBlock::Paragraph(laid_out.clone())], Vec::new());
        let line = &laid_out.lines[0];
        let top = f64::from(page.margins.top + laid_out.origin.y + line.origin.y);
        let foot = top + f64::from(line.height);

        let mut painted = Vec::new();
        for cmd in build_single_page_scene(&page).cmds {
            let DisplayCmd::DrawGlyphRun(run) = cmd else {
                continue;
            };
            let font = &faces[&run.font];
            let image = merge_run(&run, [0; 3], font, &mut GlyphAtlas::new(), PAGE);
            let ink = image.expect("masks").expect("ink").rect();
            assert!(
                ink.y0 >= top - 1.0 && ink.y1 <= foot + 1.0,
                "{text}: painted at {ink:?}, the line is from {top} to {foot}"
            );
            let outlines = outlines(&run, font);
            /* Whole pixels, and letters the font fits to them. */
            let near = |a: f64, b: f64| (a - b).abs() <= 3.0;
            assert!(
                near(ink.x0, outlines.x0)
                    && near(ink.y0, outlines.y0)
                    && near(ink.x1, outlines.x1)
                    && near(ink.y1, outlines.y1),
                "{text}: painted at {ink:?}, the outlines at {outlines:?}"
            );
            painted.push(run.font);
        }
        painted.dedup();
        assert_eq!(painted, runs, "{text}");
    }
}
