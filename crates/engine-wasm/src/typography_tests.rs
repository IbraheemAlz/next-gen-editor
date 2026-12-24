//! Issue #912 — kerning and ligatures as the document asks for them: read,
//! laid out, saved. The widths themselves are `layout`'s test.

use super::*;
use format_docx::test_fixtures::docx_with_styles;

/// The width of the text of every paragraph of the first page.
fn widths(e: &Engine) -> Vec<f32> {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let paragraphs = pages[0].blocks.iter().filter_map(LayoutBlock::as_paragraph);
    paragraphs
        .map(|p| {
            let glyphs = p.lines.iter().flat_map(|l| l.runs.iter());
            glyphs.flat_map(|r| &r.glyphs).map(|g| g.x_advance).sum()
        })
        .collect()
}

fn part(package: &[u8], name: &str) -> String {
    let archive = format_docx::read_docx(package).expect("read");
    let entry = archive.other_entries.iter().find(|(n, _)| n == name);
    String::from_utf8(entry.expect("the part").1.clone()).expect("text")
}

/// Runs of 11 and 14 pt under these defaults, each with `look` of its own.
fn document(defaults: &str, looks: &[(u32, &str)]) -> Vec<u8> {
    let body: String = looks
        .iter()
        .map(|(half_pt, look)| {
            format!(
                r#"<w:p><w:r><w:rPr>{look}<w:sz w:val="{half_pt}"/></w:rPr><w:t>AVAVAV To</w:t></w:r></w:p>"#
            )
        })
        .collect();
    let styles = format!(
        r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial"/>{defaults}</w:rPr></w:rPrDefault></w:docDefaults><w:style w:type="character" w:styleId="Big"><w:name w:val="Big"/><w:rPr><w:kern w:val="28"/></w:rPr></w:style>"#
    );
    docx_with_styles(&body, &styles)
}

const NONE: &str = "";
const FROM_14_PT: &str = r#"<w:kern w:val="28"/>"#;
const IN_A_STYLE: &str = r#"<w:rStyle w:val="Big"/>"#;
const NEVER: &str = r#"<w:kern w:val="0"/>"#;

/// `<w:kern>` counts from its size up, on every level of the cascade, and a
/// document without it is not kerned. The same text in the same look but for
/// this element is no hit in the layout cache.
#[test]
fn text_is_kerned_where_the_file_says_so() {
    let small = [NONE, FROM_14_PT, IN_A_STYLE, r#"<w:kern w:val="2"/>"#];
    let e = open(&document(NONE, &small.map(|look| (22, look))));
    let w = widths(&e);
    assert!(near(w[0], w[1]) && near(w[0], w[2]), "{w:?}");
    assert!(w[3] < w[0] - 3.0, "{w:?}");

    let large = [NONE, FROM_14_PT, IN_A_STYLE, NEVER];
    let e = open(&document(NONE, &large.map(|look| (28, look))));
    let w = widths(&e);
    assert!(w[1] < w[0] - 3.0 && near(w[1], w[2]), "{w:?}");
    assert!(near(w[0], w[3]), "{w:?}");

    let e = open(&document(
        r#"<w:kern w:val="2"/>"#,
        &[(28, NONE), (28, NEVER)],
    ));
    let kerned = widths(&e);
    assert!(near(kerned[0], w[1]) && near(kerned[1], w[0]), "{kerned:?}");
}

/// Where a run asks for ligatures, Word joins the `ffi` of its Calibri; its
/// Arial, Times New Roman and Cambria have none. Nor have the faces that stand
/// in for them here, or a line would end elsewhere.
#[test]
fn a_font_without_ligatures_has_none_here() {
    let glyphs = |font: &str| -> usize {
        let look = format!(
            r#"<w:rPr><w:rFonts w:ascii="{font}" w:hAnsi="{font}"/><w14:ligatures xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" w14:val="standardContextual"/></w:rPr>"#
        );
        let body = format!("<w:p><w:r>{look}<w:t>office</w:t></w:r></w:p>");
        let read = format_docx::read_docx(&docx_with_styles(&body, "")).expect("read");
        let e = crate::font_substitution_tests::engine_with_editor_faces(read.document);
        let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
        let paragraph = pages[0].blocks[0].as_paragraph().expect("text");
        paragraph.lines[0].runs.iter().map(|r| r.glyphs.len()).sum()
    };
    assert_eq!(glyphs("Calibri"), 4);
    for font in ["Arial", "Times New Roman", "Cambria"] {
        assert_eq!(glyphs(font), 6, "{font}");
    }
}

/// The element is the file's: an edit of its run writes it back as it was.
#[test]
fn a_save_writes_the_kerning_back() {
    let mut e = open(&document(NONE, &[(28, FROM_14_PT)]));
    caret(&mut e, 0, 6);
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "A".into(),
        },
    );
    let before = widths(&e);
    let bytes = saved(&e);
    let again = open(&bytes);
    assert_eq!(widths(&again), before);
    let doc = again.undo.current().clone();
    let style = &doc.nth_paragraph(0).unwrap().spans[0].style;
    assert_eq!(style.typography.kern_from_half_pt, Some(28));
    let kept = engine::GrabBag::fragments_of(&style.grab_bag);
    assert_eq!(kept, [FROM_14_PT.as_bytes().to_vec()]);
}

/// A new document asks for both, in words Word reads too, so its lines break
/// alike in both and after a save.
#[test]
fn a_new_document_asks_for_kerning_and_ligatures() {
    let mut e = engine_for(DocumentTree::new_document());
    type_paragraphs(&mut e, &["AVAVAV To"]);
    let typed = widths(&e);
    let bytes = saved(&e);
    let again = open(&bytes);
    assert_eq!(widths(&again), typed);
    let run = &again.undo.current().style_run_defaults;
    assert!(run.typography.kerns(12.0) && run.typography.joins());

    let styles = part(&bytes, "word/styles.xml");
    let defaults = &styles[..styles.find("</w:docDefaults>").expect("defaults")];
    assert!(defaults.contains(r#"<w:kern w:val="2"/>"#), "{defaults}");
    assert!(
        defaults.contains(r#"w14:val="standardContextual"/></w:rPr>"#),
        "{defaults}"
    );

    let e = open(&document(NONE, &[(24, NONE)]));
    assert!(typed[0] < widths(&e)[0] - 3.0, "{typed:?}");
}
