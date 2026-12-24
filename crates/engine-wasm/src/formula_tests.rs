//! Issue #858 — formulas in a document: drawn on the page and in the PDF,
//! one step for the caret, one key to delete, the same bytes when saved.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use format_docx::test_fixtures::formulas as omml;

pub(super) fn with_fonts(mut e: Engine) -> Engine {
    for (id, bytes) in [
        (
            "test-arabic",
            include_bytes!("../../../ts/public/fonts/NotoNaskhArabic-Regular.ttf").to_vec(),
        ),
        (
            "math",
            include_bytes!("../../../ts/public/fonts/DejaVuMathTeXGyre.ttf").to_vec(),
        ),
    ] {
        let font = LoadedFont::parse(id.to_string(), bytes).expect("parse a test face");
        e.fonts.insert(id.to_string(), Arc::new(font));
    }
    e
}

pub(super) fn open(body: &str) -> Engine {
    open_in(with_fonts(engine_with(DocumentTree::from_text(""))), body)
}

fn open_in(mut e: Engine, body: &str) -> Engine {
    let evt = e.load_docx_bytes(&omml::docx_with_formulas(body), "OpenDocument", None);
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    e
}

fn pages(e: &Engine) -> Vec<PageBox> {
    e.build_pages(1.0, false, None).expect("lays out").0
}

fn paragraph(blocks: &[LayoutBlock], id: u32) -> &ParagraphBox {
    blocks
        .iter()
        .find_map(|b| match b {
            LayoutBlock::Paragraph(p) if p.source_paragraph_id == id => Some(p),
            _ => None,
        })
        .expect("the paragraph")
}

fn formulas(p: &ParagraphBox) -> Vec<(&layout::LineBox, &layout::math::MathBox)> {
    p.lines
        .iter()
        .flat_map(|l| {
            l.runs
                .iter()
                .filter_map(move |r| Some((l, r.math.as_deref()?)))
        })
        .collect()
}

#[test]
fn every_formula_of_the_page_is_drawn() {
    let e = open(&omml::formulas_body());
    let pages = pages(&e);
    let blocks: Vec<LayoutBlock> = pages.iter().flat_map(|p| p.blocks.clone()).collect();
    for (id, (before, _, _, says)) in (0..).zip(omml::formula_paragraphs()) {
        let p = paragraph(&blocks, id);
        let set = formulas(p);
        assert_eq!(set.len(), 1, "{before}");
        let (line, math) = set[0];
        assert_eq!(math.text, says);
        assert!(math.runs.iter().any(|r| !r.glyphs.is_empty()), "{says}");
        assert!(line.baseline >= math.ascent - 0.01, "{says}: room above");
        assert!(line.height - line.baseline >= math.descent - 0.01, "{says}");
    }
    assert!(!e.take_math_font_wanted(), "the math face is there");
    /* Ink reaches the display list: the runs and the rules of all of them. */
    let list = render::scene::build_document_scene(&pages, 0.0);
    let math_runs = list
        .cmds
        .iter()
        .filter(|c| matches!(c, render::scene::DisplayCmd::DrawGlyphRun(r) if r.font == "math"))
        .count();
    assert!(math_runs > 20, "{math_runs}");
}

/// A display formula stands on a line of its own, wherever its justification
/// puts it; its cell is no wider for it.
#[test]
fn a_display_formula_has_its_own_line() {
    let body = format!(
        "<w:p><w:r><w:t>Before</w:t></w:r>{}<w:r><w:t>after</w:t></w:r></w:p>",
        omml::display("", &omml::run("x"))
    );
    let e = open(&body);
    let laid_out = pages(&e);
    let p = paragraph(&laid_out[0].blocks, 0);
    assert_eq!(p.lines.len(), 3);
    let (_, math) = formulas(p)[0];
    let x = math.runs[0].glyphs[0].x;
    assert!(
        (x + 4.0 - math.width / 2.0).abs() < 6.0,
        "{x} of {}",
        math.width
    );

    let cell = |formula: &str| {
        let e = open(&format!(
            "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"500\"/>\
             <w:gridCol w:w=\"500\"/></w:tblGrid><w:tr><w:tc><w:p>{formula}</w:p></w:tc><w:tc><w:p/></w:tc></w:tr>\
             </w:tbl><w:p/>"
        ));
        let blocks = pages(&e).remove(0).blocks;
        match &blocks[0] {
            LayoutBlock::Table(t) => t.rows[0].cells[0].size.width,
            LayoutBlock::Paragraph(_) => panic!("a table"),
        }
    };
    let wide = omml::run("a+b+c+d+e+f+g+h");
    let (inline, display) = (cell(&omml::inline(&wide)), cell(&omml::display("", &wide)));
    assert!((inline - display).abs() < 1.0, "{inline} and {display}");
}

