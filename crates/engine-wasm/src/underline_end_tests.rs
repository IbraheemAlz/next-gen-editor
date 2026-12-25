//! Issue #1483 — the underline of a wrapped paragraph ends with the last word of
//! each line, on the page and in the PDF, in either direction and justified. The
//! spaces a PARAGRAPH ends with have theirs: people draw a line to write on that
//! way. A file with `<w:ulTrailSpace/>` asks for it under every blank.

use super::full_stop_tests::{faces, shell};
use super::review_record_tests::open;
use super::*;
use format_docx::test_fixtures::settings_docx;

const LATIN: &str = "A line          that is underlined over the whole width of a page \
                     and goes on in the next one, where it says the same again     ";
const ARABIC: &str = "سطر          تحته خط على عرض الصفحة كلها ويستمر في السطر الذي يليه \
                      حيث يقول الكلام نفسه مرة أخرى حتى آخر الفقرة     ";

/// `text`, underlined, on a page with 200 points for it.
fn underlined(text: &str, rtl: bool, justified: bool, compat: &str) -> Engine {
    let of_rtl = |tag: &'static str| if rtl { tag } else { "" };
    let jc = if justified { "both" } else { "start" };
    let body = format!(
        "<w:p><w:pPr>{}<w:jc w:val=\"{jc}\"/></w:pPr><w:r><w:rPr><w:u w:val=\"single\"/>{}\
         </w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>",
        of_rtl("<w:bidi/>"),
        of_rtl("<w:rtl/>"),
    );
    let page = "<w:sectPr><w:pgSz w:w=\"6000\" w:h=\"12000\"/><w:pgMar w:top=\"1000\" \
                w:right=\"1000\" w:bottom=\"1000\" w:left=\"1000\" w:header=\"400\" \
                w:footer=\"400\" w:gutter=\"0\"/></w:sectPr>";
    shell(open(&settings_docx(&body, page, "", compat)), faces().len())
}

/// The straight lines drawn on the first page, from the left to the right.
fn on_the_page(page: &layout::PageBox) -> Vec<(f32, f32)> {
    let scene = render::scene::build_page_scene(page);
    let thin = |c: &render::scene::DisplayCmd| match c {
        render::scene::DisplayCmd::FillRect { rect, .. } if rect.height() < 3.0 => {
            Some((rect.x0 as f32, rect.x1 as f32))
        }
        _ => None,
    };
    scene.cmds.iter().filter_map(thin).collect()
}

/// The same in the PDF.
fn in_the_file(e: &mut Engine) -> Vec<(f32, f32)> {
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::Plain) else {
        panic!("the export");
    };
    let content = format_pdf::test_support::content_streams(&bytes).concat();
    let content = String::from_utf8_lossy(&content).into_owned();
    let words: Vec<&str> = content.split_ascii_whitespace().collect();
    let rects = (0..words.len()).filter(|i| words[*i] == "re");
    let rects = rects.map(|i| {
        let [x, _, w, h]: [f32; 4] =
            core::array::from_fn(|k| words[i - 4 + k].parse().expect("a number"));
        (x, x + w, h.abs())
    });
    let thin = rects.filter(|r| r.2 < 3.0);
    thin.map(|(from, to, _)| (from, to)).collect()
}

/// Where the letters of each line stand, and where all of it does.
fn lines(page: &layout::PageBox, text: &str) -> Vec<[(f32, f32); 2]> {
    let block = page.blocks[0].as_paragraph().expect("a paragraph");
    let of_line = |line: &layout::LineBox| {
        let mut pen = page.margins.left + block.origin.x + line.origin.x;
        let mut ends = [(f32::MAX, f32::MIN); 2];
        for (run, g) in line
            .runs
            .iter()
            .flat_map(|r| r.glyphs.iter().map(move |g| (r, g)))
        {
            let at = (run.source_range.start + g.cluster) as usize;
            let after = pen + g.x_advance;
            for (k, (from, to)) in ends.iter_mut().enumerate() {
                if k == 1 || !text[at..].starts_with(' ') {
                    (*from, *to) = (from.min(pen), to.max(after));
                }
            }
            pen = after;
        }
        ends
    };
    block.lines.iter().map(of_line).collect()
}

#[test]
fn an_underline_ends_with_the_last_word_of_a_line() {
    let cases = [(LATIN, false), (ARABIC, true)].into_iter();
    let cases = cases.flat_map(|c| [(c, false), (c, true)]);
    for (((text, rtl), justified), asked) in cases.flat_map(|c| [(c, false), (c, true)]) {
        let compat = if asked { "<w:ulTrailSpace/>" } else { "" };
        let mut e = underlined(text, rtl, justified, compat);
        let page = e.build_pages(1.0, false, None).expect("layout").0.remove(0);
        let lines = lines(&page, text);
        let last = lines.len() - 1;
        assert!(last > 1, "{text}");
        let want: Vec<(f32, f32)> = lines
            .iter()
            .enumerate()
            .map(|(i, [words, all])| if asked || i == last { *all } else { *words })
            .collect();
        /* On the page a line ends on a whole pixel. */
        for (drawn, off) in [(on_the_page(&page), 0.51), (in_the_file(&mut e), 0.05)] {
            let near =
                |a: &(f32, f32), b: &(f32, f32)| (a.0 - b.0).abs() < off && (a.1 - b.1).abs() < off;
            let what = format!("{text}, justified {justified}, asked {asked}");
            assert_eq!(drawn.len(), want.len(), "one line each, {what}: {drawn:?}");
            let same = drawn.iter().zip(&want).all(|(a, b)| near(a, b));
            assert!(same, "{what}: {drawn:?}, {want:?}");
            /* A justified line is as wide as the text's column. */
            let full = |a: &(f32, f32)| near(a, &(50.0, 250.0));
            if justified && !asked {
                assert!(drawn[..last].iter().all(full), "{what}: {drawn:?}");
            }
        }
    }
}
