//! Issue #1070 — `<w:color w:val="auto"/>` is a value: it switches off the
//! colour a style gives (ECMA-376 §17.3.2.6), and the file keeps saying so.

use crate::test_fixtures::package_with_styles;
use crate::{DocxArchive, read_docx, write_docx};
use engine::SpanStyle;
use engine::text_ground::AUTOMATIC;

const AUTO: &str = r#"<w:color w:val="auto"/>"#;
const RED: &str = r#"<w:color w:val="FF0000"/>"#;

/// One paragraph in the paragraph style `Red` with one run.
fn archive(run: &str) -> DocxArchive {
    let body = format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Red"/></w:pPr><w:r><w:rPr>{run}</w:rPr><w:t>text</w:t></w:r></w:p>"#
    );
    let styles = format!(
        r#"<w:style w:type="paragraph" w:styleId="Red"><w:name w:val="Red"/><w:rPr>{RED}</w:rPr></w:style><w:style w:type="paragraph" w:styleId="Child"><w:name w:val="Child"/><w:basedOn w:val="Red"/><w:rPr>{AUTO}</w:rPr></w:style><w:style w:type="character" w:styleId="Mark"><w:name w:val="Mark"/><w:rPr>{AUTO}</w:rPr></w:style>"#
    );
    read_docx(&package_with_styles(&body, "", &styles)).expect("read")
}

fn own(a: &DocxArchive) -> SpanStyle {
    a.document.blocks[0].as_paragraph().expect("p").style_at(0)
}

fn part(docx: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut xml = String::new();
    let mut part = zip.by_name(name).expect("part");
    std::io::Read::read_to_string(&mut part, &mut xml).expect("utf-8");
    xml
}

#[test]
fn auto_at_any_level_covers_the_colour_below() {
    let painted = |style: &str, run: &str| {
        let a = archive(run);
        a.document
            .resolve_text_style(Some(style), Some(&own(&a)))
            .resolve_color(None)
    };
    let red = Some([255, 0, 0, 255]);
    assert_eq!(painted("Red", ""), red);
    assert_eq!(painted("Red", AUTO), None, "the run's own");
    assert_eq!(painted("Red", r#"<w:color w:val="AUTO"/>"#), None);
    assert_eq!(painted("Red", r#"<w:rStyle w:val="Mark"/>"#), None);
    assert_eq!(painted("Child", ""), None, "a style's");
    assert_eq!(painted("Child", RED), red);
    /* A value that is no colour says nothing. */
    assert_eq!(painted("Red", r#"<w:color w:val="reddish"/>"#), red);
    /* The theme's colour wins over the word beside it. */
    let themed = r#"<w:color w:val="auto" w:themeColor="accent1"/>"#;
    let own = own(&archive(themed));
    assert!(own.color_theme.is_some());
}

/// The tool's "Automatic" is written as Word writes it, comes back as it was,
/// and an edit of something else leaves the bytes alone.
#[test]
fn automatic_is_written_as_auto() {
    let saved = |a: &DocxArchive, style: SpanStyle| {
        let mut doc = a.document.clone();
        let p = doc.blocks[0].as_paragraph().expect("p");
        doc.blocks[0] = engine::Block::Paragraph(engine::Paragraph {
            dirty: true,
            ..p.apply_style(0, 4, style)
        });
        let bytes = write_docx(a, &doc).expect("write");
        let again = read_docx(&bytes).expect("reread");
        let kept = doc.blocks[0].as_paragraph().expect("p").style_at(0);
        assert_eq!(own(&again), kept, "comes back");
        let xml = part(&bytes, "word/document.xml");
        let (_, run) = xml.split_once("<w:r><w:rPr>").expect("a run");
        run.split_once("</w:rPr>").expect("its end").0.to_owned()
    };
    let automatic = || SpanStyle {
        color: Some(AUTOMATIC),
        ..Default::default()
    };
    assert_eq!(
        saved(&archive("<w:i/>"), automatic()),
        format!("<w:i/>{AUTO}")
    );
    assert_eq!(saved(&archive(RED), automatic()), AUTO);
    let spelled = r#"<w:color w:val="auto" />"#;
    let italic = SpanStyle {
        italic: Some(true),
        ..Default::default()
    };
    assert_eq!(
        saved(&archive(spelled), italic),
        format!("<w:i/>{spelled}"),
        "the source's spelling"
    );
}

/// A style that says so, too.
#[test]
fn a_style_turns_automatic() {
    let a = archive("");
    let doc = a
        .document
        .try_modify_style(
            "Red",
            None,
            Some(SpanStyle {
                color: Some(AUTOMATIC),
                ..Default::default()
            }),
            None,
            None,
        )
        .expect("changed");
    let styles = part(&write_docx(&a, &doc).expect("write"), "word/styles.xml");
    let (_, red) = styles.split_once(r#"w:styleId="Red""#).expect("the style");
    let (red, _) = red.split_once("</w:style>").expect("its end");
    assert!(red.contains(AUTO) && !red.contains("FF0000"), "{red}");
}