/// The caret steps over it, a key deletes it, Undo brings it back.
#[test]
fn it_is_one_character_to_the_editor() {
    let mut e = open(&format!(
        "<w:p><w:r><w:t>a</w:t></w:r>{}<w:r><w:t>b</w:t></w:r></w:p>",
        omml::inline(&omml::quadratic())
    ));
    let caret = |e: &Engine| e.selection.as_ref().expect("a caret").caret.offset;
    let right = Command::MoveCaret {
        direction: MoveDirection::Right,
        extend: false,
    };
    apply(&mut e, right.clone());
    assert_eq!(caret(&e), 1);
    apply(&mut e, right);
    assert_eq!(caret(&e), 4, "over the whole formula");
    apply(
        &mut e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    );
    let p = |e: &Engine| {
        e.undo.current().blocks[0]
            .as_paragraph()
            .expect("p")
            .clone()
    };
    assert_eq!((p(&e).text.as_str(), p(&e).inline_objects.len()), ("ab", 0));
    apply(&mut e, Command::Undo);
    assert_eq!(
        (p(&e).text.as_str(), p(&e).inline_objects.len()),
        ("a\u{FFFC}b", 1)
    );
}

/// What it is set from decides its box: the caches see every change of it.
#[test]
fn the_layout_key_follows_the_formula() {
    let key = |formula: &str| {
        let e = open(&format!("<w:p>{formula}</w:p>"));
        let p = e.undo.current().blocks[0]
            .as_paragraph()
            .expect("p")
            .clone();
        let cfg = e.layout_cfg.clone().expect("cfg");
        let sctx = StyleContext::of(e.undo.current());
        paragraph_cache_key::paragraph_layout_key(&p, &cfg, 1.0, 400.0, sctx)
    };
    let x = key(&omml::inline(&omml::run("x")));
    assert_eq!(x, key(&omml::inline(&omml::run("x"))));
    assert_ne!(x, key(&omml::inline(&omml::run("y"))));
    assert_ne!(x, key(&omml::display("", &omml::run("x"))));
}

/// The PDF holds what each formula reads as, in its place in the text.
#[test]
fn the_pdf_has_its_text() {
    let e = open(&omml::formulas_body());
    for profile in [format_pdf::PdfProfile::Plain, format_pdf::PdfProfile::Ua1] {
        let Event::PdfExported { bytes, .. } = e.do_export_pdf(profile) else {
            panic!("exported");
        };
        let text = format_pdf::test_support::extracted_text(&bytes).concat();
        for (before, _, after, says) in omml::formula_paragraphs() {
            assert!(text.contains(says), "{says} in {text}");
            let whole = format!("{before}{says}{after}");
            let squeezed = |s: &str| s.replace(char::is_whitespace, "");
            assert!(squeezed(&text).contains(&squeezed(&whole)), "{whole}");
        }
        let has_role = format_pdf::test_support::searchable_text(&bytes).contains("/Formula");
        assert_eq!(has_role, profile == format_pdf::PdfProfile::Ua1);
    }
}

