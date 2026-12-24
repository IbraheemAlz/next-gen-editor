//! Issue #1235 — `w:hint="eastAsia"` on the page: the quotes around Chinese
//! words are drawn in the East Asian font once it is there, and in the font of
//! the letters around them as long as it is not.

use super::*;
use format_docx::test_fixtures::settings_docx;

/// Quotes around two Chinese words, then a Greek letter and Latin ones.
const TEXT: &str = "\u{201c}\u{4e1c}\u{4eac}\u{201d} \u{3b1} beta";

/// [`TEXT`] in a file: Latin letters in Liberation Serif, East Asian ones in
/// SimSun.
fn file(hint: &str) -> DocumentTree {
    let body = format!(
        "<w:p><w:r><w:rPr><w:rFonts w:ascii=\"Liberation Serif\" w:hAnsi=\"Liberation Serif\" \
         w:eastAsia=\"SimSun\"{hint}/></w:rPr><w:t>{TEXT}</w:t></w:r></w:p>"
    );
    let bytes = settings_docx(&body, "<w:sectPr/>", "", "");
    format_docx::read_docx(&bytes).expect("a document").document
}

fn face(id: &str, file: &str) -> Arc<LoadedFont> {
    let root = env!("CARGO_MANIFEST_DIR");
    let path = format!("{root}/../../ts/public/fonts/{file}-Regular.ttf");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    Arc::new(LoadedFont::parse(id.to_string(), bytes).expect("a face"))
}

/// The face every character of [`TEXT`] but the spaces is drawn in.
fn faces(e: &Engine) -> Vec<(char, String)> {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let p = pages[0].blocks[0].as_paragraph().expect("text");
    let mut out = Vec::new();
    for run in p.lines.iter().flat_map(|l| &l.runs) {
        let text = &TEXT[run.source_range.start as usize..run.source_range.end as usize];
        let ink = text.chars().filter(|c| !c.is_whitespace());
        out.extend(ink.map(|c| (c, run.font.clone())));
    }
    out
}

#[test]
fn a_hinted_quote_is_drawn_in_the_east_asian_font_that_is_there() {
    /* Liberation Sans stands in for SimSun: a face of that name. */
    for (hint, loaded, quotes) in [
        (" w:hint=\"eastAsia\"", true, "simsun"),
        (" w:hint=\"eastAsia\"", false, "liberation-serif"),
        (" w:hint=\"default\"", true, "liberation-serif"),
        ("", true, "liberation-serif"),
    ] {
        let mut e = tests::test_engine_with_doc(file(hint));
        let serif = face("liberation-serif", "LiberationSerif");
        e.fonts.insert("liberation-serif".to_string(), serif);
        if loaded {
            let song = face("simsun", "LiberationSans");
            e.fonts.insert("simsun".to_string(), song);
        }
        for (c, shown) in faces(&e) {
            let expected = match c {
                '\u{201c}' | '\u{201d}' | '\u{3b1}' => quotes,
                'a'..='z' => "liberation-serif",
                /* Neither face has the Chinese words. */
                _ => continue,
            };
            assert_eq!(shown, expected, "{c:?}, hint {hint:?}, SimSun {loaded}");
        }
    }
}

/// The cache keeps the two apart, and a font that arrives late is used.
#[test]
fn a_late_font_takes_the_quotes() {
    let mut e = tests::test_engine_with_doc(file(" w:hint=\"eastAsia\""));
    let serif = face("liberation-serif", "LiberationSerif");
    e.fonts.insert("liberation-serif".to_string(), serif);
    let quote = |e: &Engine| faces(e)[0].1.clone();
    assert_eq!(quote(&e), "liberation-serif");
    let root = env!("CARGO_MANIFEST_DIR");
    let path = format!("{root}/../../ts/public/fonts/LiberationSans-Regular.ttf");
    let bytes = std::fs::read(path).expect("a font");
    let load = Command::LoadFont {
        id: "simsun".into(),
        bytes,
    };
    let evt = super::nav_cursor_tests::apply(&mut e, load);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    assert_eq!(quote(&e), "simsun");
}
