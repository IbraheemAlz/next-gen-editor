//! Issues #861 / #763 / #858 — which faces a document asks for the moment it
//! is opened, long before its pages are laid out: everything a reader can
//! see of it, and nothing more.

use crate::story_tab_tests::{apply, engine_with};
use crate::*;
use engine::{Block, InlineKind, SpanStyle, TextBoxStory};
use format_docx::test_fixtures::formulas as omml;

const MATH: &str = "DejaVuMathTeXGyre";

fn blank() -> Engine {
    let e = engine_with(DocumentTree::from_text(""));
    /* A wish of an earlier test on this thread is not this one's. */
    let _ = e.take_math_font_wanted();
    e
}

fn load(e: &mut Engine, face: &str) {
    let path = format!(
        "{}/../../ts/public/fonts/{face}.ttf",
        env!("CARGO_MANIFEST_DIR")
    );
    let bytes = std::fs::read(path).expect("font file");
    let id = face.to_lowercase();
    let evt = apply(e, Command::LoadFont { id, bytes });
    assert!(matches!(evt, Event::FontLoaded { .. }), "{evt:?}");
}

/// Opens `bytes` with only the first pages laid out, as the shell does.
fn open(e: &mut Engine, bytes: Vec<u8>) {
    let evt = apply(
        e,
        Command::OpenDocument {
            bytes,
            format: DocFormat::Docx,
            name: None,
            defaults: None,
            limits: None,
            password: None,
        },
    );
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
}

fn saved(doc: &DocumentTree) -> Vec<u8> {
    format_docx::save_docx(doc).expect("save")
}

/// The characters and the emoji the shell is told of, if any.
fn reported(e: &mut Engine) -> Option<(String, String)> {
    match e.missing_glyphs_event()? {
        Event::MissingGlyphs { text, emoji, .. } => {
            let any = !text.is_empty() || !emoji.is_empty();
            any.then_some((text, emoji))
        }
        other => panic!("{other:?}"),
    }
}

fn formula_after(paragraphs: usize) -> Vec<u8> {
    omml::docx_with_formulas(&format!(
        "{}<w:p>{}</w:p>",
        "<w:p><w:r><w:t>line</w:t></w:r></w:p>".repeat(paragraphs),
        omml::inline(&omml::run("x\u{2208}\u{211D}"))
    ))
}

/// A formula is set in the math face: a symbol only that face has is not
/// missing from the document. In ordinary text the same face draws it too
/// (issue #1029), as the last one asked: the shell hears of it, because a
/// text face it has not fetched may be the one to draw it.
#[test]
fn a_formulas_symbols_are_not_reported_as_missing() {
    let mut e = blank();
    load(&mut e, "NotoNaskhArabic-Regular");
    load(&mut e, MATH);
    assert_eq!(reported(&mut e), None);
    let every_kind = omml::docx_with_formulas(&omml::formulas_body());
    for doc in [formula_after(0), every_kind] {
        open(&mut e, doc);
        assert_eq!(reported(&mut e), None);
        assert!(!e.take_math_font_wanted());
    }

    let as_text = DocumentTree::from_text("x \u{2208} \u{211D}");
    open(&mut e, saved(&as_text));
    assert_eq!(
        reported(&mut e),
        Some(("\u{211D}\u{2208}".into(), String::new()))
    );
}

/// The face for formulas is asked for when the document opens, also when its
/// only formula stands on a page nobody has seen: an export right after must
/// have it.
#[test]
fn a_far_formula_asks_for_its_face_at_once() {
    let mut e = blank();
    open(&mut e, formula_after(400));
    assert_eq!(reported(&mut e), None, "the math face may have them all");
    assert!(e.take_math_font_wanted());
    load(&mut e, MATH);
    assert_eq!(reported(&mut e), None);
    assert!(!e.take_math_font_wanted());
}

/// A character no face has at all is missing from a formula too, once the
/// math face is there.
#[test]
fn a_formula_reports_what_no_face_has() {
    let mut e = blank();
    load(&mut e, MATH);
    let body = format!(
        "{}<w:p>{}</w:p>",
        "<w:p/>".repeat(400),
        omml::inline(&omml::run("\u{4E2D}"))
    );
    open(&mut e, omml::docx_with_formulas(&body));
    assert_eq!(reported(&mut e), Some(("\u{4E2D}".into(), String::new())));
}

/// The text of a box on a far page is read with the rest; text a reader does
/// not see asks for nothing.
#[test]
fn far_text_boxes_are_read_and_hidden_text_is_not() {
    let para = |text: &str| engine::Paragraph {
        text: text.into(),
        ..Default::default()
    };
    let story = TextBoxStory {
        body: vec![Block::Paragraph(para("\u{265E}"))],
        ..Default::default()
    };
    let mut last = para("\u{FFFC}\u{4E2D}");
    last.inline_objects.push(engine::InlineObject {
        at: 0,
        kind: InlineKind::TextBox {
            story: Box::new(story),
            width_emu: 914_400,
            height_emu: 914_400,
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    last.spans.push(engine::StyleRun {
        start: 3,
        end: 6,
        style: SpanStyle {
            vanish: Some(true),
            ..Default::default()
        },
    });
    let lines = (0..400).map(|_| para("line"));
    let doc = DocumentTree::from_blocks(lines.chain([last]).map(Block::Paragraph));
    let mut e = blank();
    open(&mut e, saved(&doc));
    assert_eq!(reported(&mut e), Some(("\u{265E}".into(), String::new())));
}

/// A keycap's digit is in every text face: only what makes it a picture is
/// asked for, so no face is looked for that has the digit as well.
#[test]
fn a_keycap_does_not_report_its_digit() {
    let mut e = blank();
    let keycaps = DocumentTree::from_text("1\u{FE0F}\u{20E3} #\u{FE0F}\u{20E3}");
    open(&mut e, saved(&keycaps));
    assert_eq!(reported(&mut e), Some((String::new(), "\u{20E3}".into())));
}