/// A screen reader hears it in one line.
#[test]
fn the_accessibility_tree_reads_it() {
    let e = open(&format!("<w:p>{}</w:p>", omml::inline(&omml::quadratic())));
    let nodes = e.build_a11y_nodes();
    let A11yNode::Paragraph(p) = &nodes[0] else {
        panic!("a paragraph");
    };
    let object = p.runs[0].object.as_ref().expect("an object");
    assert_eq!(object.kind, bridge::A11yObjectKind::Math);
    assert_eq!(object.alt.as_deref(), Some("x=(-b±√(b^2-4ac))/2a"));
}

/// Without a math face, and with no face for a letter at all, it still shows.
#[test]
fn it_is_drawn_in_the_text_faces_until_the_math_face_is_there() {
    let text_faces = engine_with(DocumentTree::from_text(""));
    let e = open_in(text_faces, &omml::formulas_body());
    let blocks = pages(&e).remove(0).blocks;
    let (_, math) = formulas(paragraph(&blocks, 0))[0];
    assert!(math.runs.iter().all(|r| r.font != "math"));
    assert!(e.take_math_font_wanted() && !e.take_math_font_wanted());
    assert!(math.runs.iter().map(|r| r.glyphs.len()).sum::<usize>() > 8);
}

/// Copy puts it on the clipboard, and a paste of ours is the formula again.
#[test]
fn copy_and_paste_keep_it() {
    let mut e = open(&format!(
        "<w:p>{}</w:p><w:p/>",
        omml::inline(&omml::quadratic())
    ));
    e.selection = Some(SelectionState {
        anchor: bpos_top(0, 0),
        caret: bpos_top(0, 3),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
    let Event::ClipboardPayload { plain, html, .. } = apply(
        &mut e,
        Command::GetSelectionAsClipboard { include_docx: None },
    ) else {
        panic!("copied");
    };
    assert_eq!(plain, "x=(-b±√(b^2-4ac))/2a");
    e.selection = Some(SelectionState {
        anchor: bpos_top(1, 0),
        caret: bpos_top(1, 0),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
    let evt = apply(&mut e, Command::PasteHtml { html });
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    let doc = e.undo.current();
    let of = |i: usize| {
        let p = doc.blocks[i].as_paragraph().expect("p");
        p.inline_objects[0].kind.clone()
    };
    assert_eq!(of(0), of(1));
}

/// An emoji in a formula's words is a picture on the PDF page, as it is
/// anywhere else: its face, eleven megabytes, is never embedded.
#[test]
fn an_emoji_in_a_formula_is_a_picture_in_the_pdf() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../ts/public/fonts/NotoColorEmoji.ttf"
    );
    let emoji = std::fs::read(path).expect("the shipped face");
    let font = LoadedFont::parse("noto-emoji".to_string(), emoji).expect("parse a test face");
    let mut e = with_fonts(engine_with(DocumentTree::from_text("")));
    e.fonts.insert("noto-emoji".to_string(), Arc::new(font));
    let words = omml::inline(&omml::words("great \u{1F44D}"));
    let e = open_in(e, &format!("<w:p>{words}</w:p>"));
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::Plain) else {
        panic!("exported");
    };
    assert!(bytes.len() < 2_000_000, "{} bytes", bytes.len());
    assert!(bytes.windows(6).any(|w| w == b"/Image"));
}

/// Local probe (veraPDF, a look at the page): the fixture page into
/// `$FORMULA_PDF_OUT/<profile>.pdf`.
#[test]
#[ignore]
fn write_formula_pdfs() {
    let Ok(out) = std::env::var("FORMULA_PDF_OUT") else {
        eprintln!("FORMULA_PDF_OUT unset — nothing written");
        return;
    };
    let e = open(&omml::formulas_body());
    for (name, profile) in [
        ("plain", format_pdf::PdfProfile::Plain),
        ("1b", format_pdf::PdfProfile::A1b),
        ("2u", format_pdf::PdfProfile::A2u),
        ("ua1", format_pdf::PdfProfile::Ua1),
    ] {
        let Event::PdfExported { bytes, .. } = e.do_export_pdf(profile) else {
            panic!("exported");
        };
        let path = std::path::Path::new(&out).join(format!("{name}.pdf"));
        std::fs::write(path, &bytes).expect("written");
    }
}
