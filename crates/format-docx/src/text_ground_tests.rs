//! Issue #1026 — `<w:highlight>` and a run's `<w:shd>` are two properties:
//! each cascades for itself and says "none" for itself (Word for the web's
//! page, 2026-12-24).

use crate::test_fixtures::package_with_styles;
use crate::{DocxArchive, read_docx, write_docx};
use engine::SpanStyle;
use engine::text_ground::NO_COLOR;

const YELLOW: [u8; 4] = [255, 255, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const SHD_YELLOW: &str = r#"<w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/>"#;
const SHD_NONE: &str = r#"<w:shd w:val="clear" w:color="auto" w:fill="auto"/>"#;
const HIGHLIGHT: &str = r#"<w:highlight w:val="yellow"/>"#;
const HIGHLIGHT_NONE: &str = r#"<w:highlight w:val="none"/>"#;

/// One paragraph in the paragraph style `Behind` (its `<w:rPr>` is `style`)
/// with one run.
fn archive(style: &str, run: &str) -> DocxArchive {
    let body = format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Behind"/></w:pPr><w:r><w:rPr>{run}</w:rPr><w:t>text</w:t></w:r></w:p>"#
    );
    let styles = format!(
        r#"<w:style w:type="paragraph" w:styleId="Behind"><w:name w:val="Behind"/><w:rPr>{style}</w:rPr></w:style><w:style w:type="character" w:styleId="Mark"><w:name w:val="Mark"/><w:rPr>{style}</w:rPr></w:style>"#
    );
    read_docx(&package_with_styles(&body, "", &styles)).expect("read")
}

fn own(a: &DocxArchive) -> SpanStyle {
    a.document.blocks[0].as_paragraph().expect("p").style_at(0)
}

/// The colour behind the run's text on the page.
fn shown(style: &str, run: &str) -> Option<[u8; 4]> {
    let a = archive(style, run);
    let look = a
        .document
        .resolve_text_style(Some("Behind"), Some(&own(&a)));
    look.shading(None)
}

fn document_xml(docx: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut xml = String::new();
    let mut part = zip.by_name("word/document.xml").expect("part");
    std::io::Read::read_to_string(&mut part, &mut xml).expect("utf-8");
    xml
}

#[test]
fn each_none_takes_off_its_own_colour() {
    let nil = r#"<w:shd w:val="nil"/>"#;
    let green = r#"<w:highlight w:val="green"/>"#;
    let cases = [
        (SHD_YELLOW, "", Some(YELLOW)),
        (SHD_YELLOW, SHD_NONE, None),
        (SHD_YELLOW, nil, Some(YELLOW)),
        (SHD_YELLOW, HIGHLIGHT_NONE, Some(YELLOW)),
        (SHD_YELLOW, green, Some(GREEN)),
        (HIGHLIGHT, "", Some(YELLOW)),
        (HIGHLIGHT, HIGHLIGHT_NONE, None),
        (HIGHLIGHT, SHD_NONE, Some(YELLOW)),
        ("", SHD_NONE, None),
    ];
    for (style, run, expected) in cases {
        assert_eq!(shown(style, run), expected, "{style} under {run}");
    }
    /* A character style's too. */
    let named = format!(r#"<w:rStyle w:val="Mark"/>{SHD_NONE}"#);
    assert_eq!(shown(SHD_YELLOW, &named), None);
    assert_eq!(
        shown(SHD_YELLOW, r#"<w:rStyle w:val="Mark"/>"#),
        Some(YELLOW)
    );
}

#[test]
fn a_run_reads_into_its_two_slots() {
    let read = |run: &str| {
        let s = own(&archive("", run));
        (s.highlight, s.bg_color)
    };
    assert_eq!(read(HIGHLIGHT), (Some(YELLOW), None));
    assert_eq!(read(SHD_YELLOW), (None, Some(YELLOW)));
    assert_eq!(read(HIGHLIGHT_NONE), (Some(NO_COLOR), None));
    assert_eq!(read(SHD_NONE), (None, Some(NO_COLOR)));
    assert_eq!(read(r#"<w:highlight w:val="orange"/>"#), (None, None));
}

/// What the tool sets is what Word writes; an edit that leaves the colours
/// alone keeps the bytes; and every state comes back as it was.
#[test]
fn both_are_written_as_word_writes_them() {
    let a = archive(SHD_YELLOW, "<w:i/>");
    let saved = |style: SpanStyle| {
        let mut doc = a.document.clone();
        let p = doc.blocks[0].as_paragraph().expect("p");
        doc.blocks[0] = engine::Block::Paragraph(engine::Paragraph {
            dirty: true,
            ..p.apply_style(0, 4, style)
        });
        let bytes = write_docx(&a, &doc).expect("write");
        let again = read_docx(&bytes).expect("reread");
        let kept = doc.blocks[0].as_paragraph().expect("p").style_at(0);
        assert_eq!(own(&again), kept, "comes back");
        let xml = document_xml(&bytes);
        let (_, run) = xml.split_once("<w:r><w:rPr>").expect("a run");
        run.split_once("</w:rPr>").expect("its end").0.to_owned()
    };
    let behind = |color| SpanStyle::default().with_color_behind(Some(color));
    assert_eq!(saved(behind(YELLOW)), format!("<w:i/>{HIGHLIGHT}"));
    let peach = r#"<w:shd w:val="clear" w:color="auto" w:fill="FBD4B4"/>"#;
    assert_eq!(
        saved(behind([0xFB, 0xD4, 0xB4, 255])),
        format!("<w:i/>{HIGHLIGHT_NONE}{peach}")
    );
    assert_eq!(
        saved(behind(NO_COLOR)),
        format!("<w:i/>{HIGHLIGHT_NONE}{SHD_NONE}")
    );
}
